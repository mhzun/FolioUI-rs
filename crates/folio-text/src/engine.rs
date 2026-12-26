//! `TextEngine`：字体集合 + SkParagraph 构建 + LRU 缓存。
//!
//! ## 字体解析链（Blink 口径）
//!
//! 「字体栈 → 默认字体 → 系统回退」，见 [`resolved_families`] 与 [`crate::style::default_font_family`]。
//! 字体栈就是 CSS 写的那几个族（泛型名映射成 Windows 族名），**不追加**任何 CJK 兜底族：
//! 默认字体阶段必须排在系统回退之前，否则表单控件（`font-family: Arial`）的中文会落到
//! DWrite 的微软雅黑，`line-height: normal` 的行盒比浏览器矮 1px。
//!
//! ## 行盒与基线口径（重要）
//!
//! SkParagraph 的 `LineMetrics::fBaseline` / `fHeight` 会把行高取整（rounding hack），
//! 并且把基线锚在行盒底部；混合字体行的 `ascent + descent` 还会大于请求行高。
//! 这与 CSS 行盒语义不一致，因此本 crate **自己计算行盒**（见 [`TextEngine::line_box`]）：
//!
//! - 显式 `line-height` 时行盒只由**主字体**（解析链里第一个能解析的族）决定，
//!   与实际回退字体无关，高度恒等于截断到 `1/64` 的 `line-height`；
//! - 上伸 = `round(ascent) + floor((L - round(ascent) - round(descent)) / 2)`，
//!   下伸 = `L - 上伸`，行盒顶部逐行累加；
//! - 基线 = `top + 上伸`；上伸本身是整数（`round(ascent)` 加整数半行距），
//!   所以基线相对行盒顶部永远是整像素，不需要额外的取整开关；
//! - `line-height: normal` 时行盒 = strut ∪ 各行内盒，每个行内盒 =
//!   `(round(ascent), round(descent) + round(line_gap))`（line gap 全部加在下伸一侧）；
//! - 每行单独构建一个不换行段落绘制，绘制偏移 = `目标基线 - 该段落自身的 alphabetic baseline`。
//!
//! ## 渲染参数定档（P2 文本校准实验结论）
//!
//! 三项参数写死在 [`make_text_style`] 里，**不要**交给 SkParagraph 的默认值：
//!
//! | 参数 | 定档 | 依据 |
//! |---|---|---|
//! | 抗锯齿 | 灰度 `Edging::AntiAlias` | 浏览器基线在 Windows 上用 LCD 子像素抗锯齿，但那只在不透明底、不缩放、不参与动画的合成层里成立；本库是 D3D12 合成 + 脏区重绘，LCD 在半透明底、圆角裁剪、动画中会出彩边，灰度是唯一稳定选择。文本区在 L2 像素门禁里本来就按行盒掩码排除。 |
//! | 亚像素定位 | 开 | 滚动与动画时字形不随整像素跳动；与 Chromium 在高 DPI 下的行为一致。 |
//! | Hinting | `FontHinting::None` | 与亚像素定位互斥。关闭后 advance 保持线性度量，实测行宽与 Chromium 逐值一致（标题「以太网」40.80、描述 135.20、按钮「应用设置」52.80），据此推出的按钮 border box（358.2, 15.96, 86.8×38）与浏览器基线非文本区像素差为 0。 |

use std::collections::HashMap;
use std::rc::Rc;

use skia_safe::font::Edging;
use skia_safe::font_style::{Slant, Weight, Width as FontWidth};
use skia_safe::textlayout::{
    FontCollection, LineMetrics, Paragraph, ParagraphBuilder, ParagraphStyle, StrutStyle,
    TextAlign as SkTextAlign, TextStyle,
};
use skia_safe::{Color as SkColor, Font, FontHinting, FontMgr, FontStyle, Typeface};

use crate::bitmap;
use crate::fallback::{self, FallbackContext, FallbackFont, HanScript, VariationSelector};
use crate::grapheme::grapheme_boundaries;
use crate::layout::{LayoutInner, LinePaint, TextLayout, TextLine};
use crate::style::{
    default_font_family, map_generic, user_locale, LineHeight, NormalizedStyle, TextAlign,
    TextStyleSpec,
};

/// 缓存容量上限。
const CACHE_CAPACITY: usize = 512;
/// 不换行时交给 SkParagraph 的宽度。
const NO_WRAP_WIDTH: f32 = f32::MAX;
/// 自实现省略号使用的字符。
const ELLIPSIS: &str = "\u{2026}";
/// 「整段放得下」的容差：吸收测量与断行之间的浮点噪声。
const WRAP_EPSILON: f32 = 0.01;

/// 主字体度量缓存的键：`(字体栈, 字重, 斜体, 字号位模式)`。
type MetricsKey = (String, u32, bool, u32);
/// 主字体度量缓存：键 → `(ascent, descent, line_gap)`，字体栈解析不到时为 `None`。
type MetricsCache = HashMap<MetricsKey, Option<(f32, f32, f32)>>;
/// 单字度量缓存：键 = `(字体栈, 字重, 斜体, 字号位模式, 码点)`。
type CharMetricsKey = (String, u32, bool, u32, u32);
/// 单字度量缓存：键 → 该字符实际使用的字体的行盒 `(ascent, descent + line_gap)`。
type CharMetricsCache = HashMap<CharMetricsKey, Option<(f32, f32)>>;
/// 字体解析缓存：键 = `(字体栈, 字重, 斜体, 码点, 变体选择符)`。
type CharFontKey = (String, u32, bool, u32, u8);
/// 字体解析缓存：键 → 该字符实际使用的字体。
type CharFontCache = HashMap<CharFontKey, CharFont>;
/// 点阵 strike 缓存：键 = 字体唯一 ID，值 = EBLC 里列出的 ppem（无点阵时为 `None`）。
type StrikeCache = HashMap<u32, Option<Vec<u8>>>;

/// 单个字符（字素簇首字符）实际使用的字体。
#[derive(Clone)]
enum CharFont {
    /// 解析链（字体栈 + 默认字体）里第一个含该字形的族。
    Chain(Typeface),
    /// Blink 系统回退链给出的字体。
    Fallback(FallbackFont),
    /// 全部解析失败，交给 SkParagraph 自己兜底。
    Unresolved,
}

/// 一段连续文本的字体 run：族列表 = 解析链 + `extra`，字重/斜体取 `style`。
struct FontRun {
    start: usize,
    end: usize,
    /// 需要追加到解析链后面的回退族（`None` 表示解析链本身就能覆盖）。
    extra: Option<String>,
    style: FontStyle,
    /// 该 run 实际使用的字体（解析链命中或系统回退），点阵度量要用。
    face: Option<Typeface>,
}

#[derive(Hash, PartialEq, Eq)]
struct CacheKey {
    text: String,
    families: Vec<String>,
    size_bits: u32,
    weight: u16,
    italic: bool,
    color_argb: u32,
    letter_spacing_bits: u32,
    line_height_kind: u8,
    line_height_bits: u32,
    tabular_nums: bool,
    max_width_bits: u32,
    wrap: bool,
    align: TextAlign,
    max_lines: Option<usize>,
}

struct CacheEntry {
    layout: Rc<LayoutInner>,
    tick: u64,
}

/// 文本引擎。
pub struct TextEngine {
    font_collection: FontCollection,
    font_mgr: FontMgr,
    /// (字体栈, 字重, 斜体, 字号) → 主字体的 `(ascent, descent, line_gap)`，取整到整数像素。
    metrics_cache: MetricsCache,
    /// (字体栈, 字重, 斜体, 字号, 码点) → 该字符实际字体的行盒 `(ascent, descent + line_gap)`。
    char_metrics_cache: CharMetricsCache,
    /// (字体栈, 字重, 斜体, 码点, 变体选择符) → 该字符实际使用的字体。
    char_font_cache: CharFontCache,
    /// 字体唯一 ID → 内嵌点阵 strike 的 ppem 列表（无点阵为 `None`）。
    strike_cache: StrikeCache,
    cache: HashMap<CacheKey, CacheEntry>,
    tick: u64,
}

impl Default for TextEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TextEngine {
    pub fn new() -> Self {
        let mut font_collection = FontCollection::new();
        let font_mgr = FontMgr::new();
        font_collection.set_default_font_manager(font_mgr.clone(), None);
        Self {
            font_collection,
            font_mgr,
            metrics_cache: HashMap::new(),
            char_metrics_cache: HashMap::new(),
            char_font_cache: HashMap::new(),
            strike_cache: HashMap::new(),
            cache: HashMap::new(),
            tick: 0,
        }
    }

    /// 排版一段文本（到达 `max_width` 时换行）。
    ///
    /// - `max_width = None` 表示不换行。
    /// - `max_lines = Some(n)` 时行数超出部分用自实现省略号截断（`n` 至少为 1）。
    pub fn layout(
        &mut self,
        text: &str,
        style: &TextStyleSpec,
        max_width: Option<f32>,
        align: TextAlign,
        max_lines: Option<usize>,
    ) -> TextLayout {
        self.layout_impl(text, style, max_width, true, align, max_lines)
    }

    /// 不换行排版（`white-space: nowrap | pre`）。
    ///
    /// `box_width` 只作为**对齐盒宽**与**省略号截断上限**，不会让文本换行：
    /// 省略号模式下文本按整行排版，超出 `box_width`（或超出 `max_lines` 行）时才截断。
    pub fn layout_nowrap(
        &mut self,
        text: &str,
        style: &TextStyleSpec,
        box_width: Option<f32>,
        align: TextAlign,
        max_lines: Option<usize>,
    ) -> TextLayout {
        self.layout_impl(text, style, box_width, false, align, max_lines)
    }

    fn layout_impl(
        &mut self,
        text: &str,
        style: &TextStyleSpec,
        max_width: Option<f32>,
        wrap: bool,
        align: TextAlign,
        max_lines: Option<usize>,
    ) -> TextLayout {
        let norm = NormalizedStyle::from_spec(style);
        let wrap_width = sanitize_width(max_width);
        let key = CacheKey {
            text: text.to_string(),
            families: norm.families.clone(),
            size_bits: norm.size.to_bits(),
            weight: norm.weight,
            italic: norm.italic,
            color_argb: norm.color_argb,
            letter_spacing_bits: norm.letter_spacing.to_bits(),
            line_height_kind: line_height_kind(norm.line_height),
            line_height_bits: line_height_bits(norm.line_height),
            tabular_nums: norm.tabular_nums,
            max_width_bits: wrap_width.to_bits(),
            wrap,
            align,
            max_lines: max_lines.map(|n| n.max(1)),
        };
        self.tick += 1;
        if let Some(entry) = self.cache.get_mut(&key) {
            entry.tick = self.tick;
            return TextLayout {
                inner: entry.layout.clone(),
            };
        }
        let inner = Rc::new(self.build(text, &norm, wrap_width, wrap, align, max_lines));
        if self.cache.len() >= CACHE_CAPACITY {
            let oldest = self.cache.values().map(|e| e.tick).min();
            if let Some(oldest) = oldest {
                self.cache.retain(|_, e| e.tick != oldest);
            }
        }
        self.cache.insert(
            key,
            CacheEntry {
                layout: inner.clone(),
                tick: self.tick,
            },
        );
        TextLayout { inner }
    }

    /// 清空排版缓存。
    pub fn clear_cache(&mut self) {
        self.cache.clear();
    }

    /// 当前缓存条目数。
    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }

    /// 按 Chromium 口径算行盒：`(上伸, 下伸)`，两者之和恒等于 `line-height`。
    ///
    /// **显式 `line-height`**（`Multiplier` / `Px`）时行盒只由**主字体**（字体栈里第一个
    /// 能解析的族）决定，与文本实际用到哪些回退字体无关：每个行内盒的 `FontHeight` 都取
    /// 自同一个主字体，所以整行的行盒就是单个行内盒的并集，高度恰好等于 `L`。
    /// 浏览器实测（11/12/13/16/20px Arial × 纯拉丁 / 纯中文 / 混排 × 4 组行高）三种文本
    /// 的行盒完全一致。SkParagraph 反过来按实际 run 的字体取并集，一旦文本里出现回退字体，
    /// 各 run 的 `(a - d)` 不相等，行盒就会比 Chromium 高零点几像素，并且沿纵向逐层累积。
    ///
    /// 口径（由 `fixtures/probes/p3-demo.json` 的 13 组字号/行高反推并逐条验证）：
    ///
    /// - `a` / `d` = 主字体 ascent / descent **取整到整数像素**（Blink `SimpleFontData`
    ///   的 `SkScalarRoundToScalar`，与 canvas `fontBoundingBoxAscent` 同源）；
    /// - `L` **截断**到 `1/64`（Blink `LayoutUnit(float)` 走 `ClampTo<int>`，是截断不是四舍五入：
    ///   13px × 1.55 = 20.15 → 1289.6/64，浏览器实测 1289/64 = 20.140625），
    ///   行盒高度恒等于截断后的 `L`；
    /// - 上伸 = `a + floor((L - a - d) / 2)`，下伸 = `L - 上伸`（余量全部留给下伸）。
    ///   26px 那组半行距是 `-3.203`，只有向下取整才得到浏览器实测的 24。
    ///   半行距的基准是 `a + d`，**不含** line gap（实测 16px Arial：`a + d = 17`，
    ///   `L = 21` 时上伸 16 = 14 + 2；按 `a + d + gap = 18` 算会得到 15）。
    ///
    /// **`line-height: normal`** 没有明确的 `L`，行盒是 strut 与全部行内盒的并集，
    /// 每个行内盒 = `(round(ascent), round(descent) + round(line_gap))`
    /// （Blink `FontHeight::AddLeading(nullopt)` 把 line gap 全部加在下伸一侧）。
    /// 浏览器实测 11px Arial：`A = 10, D = 2`；16px Arial：`A = 14, D = 3 + 1 = 4`；
    /// 中文回退到 Noto Sans SC 后 11px `A = 13, D = 3`，16px `A = 19, D = 5`。
    fn line_box(&mut self, norm: &NormalizedStyle) -> Option<(f32, f32)> {
        if !norm.size.is_finite() {
            return None;
        }
        if matches!(norm.line_height, LineHeight::Normal) {
            return self.primary_line_metrics(norm);
        }
        let (a, d) = self.primary_metrics(norm)?;
        let line_height = match norm.line_height {
            LineHeight::Normal => unreachable!("normal 已在上方返回"),
            LineHeight::Multiplier(m) => m.max(0.0) * norm.size,
            LineHeight::Px(px) => px,
        };
        if !line_height.is_finite() || line_height <= 0.0 {
            return None;
        }
        let l = (line_height * 64.0).floor() / 64.0;
        let ascent = a + ((l - a - d) / 2.0).floor();
        Some((ascent, l - ascent))
    }

    /// 主字体在当前样式下的 `(ascent, descent)`（取整到整数像素）。
    ///
    /// 行内盒的**绘制矩形**用的是这个字体盒，而不是带半行距的 `line-height` 盒：
    /// Blink 对行内盒的 `getBoundingClientRect()` 与背景绘制都落在
    /// `[基线 - ascent, 基线 + descent]` 上（实测 `.f-mono` 行高 19.8px，盒高仍是 14 = a + d；
    /// 16px Arial 的行内盒高 17 = 14 + 3，不含 line gap）。
    pub fn font_box(&mut self, style: &TextStyleSpec) -> Option<(f32, f32)> {
        let norm = NormalizedStyle::from_spec(style);
        self.primary_metrics(&norm)
    }

    /// 主字体（解析链里第一个能解析的族）在当前字号下的 `(ascent, descent)`，取整到整数像素。
    fn primary_metrics(&mut self, norm: &NormalizedStyle) -> Option<(f32, f32)> {
        self.primary_font_metrics(norm).map(|(a, d, _)| (a, d))
    }

    /// 主字体的 `line-height: normal` 行盒：`(ascent, descent + line_gap)`。
    fn primary_line_metrics(&mut self, norm: &NormalizedStyle) -> Option<(f32, f32)> {
        self.primary_font_metrics(norm)
            .map(|(a, d, gap)| (a, d + gap))
    }

    /// 主字体的 `(ascent, descent, line_gap)`，三者都取整到整数像素。
    fn primary_font_metrics(&mut self, norm: &NormalizedStyle) -> Option<(f32, f32, f32)> {
        let key = (
            norm.families.join("|"),
            u32::from(norm.weight),
            norm.italic,
            norm.size.to_bits(),
        );
        if let Some(cached) = self.metrics_cache.get(&key) {
            return *cached;
        }
        let style = norm_font_style(norm);
        let metrics = resolved_families(norm)
            .iter()
            .filter_map(|family| self.font_mgr.match_family_style(family, style))
            .next()
            .map(|typeface| {
                let (_, m) = Font::new(typeface, norm.size).metrics();
                ((-m.ascent).round(), m.descent.round(), m.leading.round())
            });
        self.metrics_cache.insert(key, metrics);
        metrics
    }

    /// 文本里所有行内盒（按各自实际字体）的 `(最大 ascent, 最大 descent + line_gap)`。
    ///
    /// Blink 的 `line-height: normal` 行盒是 strut 与全部行内盒的并集：回退字体（如中文字体）
    /// 可能比主字体更高，行盒与基线都会跟着变。SkParagraph 打开 strut 后只看 strut，
    /// 所以这里按字符重新解析一次实际字体。
    fn run_metrics(&mut self, norm: &NormalizedStyle, text: &str) -> Option<(f32, f32)> {
        let mut max_a = f32::NEG_INFINITY;
        let mut max_d = f32::NEG_INFINITY;
        let mut any = false;
        for ch in text.chars() {
            if let Some((a, d)) = self.char_metrics(norm, ch) {
                max_a = max_a.max(a);
                max_d = max_d.max(d);
                any = true;
            }
        }
        any.then_some((max_a, max_d))
    }

    /// 单个字符实际使用的字体的行盒 `(ascent, descent + line_gap)`。
    ///
    /// 解析链与 Blink 一致：字体栈（含泛型映射）→ 默认字体 → Blink 系统回退。
    /// 默认字体必须排在系统回退之前，否则表单控件（`font-family: Arial`）的中文会落到
    /// DWrite 的微软雅黑，行盒比浏览器矮 1px。
    fn char_metrics(&mut self, norm: &NormalizedStyle, ch: char) -> Option<(f32, f32)> {
        let key = (
            norm.families.join("|"),
            u32::from(norm.weight),
            norm.italic,
            norm.size.to_bits(),
            ch as u32,
        );
        if let Some(cached) = self.char_metrics_cache.get(&key) {
            return *cached;
        }
        let typeface = match self.char_font(norm, ch, VariationSelector::None) {
            CharFont::Chain(face) => Some(face),
            CharFont::Fallback(fallback) => Some(fallback.typeface),
            CharFont::Unresolved => None,
        };
        let metrics = typeface.map(|face| {
            let (_, m) = Font::new(face, norm.size).metrics();
            ((-m.ascent).round(), m.descent.round() + m.leading.round())
        });
        self.char_metrics_cache.insert(key, metrics);
        metrics
    }

    /// 单个字符实际使用的字体：解析链（字体栈 + 默认字体）→ Blink 系统回退。
    fn char_font(
        &mut self,
        norm: &NormalizedStyle,
        ch: char,
        vs: VariationSelector,
    ) -> CharFont {
        let key = (
            norm.families.join("|"),
            u32::from(norm.weight),
            norm.italic,
            ch as u32,
            vs.key(),
        );
        if let Some(cached) = self.char_font_cache.get(&key) {
            return cached.clone();
        }
        let style = norm_font_style(norm);
        let code = ch as i32;
        let chain = resolved_families(norm);
        let resolved = chain.iter().find_map(|family| {
            self.font_mgr
                .match_family_style(family, style)
                .filter(|face| face.unichar_to_glyph(code) != 0)
        });
        let font = match resolved {
            Some(face) => CharFont::Chain(face),
            None => {
                let locale = user_locale();
                let ctx = FallbackContext {
                    font_mgr: &self.font_mgr,
                    primary_family: chain.first().map(String::as_str).unwrap_or_default(),
                    monospace: norm
                        .families
                        .iter()
                        .any(|family| map_generic(family).eq_ignore_ascii_case("Consolas")),
                    style,
                    han_script: HanScript::from_locale(locale),
                    locale,
                };
                match fallback::resolve(&ctx, ch, vs) {
                    Some(fallback) => CharFont::Fallback(fallback),
                    None => CharFont::Unresolved,
                }
            }
        };
        self.char_font_cache.insert(key, font.clone());
        font
    }

    /// 把文本按「实际使用的字体」切成 run（按字素簇切，簇内统一用首字符的字体）。
    ///
    /// SkParagraph 自己在族列表里逐字形找第一个含该字形的族，所以回退族只要**追加**到
    /// 解析链后面即可：解析链覆盖不了的字符必然落到回退族上，与 Blink 的选择一致。
    fn font_runs(&mut self, norm: &NormalizedStyle, text: &str) -> Vec<FontRun> {
        let style = norm_font_style(norm);
        let bounds = grapheme_boundaries(text);
        let mut runs: Vec<FontRun> = Vec::new();
        for pair in bounds.windows(2) {
            let (start, end) = (pair[0], pair[1]);
            let cluster = &text[start..end];
            let Some(ch) = cluster.chars().next() else {
                continue;
            };
            let (extra, run_style, face) =
                match self.char_font(norm, ch, VariationSelector::of_cluster(cluster)) {
                    CharFont::Chain(face) => (None, style, Some(face)),
                    CharFont::Fallback(fallback) => (
                        Some(fallback.family.clone()),
                        fallback.style,
                        Some(fallback.typeface.clone()),
                    ),
                    CharFont::Unresolved => (None, style, None),
                };
            match runs.last_mut() {
                Some(last)
                    if last.extra == extra
                        && last.style == run_style
                        && same_face(last.face.as_ref(), face.as_ref()) =>
                {
                    last.end = end;
                }
                _ => runs.push(FontRun {
                    start,
                    end,
                    extra,
                    style: run_style,
                    face,
                }),
            }
        }
        runs
    }

    /// 字体的内嵌点阵 strike ppem 列表（读 EBLC 表，按字体唯一 ID 缓存）。
    fn strike_ppems(&mut self, face: &Typeface) -> Option<Vec<u8>> {
        let id = face.unique_id();
        if let Some(cached) = self.strike_cache.get(&id) {
            return cached.clone();
        }
        let ppems = face
            .copy_table_data(u32::from_be_bytes(*b"EBLC"))
            .and_then(|data| bitmap::strike_ppems(data.as_bytes()));
        self.strike_cache.insert(id, ppems.clone());
        ppems
    }

    /// 点阵度量下的宽度修正量：`Blink advance − Skia advance`（px）。
    ///
    /// 只有带内嵌点阵且 `floor(字号)` 命中 strike 的字体才需要修正，其余恒为 0。
    fn strike_correction(
        &mut self,
        norm: &NormalizedStyle,
        runs: &[FontRun],
        text: &str,
        start: usize,
        end: usize,
    ) -> f32 {
        let mut total = 0.0f32;
        for run in runs {
            let (run_start, run_end) = (run.start.max(start), run.end.min(end));
            if run_start >= run_end {
                continue;
            }
            let Some(face) = run.face.clone() else {
                continue;
            };
            let Some(ppems) = self.strike_ppems(&face) else {
                continue;
            };
            if !bitmap::hits_strike(&ppems, norm.size) {
                continue;
            }
            let regular = if face.is_synthetic_bold() {
                self.font_mgr.match_family_style(
                    face.family_name(),
                    FontStyle::new(Weight::NORMAL, FontWidth::NORMAL, Slant::Upright),
                )
            } else {
                None
            };
            total += bitmap::width_correction(
                &face,
                regular.as_ref(),
                norm.size,
                &text[run_start..run_end],
            );
        }
        total
    }

    fn build(
        &mut self,
        text: &str,
        norm: &NormalizedStyle,
        wrap_width: f32,
        wrap: bool,
        align: TextAlign,
        max_lines: Option<usize>,
    ) -> LayoutInner {
        let families = resolved_families(norm);
        let ts = make_text_style(norm, &families);
        let ps = make_paragraph_style(norm, &ts, &families);

        // 不换行模式：段落按无限宽排版，`wrap_width` 只作为对齐盒宽与省略号上限。
        let has_box = wrap_width < NO_WRAP_WIDTH;
        // SkParagraph 断行时会把行尾字距再算一次：4 个 12px CJK + 0.2px 字距，
        // 报告行宽是 48.8，却要 49.0 才肯放一行。所以断行宽度要补回一个字距，
        // 断行判据才等价于「报告行宽 ≤ 盒宽」。
        let para_width = match (wrap, has_box) {
            (false, _) | (true, false) => NO_WRAP_WIDTH,
            (true, true) => wrap_width + norm.letter_spacing,
        };

        let mut runs = self.font_runs(norm, text);
        let mut paragraph = build_paragraph_runs(
            &self.font_collection,
            &ps,
            norm,
            &families,
            &runs,
            text,
            para_width,
        );
        let mut metrics = paragraph.get_line_metrics();

        // SkParagraph 的断行阈值比报告行宽多出约 1.5~2 个字距（行尾字距被重复计入），
        // 「刚好放得下」的文本会被多拆一行。整段放得下时直接用不换行的排版结果。
        if wrap && has_box && metrics.len() > 1 {
            let unwrapped = build_paragraph_runs(
                &self.font_collection,
                &ps,
                norm,
                &families,
                &runs,
                text,
                NO_WRAP_WIDTH,
            );
            let fits = max_line_width(&unwrapped.get_line_metrics())
                + self.strike_correction(norm, &runs, text, 0, text.len())
                <= wrap_width + WRAP_EPSILON;
            if fits {
                paragraph = unwrapped;
                metrics = paragraph.get_line_metrics();
            }
        }

        let mut truncated: Option<String> = None;
        if let Some(limit) = max_lines.map(|n| n.max(1)) {
            let fit = if has_box {
                wrap_width
            } else {
                max_line_width(&metrics)
            };
            let kept = metrics.len().min(limit);
            // 行数超出，或保留行里有超出可用宽度的（不换行模式的典型情形）
            let overflow_at = (0..kept).find(|&i| (metrics[i].width as f32) > fit);
            if metrics.len() > limit || overflow_at.is_some() {
                let index = overflow_at.unwrap_or(kept - 1);
                let new_text = truncate_with_ellipsis(text, &metrics[index], fit, |s| {
                    self.measure_runs(norm, &ps, s)
                });
                runs = self.font_runs(norm, &new_text);
                paragraph = build_paragraph_runs(
                    &self.font_collection,
                    &ps,
                    norm,
                    &families,
                    &runs,
                    &new_text,
                    para_width,
                );
                metrics = paragraph.get_line_metrics();
                truncated = Some(new_text);
            }
        }
        let final_text = truncated.unwrap_or_else(|| text.to_string());

        if metrics.is_empty() {
            return self.empty_layout(final_text, norm, &ps, &ts);
        }

        let mut lines = Vec::with_capacity(metrics.len());
        let mut top = 0.0f32;
        // 行盒优先用按 Chromium 口径算出的 (上伸, 下伸)；`line-height: normal` 时还要并上
        // 各行内盒（回退字体可能比主字体更高），与 Blink「行盒 = strut ∪ 各行内盒」一致。
        let line_box = self.line_box(norm);
        let union = if matches!(norm.line_height, LineHeight::Normal) {
            match (
                self.primary_line_metrics(norm),
                self.run_metrics(norm, &final_text),
            ) {
                (Some((a, d)), Some((ra, rd))) => Some((a.max(ra), d.max(rd))),
                (Some(pair), None) => Some(pair),
                (None, Some(pair)) => Some(pair),
                (None, None) => None,
            }
        } else {
            None
        };
        for lm in &metrics {
            let (ascent, descent) = union
                .or(line_box)
                .unwrap_or((lm.ascent as f32, lm.descent as f32));
            let height = ascent + descent;
            let start = utf16_to_byte(&final_text, lm.start_index);
            let end = utf16_to_byte(&final_text, lm.end_index);
            lines.push(TextLine {
                x: 0.0,
                top,
                height,
                baseline: top + ascent,
                // 点阵 strike：Blink 用整数 advance，按 run 修正 SkParagraph 的线性度量。
                width: lm.width as f32 + self.strike_correction(norm, &runs, &final_text, start, end),
                start,
                end,
            });
            top += height;
        }

        let width = lines.iter().map(|l| l.width).fold(0.0f32, f32::max);
        // 对齐盒宽：给了盒宽就用盒宽，否则退回最长行宽（此时对齐不产生偏移）
        let block_width = if has_box { wrap_width } else { width };

        let single_full = metrics.len() == 1 && lines[0].start == 0 && lines[0].end == final_text.len();
        let mut reusable = if single_full { Some(paragraph) } else { None };
        let mut paints = Vec::with_capacity(lines.len());
        for line in lines.iter_mut() {
            let x = match align {
                TextAlign::Left => 0.0,
                TextAlign::Center => (block_width - line.width) / 2.0,
                TextAlign::Right => block_width - line.width,
            };
            line.x = x;
            let line_paragraph = match reusable.take() {
                Some(p) => p,
                None => build_paragraph_runs(
                    &self.font_collection,
                    &ps,
                    norm,
                    &families,
                    &clip_runs(&runs, line.start, line.end),
                    &final_text[line.start..line.end],
                    NO_WRAP_WIDTH,
                ),
            };
            let para_baseline = line_paragraph.alphabetic_baseline();
            paints.push(LinePaint {
                paragraph: line_paragraph,
                x,
                baseline: line.baseline,
                para_baseline,
            });
        }

        let height = lines.last().map(|l| l.top + l.height).unwrap_or(0.0);
        let baseline = lines.first().map(|l| l.baseline).unwrap_or(0.0);

        LayoutInner {
            text: final_text,
            lines,
            paints,
            width,
            height,
            baseline,
        }
    }

    /// 空文本：仍然给出一个 strut 行盒（与浏览器一致）。
    fn empty_layout(
        &mut self,
        text: String,
        norm: &NormalizedStyle,
        ps: &ParagraphStyle,
        ts: &TextStyle,
    ) -> LayoutInner {
        let (ascent, descent) = match self.line_box(norm) {
            Some(line_box) => line_box,
            None => {
                let probe = build_paragraph(&self.font_collection, ps, ts, " ", NO_WRAP_WIDTH);
                match probe.get_line_metrics().first() {
                    Some(lm) => (lm.ascent as f32, lm.descent as f32),
                    None => (0.0, 0.0),
                }
            }
        };
        let height = ascent + descent;
        let baseline = ascent;
        LayoutInner {
            text,
            lines: vec![TextLine {
                x: 0.0,
                top: 0.0,
                height,
                baseline,
                width: 0.0,
                start: 0,
                end: 0,
            }],
            paints: Vec::new(),
            width: 0.0,
            height,
            baseline,
        }
    }

    /// 用同一套样式测量一段（不换行）文本的宽度。
    fn measure_runs(&mut self, norm: &NormalizedStyle, ps: &ParagraphStyle, s: &str) -> f32 {
        let families = resolved_families(norm);
        let runs = self.font_runs(norm, s);
        let paragraph = build_paragraph_runs(
            &self.font_collection,
            ps,
            norm,
            &families,
            &runs,
            s,
            NO_WRAP_WIDTH,
        );
        max_line_width(&paragraph.get_line_metrics())
            + self.strike_correction(norm, &runs, s, 0, s.len())
    }
}

fn sanitize_width(max_width: Option<f32>) -> f32 {
    match max_width {
        None => NO_WRAP_WIDTH,
        Some(w) if w.is_nan() || w == f32::INFINITY => NO_WRAP_WIDTH,
        Some(w) if w < 0.0 => 0.0,
        Some(w) => w,
    }
}

fn line_height_kind(lh: LineHeight) -> u8 {
    match lh {
        LineHeight::Normal => 0,
        LineHeight::Multiplier(_) => 1,
        LineHeight::Px(_) => 2,
    }
}

fn line_height_bits(lh: LineHeight) -> u32 {
    match lh {
        LineHeight::Normal => 0,
        LineHeight::Multiplier(m) => m.to_bits(),
        LineHeight::Px(px) => px.to_bits(),
    }
}

fn max_line_width(metrics: &[LineMetrics<'_>]) -> f32 {
    metrics
        .iter()
        .map(|lm| lm.width as f32)
        .fold(0.0f32, f32::max)
}

/// SkParagraph 的下标是 UTF-16 码元，这里换算成字节下标。
fn utf16_to_byte(s: &str, utf16_index: usize) -> usize {
    let mut units = 0usize;
    for (byte, c) in s.char_indices() {
        if units >= utf16_index {
            return byte;
        }
        units += c.len_utf16();
    }
    s.len()
}

/// 归一化样式 → Skia 字重 / 斜体。
fn norm_font_style(norm: &NormalizedStyle) -> FontStyle {
    FontStyle::new(
        Weight::from(i32::from(norm.weight)),
        FontWidth::NORMAL,
        if norm.italic {
            Slant::Italic
        } else {
            Slant::Upright
        },
    )
}

/// 把字体 run 裁到 `[start, end)` 字节区间内，下标改成相对 `start` 的偏移。
fn clip_runs(runs: &[FontRun], start: usize, end: usize) -> Vec<FontRun> {
    runs.iter()
        .filter_map(|run| {
            let run_start = run.start.max(start);
            let run_end = run.end.min(end);
            (run_start < run_end).then(|| FontRun {
                start: run_start - start,
                end: run_end - start,
                extra: run.extra.clone(),
                style: run.style,
                face: run.face.clone(),
            })
        })
        .collect()
}

/// 两个字体是否同一个（按唯一 ID 比对）。
fn same_face(left: Option<&Typeface>, right: Option<&Typeface>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => left.unique_id() == right.unique_id(),
        _ => false,
    }
}

fn make_text_style(norm: &NormalizedStyle, families: &[String]) -> TextStyle {
    let mut ts = TextStyle::new();
    ts.set_font_families(families);
    ts.set_font_size(norm.size);
    // 字重原样传给 SkFontStyle（650 / 800 等非整百值不被归一）。
    ts.set_font_style(norm_font_style(norm));
    ts.set_color(SkColor::new(norm.color_argb));
    ts.set_letter_spacing(norm.letter_spacing);
    // 渲染参数定档（依据见模块文档「渲染参数定档」）：灰度抗锯齿 + 亚像素定位 + 无 hinting。
    ts.set_font_edging(Edging::AntiAlias);
    ts.set_subpixel(true);
    ts.set_font_hinting(FontHinting::None);
    apply_line_height(&mut ts, norm);
    if norm.tabular_nums {
        ts.add_font_feature("tnum", 1);
    }
    ts
}

fn make_strut_style(norm: &NormalizedStyle, families: &[String]) -> StrutStyle {
    let mut ss = StrutStyle::new();
    ss.set_font_families(families);
    ss.set_font_size(norm.size);
    ss.set_font_style(norm_font_style(norm));
    ss.set_leading(0.0);
    match norm.line_height {
        LineHeight::Normal => {
            ss.set_height_override(false);
        }
        LineHeight::Multiplier(m) => {
            ss.set_height(m.max(0.0));
            ss.set_height_override(true);
        }
        LineHeight::Px(px) => {
            ss.set_height((px / norm.size).max(0.0));
            ss.set_height_override(true);
        }
    }
    ss.set_half_leading(true);
    ss.set_force_strut_height(true);
    ss.set_strut_enabled(true);
    ss
}

fn apply_line_height(ts: &mut TextStyle, norm: &NormalizedStyle) {    match norm.line_height {
        LineHeight::Normal => {
            ts.set_height_override(false);
        }
        LineHeight::Multiplier(m) => {
            ts.set_height(m.max(0.0));
            ts.set_height_override(true);
        }
        LineHeight::Px(px) => {
            ts.set_height((px / norm.size).max(0.0));
            ts.set_height_override(true);
        }
    }
    // CSS 半行距：行盒高度固定，多余空间上下均分。
    ts.set_half_leading(true);
}

fn make_paragraph_style(
    norm: &NormalizedStyle,
    ts: &TextStyle,
    families: &[String],
) -> ParagraphStyle {
    let mut ps = ParagraphStyle::new();
    ps.set_text_style(ts);
    // 对齐由本 crate 按行盒宽度自行计算，段落内部一律左对齐。
    ps.set_text_align(SkTextAlign::Left);
    // 省略号由本 crate 自行实现，不使用 SkParagraph 的截断。
    ps.set_max_lines(None);
    ps.set_strut_style(make_strut_style(norm, families));
    ps
}

/// 参与字体解析的完整族列表：CSS 字体栈（泛型名映射成具体族）+ 默认字体阶段。
///
/// Blink 的回退链是「字体栈 → 默认字体 → 系统回退」。默认字体必须排在系统回退之前，
/// 否则字体栈缺中文字体时（表单控件的 `font-family: Arial`）会落到 DWrite 的微软雅黑，
/// `line-height: normal` 的行盒比浏览器矮 1px。列表同时交给 SkParagraph，
/// 保证渲染用的字体与 [`TextEngine::char_metrics`] 算行盒用的字体是同一个。
fn resolved_families(norm: &NormalizedStyle) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(norm.families.len() + 1);
    for family in &norm.families {
        let mapped = map_generic(family);
        if !out.iter().any(|f| f.eq_ignore_ascii_case(mapped)) {
            out.push(mapped.to_string());
        }
    }
    let default = default_font_family();
    if !out.iter().any(|f| f.eq_ignore_ascii_case(default)) {
        out.push(default.to_string());
    }
    out
}

fn build_paragraph(
    font_collection: &FontCollection,
    ps: &ParagraphStyle,
    ts: &TextStyle,
    text: &str,
    width: f32,
) -> Paragraph {
    let mut builder = ParagraphBuilder::new(ps, font_collection);
    builder.push_style(ts);
    builder.add_text(text);
    let mut paragraph = builder.build();
    paragraph.layout(width);
    paragraph
}

/// 按字体 run 构建段落：每个 run 的族列表 = 解析链 + 该 run 的回退族。
///
/// 与 Blink 的字体选择一致：解析链覆盖不了的字符落到回退族上，而不是 SkParagraph 自己
/// 调 DWrite 的系统回退（两者的选择并不一致，见 [`crate::fallback`]）。
fn build_paragraph_runs(
    font_collection: &FontCollection,
    ps: &ParagraphStyle,
    norm: &NormalizedStyle,
    chain: &[String],
    runs: &[FontRun],
    text: &str,
    width: f32,
) -> Paragraph {
    let mut builder = ParagraphBuilder::new(ps, font_collection);
    if runs.is_empty() {
        let ts = make_text_style(norm, chain);
        builder.push_style(&ts);
        builder.add_text(text);
    } else {
        for run in runs {
            let mut families: Vec<String> = chain.to_vec();
            if let Some(extra) = &run.extra {
                if !families.iter().any(|family| family.eq_ignore_ascii_case(extra)) {
                    families.push(extra.clone());
                }
            }
            let mut ts = make_text_style(norm, &families);
            ts.set_font_style(run.style);
            builder.push_style(&ts);
            builder.add_text(&text[run.start..run.end]);
        }
    }
    let mut paragraph = builder.build();
    paragraph.layout(width);
    paragraph
}

/// 保留前 `limit` 行，把最后一行按字素簇缩短到 `fit` 以内并追加省略号。
fn truncate_with_ellipsis(
    text: &str,
    kept: &LineMetrics<'_>,
    fit: f32,
    mut measure: impl FnMut(&str) -> f32,
) -> String {
    let start = utf16_to_byte(text, kept.start_index);
    let end = utf16_to_byte(text, kept.end_excluding_whitespaces).max(start);
    let line = &text[start..end];
    let bounds = grapheme_boundaries(line);
    let last = bounds.len() - 1;

    let mut fits = |k: usize| -> bool {
        let mut candidate = String::with_capacity(bounds[k] + ELLIPSIS.len());
        candidate.push_str(&line[..bounds[k]]);
        candidate.push_str(ELLIPSIS);
        measure(&candidate) <= fit
    };

    let mut best = 0usize;
    if fits(last) {
        best = last;
    } else {
        let mut lo = 0usize;
        let mut hi = last;
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if fits(mid) {
                best = mid;
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        while best > 0 && !fits(best) {
            best -= 1;
        }
    }

    let mut out = String::with_capacity(start + bounds[best] + ELLIPSIS.len());
    out.push_str(&text[..start]);
    out.push_str(&line[..bounds[best]]);
    out.push_str(ELLIPSIS);
    out
}
