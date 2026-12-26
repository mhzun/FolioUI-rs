//! 行内格式化上下文（IFC）：空白折叠、`text-transform`、断行、行盒与垂直对齐。
//!
//! ## 流程
//!
//! 1. **分类**（[`plan`]）：只读扫描块容器的子节点，判定它能否建立 IFC，给出
//!    「纯行内」/「块级与行内混排」/「全是空白」/「退回块级化」四种结论；
//! 2. **扁平化**（[`flatten`]）：把行内内容树展开成 token 流（字符 / 原子行内盒 /
//!    行内盒起止标记 / 硬换行），同时完成空白折叠与 `text-transform`；
//! 3. **断行**：按断行机会把 token 流切成行（贪心），`nowrap` / `pre` 不换行；
//! 4. **行盒**：strut + 各片段按 `vertical-align` 对齐，求出行盒高度与基线；
//! 5. **落位**（[`emit_line`]）：每个文本片段 / 行内盒片段各得一个 `LayoutNode`，
//!    原子行内盒复用构建期节点、只改位置。
//!
//! ## 纯空白内容
//!
//! 只含可折叠空白的行内内容在块级格式化上下文里被完全丢弃（不是「高度为 0」，是不参与布局）：
//!
//! - 块容器的子节点序列里，连续行内内容全是空白且两侧都是块级盒（或在容器首 / 尾）时，
//!   这段空白不生成匿名块盒、不生成行盒；
//! - 块容器整段行内内容都是空白时，容器不建立 IFC（[`Plan::Blank`]），不产生任何行盒；
//! - flex / grid 容器里只含空白的匿名项不渲染（等同 `display: none`）。
//!
//! `white-space: pre` / `pre-wrap` / `pre-line` 保留的空白不算「纯空白」。
//!
//! ## 数据模型
//!
//! - 一个源文本节点跨 N 个行盒就生成 N 个 `LayoutKind::Text` 节点（`source` 相同）；
//! - `display: inline` 的元素跨行时按片段生成多个 `LayoutKind::Element` 节点；
//! - 原子行内盒（`inline-block` / 被替换元素）不拆片段，taffy 子树独立布局，
//!   外边距盒参与行盒计算；
//! - 片段 id 恒大于其父 id（片段在最终排版期一次性追加到 `nodes` 末尾）。
//!
//! ## 已知简化
//!
//! - `text-align: justify` 按 `left` 处理；
//! - `vertical-align` 的 `sub` / `super` / 长度值用 em 近似（缺字体度量）；
//! - `text-top` / `text-bottom` 退化为 `top` / `bottom`；
//! - 行内盒片段的绘制矩形固定按基线对齐（不跟随自身的 `vertical-align` 偏移）；
//! - 行内盒的 `position: relative` 偏移不生效。

use folio_css::to_text;
use folio_style::computed::{
    BorderStyle, Display, Position, TextAlign, TextOverflow, TextTransform, WhiteSpace, WordBreak,
};
use folio_style::{ComputedStyle, NodeId, StyledNode, Tree};
use folio_text::{TextAlign as LineAlign, TextEngine, TextLayout};
use folio_values::{parse_length, Length, LengthCtx};

use crate::measure::text_spec;
use crate::tree::FLAG_MANUAL;
use crate::{default_style, LayoutId, LayoutKind, LayoutNode};

// —— 构建期结构 ——

/// 行内内容树的一个节点（分类期产出，尚未分配布局节点）。
#[derive(Debug, Clone)]
pub(crate) enum PlanItem {
    /// 文本节点；`kind` 为 `Text`（源文本节点）或 `Before` / `After`（伪元素 `content`）。
    Text { src: NodeId, kind: LayoutKind },
    /// `display: inline` 的元素或伪元素盒子。
    Inline {
        src: NodeId,
        kind: LayoutKind,
        children: Vec<PlanItem>,
    },
    /// 原子行内盒。
    Atomic { src: NodeId, kind: LayoutKind },
}

/// 块容器子节点的一段。
#[derive(Debug, Clone)]
pub(crate) enum Segment {
    /// 连续的行内内容。
    Inline(Vec<PlanItem>),
    /// 块级（或脱离文档流）的盒子。
    Block { src: NodeId, kind: LayoutKind },
}

/// 块容器子节点的分类结论。
#[derive(Debug, Clone)]
pub(crate) enum Plan {
    /// 全部是行内内容：容器自身建立 IFC。
    Pure(Vec<PlanItem>),
    /// 块级与行内混排：按文档顺序给出各段，行内段各自包进匿名块盒。
    Mixed(Vec<Segment>),
    /// 行内内容全是可折叠空白：不生成任何行盒，也不生成任何文本盒子。
    Blank,
    /// 不适合 IFC：按现有方式块级化。
    Blockified,
}

/// 落位后的行内内容树（原子行内盒的布局节点已就位）。
#[derive(Debug, Clone)]
pub(crate) enum InlineItem {
    Text { src: NodeId, kind: LayoutKind },
    Inline {
        src: NodeId,
        kind: LayoutKind,
        children: Vec<InlineItem>,
    },
    Atomic {
        src: NodeId,
        kind: LayoutKind,
        layout: LayoutId,
    },
}

/// 一个 IFC 的静态描述。
#[derive(Debug, Clone)]
pub(crate) struct Ifc {
    /// IFC 根的源节点与种类（块容器自身，或匿名块盒）。
    pub root_src: NodeId,
    pub root_kind: LayoutKind,
    pub items: Vec<InlineItem>,
}

/// 原子行内盒的固有尺寸与基线（度量期缓存）。
#[derive(Debug, Clone, Copy)]
pub(crate) struct AtomicInfo {
    pub max_width: f32,
    pub min_width: f32,
    /// 当前生效布局的 border box 尺寸。
    pub width: f32,
    pub height: f32,
    /// `[上, 右, 下, 左]` 外边距。
    pub margin: [f32; 4],
    /// 外边距盒顶部到基线的距离。
    pub baseline: f32,
}

impl AtomicInfo {
    /// 外边距盒宽度。
    pub(crate) fn margin_width(&self) -> f32 {
        self.margin[1] + self.margin[3] + self.width
    }

    /// 外边距盒高度。
    pub(crate) fn margin_height(&self) -> f32 {
        self.margin[0] + self.margin[2] + self.height
    }
}

/// 片段相对 IFC 根内容盒原点的偏移（`resolve_geometry` 负责换算成绝对坐标）。
#[derive(Debug, Clone, Copy)]
pub(crate) struct InlinePos {
    pub root: LayoutId,
    pub x: f32,
    pub y: f32,
}

// —— 样式与文本取值 ——

/// 被替换元素：这些标签的 `display: inline` 盒子是原子行内盒。
const REPLACED: &[&str] = &["img", "svg", "input", "button", "select", "textarea"];

fn is_replaced(tree: &Tree, src: NodeId) -> bool {
    tree.is_element(src) && REPLACED.contains(&tree.node(src).tag.as_str())
}

fn entry_style(styled: &[StyledNode], src: NodeId) -> &ComputedStyle {
    styled
        .get(src)
        .map(|entry| &entry.style)
        .unwrap_or_else(|| default_style())
}

fn pseudo_style(styled: &[StyledNode], src: NodeId, after: bool) -> Option<&ComputedStyle> {
    let entry = styled.get(src)?;
    if after {
        entry.after.as_deref()
    } else {
        entry.before.as_deref()
    }
}

/// 非元素盒（伪元素 / 阴影盒）自身的计算样式；元素盒返回 `None`。
fn shadow_style(styled: &[StyledNode], src: NodeId, kind: LayoutKind) -> Option<&ComputedStyle> {
    let entry = styled.get(src)?;
    match kind {
        LayoutKind::Before => entry.before.as_deref(),
        LayoutKind::After => entry.after.as_deref(),
        LayoutKind::Placeholder => entry.placeholder.as_deref(),
        LayoutKind::SwatchWrapper => entry.swatch_wrapper.as_deref(),
        LayoutKind::Swatch => entry.swatch.as_deref(),
        LayoutKind::Element | LayoutKind::Text => None,
    }
}

/// 盒子（元素或伪元素）自身的计算样式。
pub(crate) fn box_style(styled: &[StyledNode], src: NodeId, kind: LayoutKind) -> &ComputedStyle {
    shadow_style(styled, src, kind).unwrap_or_else(|| entry_style(styled, src))
}

/// 文本内容与其计算样式；`Text` 取 DOM 父元素的样式（继承链），伪元素取自身样式。
fn text_of<'a>(
    tree: &'a Tree,
    styled: &'a [StyledNode],
    src: NodeId,
    kind: LayoutKind,
) -> (&'a str, &'a ComputedStyle) {
    match kind {
        LayoutKind::Before | LayoutKind::After => {
            let style = box_style(styled, src, kind);
            (style.content.as_deref().unwrap_or(""), style)
        }
        LayoutKind::Placeholder => {
            let style = box_style(styled, src, kind);
            let text = folio_style::form::placeholder_text(tree, src).unwrap_or("");
            (text, style)
        }
        _ => {
            let text = if src < tree.len() {
                tree.node(src).text.as_str()
            } else {
                ""
            };
            let style = tree
                .parent(src)
                .and_then(|parent| styled.get(parent))
                .map(|entry| &entry.style)
                .or_else(|| styled.get(src).map(|entry| &entry.style))
                .unwrap_or_else(|| default_style());
            (text, style)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Block,
    Inline,
    Atomic,
}

fn level_of(tree: &Tree, src: NodeId, style: &ComputedStyle) -> Level {
    match style.display {
        Display::Inline => {
            if is_replaced(tree, src) {
                Level::Atomic
            } else {
                Level::Inline
            }
        }
        Display::InlineBlock => Level::Atomic,
        Display::InlineFlex | Display::InlineGrid | Display::InlineTable => Level::Atomic,
        _ => Level::Block,
    }
}

fn is_oof(style: &ComputedStyle) -> bool {
    matches!(style.position, Position::Absolute | Position::Fixed)
}

// —— 分类 ——

/// 扫描一个块容器的子节点，判定它能否建立 IFC。
pub(crate) fn plan(tree: &Tree, styled: &[StyledNode], src: NodeId) -> Plan {
    let mut scan = Scan {
        tree,
        styled,
        segments: Vec::new(),
        run: Vec::new(),
        has_inline: false,
        has_block: false,
        depth: 0,
        path: Vec::new(),
    };
    let pseudo_before = pseudo_style(styled, src, false).is_some();
    let pseudo_after = pseudo_style(styled, src, true).is_some();
    if pseudo_before && !scan.top_box(src, LayoutKind::Before) {
        return Plan::Blockified;
    }
    for &child in tree.children(src) {
        if !scan.top_node(child) {
            return Plan::Blockified;
        }
    }
    if pseudo_after && !scan.top_box(src, LayoutKind::After) {
        return Plan::Blockified;
    }
    scan.flush();
    if !scan.has_inline {
        return Plan::Blockified;
    }
    if !scan.has_block {
        let items: Vec<PlanItem> = scan
            .segments
            .into_iter()
            .filter_map(|segment| match segment {
                Segment::Inline(items) => Some(items),
                Segment::Block { .. } => None,
            })
            .flatten()
            .collect();
        // 整段行内内容都是可折叠空白：不生成任何行盒（Chromium 的行为是完全丢弃）。
        if run_is_empty(tree, styled, &items) {
            return Plan::Blank;
        }
        return Plan::Pure(items);
    }
    // 混排：只含可折叠空白的行内段不生成匿名块盒（CSS 2.1 §9.2.1.1）。
    let segments = scan
        .segments
        .into_iter()
        .filter(|segment| match segment {
            Segment::Inline(items) => !run_is_empty(tree, styled, items),
            Segment::Block { .. } => true,
        })
        .collect();
    Plan::Mixed(segments)
}

struct Scan<'a> {
    tree: &'a Tree,
    styled: &'a [StyledNode],
    segments: Vec<Segment>,
    run: Vec<PlanItem>,
    has_inline: bool,
    has_block: bool,
    /// 递归深度：循环引用 / 异常深的树在这里截断（退回块级化）。
    depth: u32,
    /// 当前路径上的源节点：出现环时不再展开。
    path: Vec<NodeId>,
}

/// 分类递归深度上限（与盒子树构建一致）。
const SCAN_MAX_DEPTH: u32 = 512;

impl<'a> Scan<'a> {
    fn flush(&mut self) {
        if !self.run.is_empty() {
            self.segments
                .push(Segment::Inline(std::mem::take(&mut self.run)));
        }
    }

    fn style_of(&self, src: NodeId, kind: LayoutKind) -> Option<&'a ComputedStyle> {
        match kind {
            LayoutKind::Before => pseudo_style(self.styled, src, false),
            LayoutKind::After => pseudo_style(self.styled, src, true),
            LayoutKind::Placeholder => self
                .styled
                .get(src)
                .and_then(|entry| entry.placeholder.as_deref()),
            LayoutKind::SwatchWrapper => self
                .styled
                .get(src)
                .and_then(|entry| entry.swatch_wrapper.as_deref()),
            LayoutKind::Swatch => self.styled.get(src).and_then(|entry| entry.swatch.as_deref()),
            _ => self.styled.get(src).map(|entry| &entry.style),
        }
    }

    /// 容器直接子级的伪元素。
    fn top_box(&mut self, src: NodeId, kind: LayoutKind) -> bool {
        let Some(style) = self.style_of(src, kind) else {
            return true;
        };
        match style.display {
            Display::None | Display::Contents => true,
            _ => {
                let level = level_of(self.tree, src, style);
                if is_oof(style) || level == Level::Block {
                    self.flush();
                    self.segments.push(Segment::Block { src, kind });
                    self.has_block = true;
                    return true;
                }
                self.has_inline = true;
                match level {
                    Level::Atomic => self.run.push(PlanItem::Atomic { src, kind }),
                    _ => {
                        let empty = style.content.as_deref().unwrap_or("").is_empty();
                        if empty {
                            self.run
                                .push(PlanItem::Inline { src, kind, children: Vec::new() });
                        } else {
                            self.run.push(PlanItem::Text { src, kind });
                        }
                    }
                }
                true
            }
        }
    }

    /// 容器直接子级的源节点。
    fn top_node(&mut self, src: NodeId) -> bool {
        if src >= self.tree.len() {
            return true;
        }
        if !self.tree.is_element(src) {
            self.run.push(PlanItem::Text { src, kind: LayoutKind::Text });
            self.has_inline = true;
            return true;
        }
        let style = entry_style(self.styled, src);
        match style.display {
            Display::None => true,
            Display::Contents => {
                let mut out = Vec::new();
                self.splice(src, &mut out, true)
            }
            _ => {
                let level = level_of(self.tree, src, style);
                if is_oof(style) || level == Level::Block {
                    self.flush();
                    self.segments.push(Segment::Block { src, kind: LayoutKind::Element });
                    self.has_block = true;
                    return true;
                }
                self.has_inline = true;
                match level {
                    Level::Atomic => {
                        self.run
                            .push(PlanItem::Atomic { src, kind: LayoutKind::Element });
                        true
                    }
                    _ => {
                        let mut out = Vec::new();
                        if !self.splice(src, &mut out, false) {
                            return false;
                        }
                        self.run.push(PlanItem::Inline {
                            src,
                            kind: LayoutKind::Element,
                            children: out,
                        });
                        true
                    }
                }
            }
        }
    }

    /// 展开 `display: contents`（`top = true`）或收集行内盒的内容（`top = false`）。
    ///
    /// 行内盒里出现块级盒或脱离文档流的盒子时返回 `false`。
    fn splice(&mut self, src: NodeId, out: &mut Vec<PlanItem>, top: bool) -> bool {
        if self.depth >= SCAN_MAX_DEPTH || self.path.contains(&src) {
            return false;
        }
        self.path.push(src);
        self.depth += 1;
        let pseudo_before = pseudo_style(self.styled, src, false).is_some();
        let pseudo_after = pseudo_style(self.styled, src, true).is_some();
        let mut ok = true;
        if pseudo_before && !self.inline_box(src, LayoutKind::Before, out, top) {
            ok = false;
        }
        if ok {
            for &child in self.tree.children(src) {
                if !self.inline_node(child, out, top) {
                    ok = false;
                    break;
                }
            }
        }
        if ok && pseudo_after && !self.inline_box(src, LayoutKind::After, out, top) {
            ok = false;
        }
        self.depth -= 1;
        self.path.pop();
        ok
    }

    fn push_item(&mut self, item: PlanItem, out: &mut Vec<PlanItem>, top: bool) {
        if top {
            self.run.push(item);
        } else {
            out.push(item);
        }
    }

    fn inline_box(
        &mut self,
        src: NodeId,
        kind: LayoutKind,
        out: &mut Vec<PlanItem>,
        top: bool,
    ) -> bool {
        let Some(style) = self.style_of(src, kind) else {
            return true;
        };
        match style.display {
            Display::None => true,
            Display::Contents => {
                self.push_item(PlanItem::Inline { src, kind, children: Vec::new() }, out, top);
                true
            }
            _ => {
                let level = level_of(self.tree, src, style);
                if is_oof(style) || level == Level::Block {
                    return false;
                }
                if level == Level::Atomic {
                    self.push_item(PlanItem::Atomic { src, kind }, out, top);
                    return true;
                }
                let content = style.content.as_deref().unwrap_or("");
                if content.is_empty() {
                    self.push_item(PlanItem::Inline { src, kind, children: Vec::new() }, out, top);
                } else {
                    self.push_item(PlanItem::Text { src, kind }, out, top);
                }
                true
            }
        }
    }

    fn inline_node(&mut self, src: NodeId, out: &mut Vec<PlanItem>, top: bool) -> bool {
        if src >= self.tree.len() {
            return true;
        }
        if !self.tree.is_element(src) {
            self.push_item(PlanItem::Text { src, kind: LayoutKind::Text }, out, top);
            return true;
        }
        let style = entry_style(self.styled, src);
        match style.display {
            Display::None => true,
            Display::Contents => self.splice(src, out, top),
            _ => {
                let level = level_of(self.tree, src, style);
                if is_oof(style) || level == Level::Block {
                    return false;
                }
                match level {
                    Level::Atomic => {
                        self.push_item(PlanItem::Atomic { src, kind: LayoutKind::Element }, out, top);
                        true
                    }
                    _ => {
                        let mut children = Vec::new();
                        if !self.splice(src, &mut children, false) {
                            return false;
                        }
                        self.push_item(
                            PlanItem::Inline { src, kind: LayoutKind::Element, children },
                            out,
                            top,
                        );
                        true
                    }
                }
            }
        }
    }
}

/// 这一段行内内容是否会被完全折叠掉（不生成匿名块盒）。
fn run_is_empty(tree: &Tree, styled: &[StyledNode], items: &[PlanItem]) -> bool {
    !items
        .iter()
        .any(|item| item_has_content(tree, styled, item))
}

fn item_has_content(tree: &Tree, styled: &[StyledNode], item: &PlanItem) -> bool {
    match item {
        PlanItem::Atomic { .. } => true,
        PlanItem::Text { src, kind } => {
            let (text, style) = text_of(tree, styled, *src, *kind);
            !all_collapsible(text, style.white_space)
        }
        PlanItem::Inline { src, kind, children } => {
            let style = box_style(styled, *src, *kind);
            if has_insets(style) {
                return true;
            }
            children
                .iter()
                .any(|child| item_has_content(tree, styled, child))
        }
    }
}

fn has_insets(style: &ComputedStyle) -> bool {
    let nonzero = |len: &Length| !matches!(len, Length::Px(v) if *v == 0.0);
    nonzero(&style.margin.left)
        || nonzero(&style.margin.right)
        || nonzero(&style.padding.left)
        || nonzero(&style.padding.right)
        || style.border_width.left > 0.0
        || style.border_width.right > 0.0
}

fn all_collapsible(text: &str, white_space: WhiteSpace) -> bool {
    match white_space {
        // 保留空白 / 保留换行：只有空串才不产生行盒。
        WhiteSpace::Pre | WhiteSpace::PreWrap | WhiteSpace::BreakSpaces => text.is_empty(),
        // `pre-line` 保留换行：含 `\n` 就有硬换行，必然产生行盒。
        WhiteSpace::PreLine => !text.contains('\n') && text.chars().all(is_ascii_ws),
        _ => text.chars().all(is_ascii_ws),
    }
}

/// 源文本节点是否只有可折叠空白。
///
/// 这类节点在块级格式化上下文里完全不参与布局：块级化（行内盒里出现块级盒）时
/// 不生成盒子，flex / grid 容器里的匿名项等同 `display: none`（CSS Flexbox §4）。
pub(crate) fn is_blank_text(tree: &Tree, styled: &[StyledNode], src: NodeId) -> bool {
    if src >= tree.len() || tree.is_element(src) {
        return false;
    }
    let (text, style) = text_of(tree, styled, src, LayoutKind::Text);
    all_collapsible(text, style.white_space)
}

fn is_ascii_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{000C}')
}

// —— 扁平化 ——

/// 一个行内盒（元素或伪元素）。
struct BoxInfo<'a> {
    src: NodeId,
    kind: LayoutKind,
    style: &'a ComputedStyle,
    margin: [f32; 4],
    border: [f32; 4],
    padding: [f32; 4],
}

impl BoxInfo<'_> {
    /// 水平前沿（margin + border + padding）。
    fn lead(&self) -> f32 {
        self.margin[3] + self.border[3] + self.padding[3]
    }

    /// 水平后沿。
    fn trail(&self) -> f32 {
        self.margin[1] + self.border[1] + self.padding[1]
    }

    /// 垂直方向 border + padding（上）。
    fn vtop(&self) -> f32 {
        self.border[0] + self.padding[0]
    }

    /// 垂直方向 border + padding（下）。
    fn vbottom(&self) -> f32 {
        self.border[2] + self.padding[2]
    }
}

/// 一段文本或一个原子行内盒。
enum Flat<'a> {
    Text {
        src: NodeId,
        kind: LayoutKind,
        style: &'a ComputedStyle,
    },
    Atomic {
        #[allow(dead_code)]
        src: NodeId,
        #[allow(dead_code)]
        kind: LayoutKind,
        style: &'a ComputedStyle,
        layout: LayoutId,
    },
}

enum Tok {
    Char { c: char, flat: u32, collapsible: bool },
    HardBreak,
    Atomic { flat: u32 },
    BoxOpen { b: u32 },
    BoxClose { b: u32 },
    /// 空行内盒（无内容但有非零 inset）：独立成一个零宽单元。
    EmptyBox { b: u32 },
}

impl Tok {
    fn significant(&self) -> bool {
        !matches!(self, Tok::BoxOpen { .. } | Tok::BoxClose { .. })
    }
}

/// 解析后的 token 流与配套信息。
struct Stream<'a> {
    boxes: Vec<BoxInfo<'a>>,
    flats: Vec<Flat<'a>>,
    toks: Vec<Tok>,
    /// 有效 token 的下标。
    sig: Vec<usize>,
}

fn transform_text(text: &str, transform: TextTransform) -> String {
    match transform {
        TextTransform::None => text.to_string(),
        TextTransform::Uppercase => text.to_uppercase(),
        TextTransform::Lowercase => text.to_lowercase(),
        TextTransform::Capitalize => capitalize(text),
    }
}

/// `text-transform: capitalize`：每个「词」首字母大写。
///
/// 词边界按 Unicode 词边界近似：字母数字算词内字符，其余（含 CJK 表意文字）算分隔符，
/// 因此 CJK 不会被误伤，而「中文abc」得到「中文Abc」。
fn capitalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at_word_start = true;
    for c in text.chars() {
        if c.is_alphanumeric() && !is_cjk(c) {
            if at_word_start {
                out.extend(c.to_uppercase());
            } else {
                out.push(c);
            }
            at_word_start = false;
        } else {
            out.push(c);
            at_word_start = true;
        }
    }
    out
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x115F
        | 0x2E80..=0x303E
        | 0x3041..=0x33FF
        | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xA000..=0xA4CF
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x20000..=0x2FA1F
        | 0x30000..=0x3134A)
}

/// 行首禁止断行（闭合标点）。
fn no_break_before(c: char) -> bool {
    matches!(
        c,
        ')' | ']' | '}' | ',' | '.' | ';' | ':' | '!' | '?' | '%'
            | '、' | '。' | '，' | '．' | '：' | '；' | '！' | '？'
            | '）' | '」' | '』' | '】' | '》' | '〉' | '”' | '’'
    )
}

/// 行尾禁止断行（起始标点）。
fn no_break_after(c: char) -> bool {
    matches!(
        c,
        '(' | '[' | '{' | '$' | '#'
            | '（' | '「' | '『' | '【' | '《' | '〈' | '“' | '‘'
    )
}

fn cjk_break(prev: char, next: char) -> bool {
    if no_break_before(next) || no_break_after(prev) {
        return false;
    }
    is_cjk(prev) || is_cjk(next)
}

pub(crate) fn finite_font(style: &ComputedStyle) -> f32 {
    if style.font_size.is_finite() && style.font_size > 0.0 {
        style.font_size
    } else {
        16.0
    }
}

pub(crate) struct FlattenCtx {
    pub(crate) basis: Option<f32>,
    pub(crate) root_font: f32,
    pub(crate) viewport_width: f32,
    pub(crate) viewport_height: f32,
    pub(crate) device_scale: f32,
}

fn resolve_side(length: &Length, style: &ComputedStyle, ctx: &FlattenCtx) -> f32 {
    let resolved = LengthCtx::new(
        ctx.basis,
        finite_font(style),
        ctx.root_font,
        ctx.viewport_width,
        ctx.viewport_height,
    );
    length
        .resolve(&resolved)
        .filter(|value| value.is_finite())
        .unwrap_or(0.0)
}

fn resolve_border(width: f32, kind: BorderStyle, scale: f32) -> f32 {
    crate::style_map::used_border_width(width, kind, scale)
}

/// 盒子的 `[上, 右, 下, 左]` 外边距 / 边框 / 内边距。
pub(crate) fn box_edges(style: &ComputedStyle, ctx: &FlattenCtx) -> ([f32; 4], [f32; 4], [f32; 4]) {
    let margin = [
        resolve_side(&style.margin.top, style, ctx),
        resolve_side(&style.margin.right, style, ctx),
        resolve_side(&style.margin.bottom, style, ctx),
        resolve_side(&style.margin.left, style, ctx),
    ];
    let border = [
        resolve_border(style.border_width.top, style.border_style.top, ctx.device_scale),
        resolve_border(
            style.border_width.right,
            style.border_style.right,
            ctx.device_scale,
        ),
        resolve_border(
            style.border_width.bottom,
            style.border_style.bottom,
            ctx.device_scale,
        ),
        resolve_border(
            style.border_width.left,
            style.border_style.left,
            ctx.device_scale,
        ),
    ];
    let padding = [
        resolve_side(&style.padding.top, style, ctx).max(0.0),
        resolve_side(&style.padding.right, style, ctx).max(0.0),
        resolve_side(&style.padding.bottom, style, ctx).max(0.0),
        resolve_side(&style.padding.left, style, ctx).max(0.0),
    ];
    (margin, border, padding)
}

fn flatten<'a>(
    tree: &'a Tree,
    styled: &'a [StyledNode],
    items: &[InlineItem],
    ctx: &FlattenCtx,
    stream: &mut Stream<'a>,
    last_space: &mut bool,
) {
    for item in items {
        match item {
            InlineItem::Text { src, kind } => {
                let (raw, style) = text_of(tree, styled, *src, *kind);
                let text = transform_text(raw, style.text_transform);
                let flat = stream.flats.len() as u32;
                stream.flats.push(Flat::Text { src: *src, kind: *kind, style });
                push_chars(&mut stream.toks, &text, style.white_space, flat, last_space);
            }
            InlineItem::Atomic { src, kind, layout } => {
                let style = box_style(styled, *src, *kind);
                let flat = stream.flats.len() as u32;
                stream.flats.push(Flat::Atomic { src: *src, kind: *kind, style, layout: *layout });
                stream.toks.push(Tok::Atomic { flat });
                *last_space = false;
            }
            InlineItem::Inline { src, kind, children } => {
                let style = box_style(styled, *src, *kind);
                let (margin, border, padding) = box_edges(style, ctx);
                let b = stream.boxes.len() as u32;
                stream.boxes.push(BoxInfo { src: *src, kind: *kind, style, margin, border, padding });
                if children.is_empty() {
                    stream.toks.push(Tok::EmptyBox { b });
                    *last_space = false;
                } else {
                    stream.toks.push(Tok::BoxOpen { b });
                    flatten(tree, styled, children, ctx, stream, last_space);
                    stream.toks.push(Tok::BoxClose { b });
                }
            }
        }
    }
}

fn push_chars(
    toks: &mut Vec<Tok>,
    text: &str,
    white_space: WhiteSpace,
    flat: u32,
    last_space: &mut bool,
) {
    let preserve = matches!(
        white_space,
        WhiteSpace::Pre | WhiteSpace::PreWrap | WhiteSpace::BreakSpaces
    );
    for c in text.chars() {
        if c == '\r' {
            continue;
        }
        if c == '\n' && (preserve || white_space == WhiteSpace::PreLine) {
            toks.push(Tok::HardBreak);
            *last_space = false;
            continue;
        }
        if preserve {
            toks.push(Tok::Char { c, flat, collapsible: false });
            *last_space = false;
        } else if is_ascii_ws(c) {
            if !*last_space {
                toks.push(Tok::Char { c: ' ', flat, collapsible: true });
                *last_space = true;
            }
        } else {
            toks.push(Tok::Char { c, flat, collapsible: false });
            *last_space = false;
        }
    }
}

// —— 垂直对齐 ——

#[derive(Debug, Clone, Copy, PartialEq)]
enum VAlign {
    Baseline,
    Middle,
    Top,
    Bottom,
    Sub,
    Super,
    Length(f32),
}

fn vertical_align(style: &ComputedStyle, root_font: f32, vw: f32, vh: f32) -> VAlign {
    let Some((_, tokens)) = style.extra.iter().find(|(name, _)| name == "vertical-align") else {
        return VAlign::Baseline;
    };
    let text = to_text(tokens);
    let text = text.trim();
    match text.to_ascii_lowercase().as_str() {
        "baseline" => VAlign::Baseline,
        "middle" => VAlign::Middle,
        // `text-top` / `text-bottom` 退化为 `top` / `bottom`（缺字体内容区度量）。
        "top" | "text-top" => VAlign::Top,
        "bottom" | "text-bottom" => VAlign::Bottom,
        "sub" => VAlign::Sub,
        "super" => VAlign::Super,
        _ => {
            let ctx = LengthCtx::new(None, finite_font(style), root_font, vw, vh);
            parse_length(text)
                .and_then(|length| length.resolve(&ctx))
                .filter(|value| value.is_finite())
                .map(VAlign::Length)
                .unwrap_or(VAlign::Baseline)
        }
    }
}

fn overflow_wrap(style: &ComputedStyle) -> bool {
    style
        .extra
        .iter()
        .find(|(name, _)| name == "overflow-wrap" || name == "word-wrap")
        .is_some_and(|(_, tokens)| {
            matches!(
                to_text(tokens).trim().to_ascii_lowercase().as_str(),
                "break-word" | "anywhere"
            )
        })
}

// —— 排版 ——

/// 一次 IFC 排版的结果。
pub(crate) struct IfcResult {
    /// 最宽行的内容宽度。
    pub width: f32,
    /// 行盒总高。
    pub height: f32,
    pub first_baseline: Option<f32>,
    pub last_baseline: Option<f32>,
}

/// 一次 IFC 排版需要的只读上下文。
pub(crate) struct IfcInput<'a> {
    pub tree: &'a Tree,
    pub styled: &'a [StyledNode],
    pub root_font: f32,
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub device_scale: f32,
}

/// 落位器：把片段追加到 `nodes`。
pub(crate) struct Emitter<'a> {
    pub nodes: &'a mut Vec<LayoutNode>,
    pub index: &'a mut [Option<LayoutId>],
    pub flags: &'a mut Vec<u16>,
    pub inline_pos: &'a mut Vec<Option<InlinePos>>,
}

impl Emitter<'_> {
    fn push(&mut self, node: LayoutNode, root: LayoutId, flag: u16) -> LayoutId {
        let id = self.nodes.len();
        let pos = InlinePos { root, x: node.x, y: node.y };
        self.nodes.push(node);
        self.flags.push(flag);
        self.inline_pos.push(Some(pos));
        id
    }

    fn remember(&mut self, src: NodeId, kind: LayoutKind, id: LayoutId) {
        if kind != LayoutKind::Element {
            return;
        }
        if let Some(slot) = self.index.get_mut(src) {
            if slot.is_none() {
                *slot = Some(id);
            }
        }
    }
}

/// 行盒的 strut 与文本度量：`(ascent, descent)`。
fn probe(engine: &mut TextEngine, style: &ComputedStyle) -> (f32, f32) {
    let spec = text_spec(style);
    let layout = engine.layout_nowrap(" ", &spec, None, LineAlign::Left, None);
    let height = layout.height();
    let baseline = layout.baseline();
    (baseline.max(0.0), (height - baseline).max(0.0))
}

/// 行内盒的绘制矩形：自身字体的 `(ascent, descent)`，**不含**半行距。
///
/// CSS 2.1 §11.1：行内盒的背景画在 content area 上，而 content area 由字体度量决定，
/// 与 `line-height` 无关；Blink 的 `getBoundingClientRect()` 也是这个矩形。
fn font_box(engine: &mut TextEngine, style: &ComputedStyle) -> (f32, f32) {
    let spec = text_spec(style);
    engine.font_box(&spec).unwrap_or_else(|| probe(engine, style))
}

fn measure_text(engine: &mut TextEngine, style: &ComputedStyle, text: &str) -> TextLayout {
    let spec = text_spec(style);
    engine.layout_nowrap(text, &spec, None, LineAlign::Left, None)
}

/// 一个单元（断行机会之间的一段）。
struct Unit {
    sig_from: usize,
    sig_to: usize,
    start: usize,
    end: usize,
    trimmed_width: f32,
    /// 含行尾可折叠空白的完整宽度（max-content 口径：单元之间的空白要计入）。
    full_width: f32,
    /// 已经按 `overflow-wrap` 拆到单个有效 token，不能再拆。
    split: bool,
}

fn unit_range(toks: &[Tok], sig: &[usize], from: usize, to: usize) -> (usize, usize) {
    let mut start = sig[from];
    while start > 0 && matches!(toks[start - 1], Tok::BoxOpen { .. }) {
        start -= 1;
    }
    let mut end = sig[to] + 1;
    while end < toks.len() && matches!(toks[end], Tok::BoxClose { .. }) {
        end += 1;
    }
    (start, end)
}

fn trim_end(toks: &[Tok], start: usize, end: usize) -> usize {
    let mut trim = end;
    while trim > start {
        match &toks[trim - 1] {
            Tok::BoxClose { .. } | Tok::BoxOpen { .. } => trim -= 1,
            Tok::Char { collapsible: true, .. } => trim -= 1,
            _ => break,
        }
    }
    trim
}

fn marker_width(stream: &Stream<'_>, start: usize, end: usize) -> f32 {
    let mut total = 0.0f32;
    for tok in &stream.toks[start..end] {
        match tok {
            Tok::BoxOpen { b } => total += stream.boxes[*b as usize].lead(),
            Tok::BoxClose { b } => total += stream.boxes[*b as usize].trail(),
            Tok::EmptyBox { b } => {
                let info = &stream.boxes[*b as usize];
                total += info.lead() + info.trail();
            }
            _ => {}
        }
    }
    total
}

/// 单个可折叠空白的宽度。
///
/// SkParagraph 的行度量会丢掉行尾空白，单元宽度里因此不含单元之间的空格；断行判定与
/// max-content 要把它补回来。量法用「夹在两个字符中间」的差值减去单个字符的宽度，
/// 避开 `xx` 这类字符对自身的字距（kerning）。
fn space_width(engine: &mut TextEngine, style: &ComputedStyle) -> f32 {
    let spaced = measure_text(engine, style, "x x").width();
    let single = measure_text(engine, style, "x").width();
    (spaced - 2.0 * single).max(0.0)
}

/// 区间 `[start, end)` 里被 `trim_end` 摘掉的可折叠空白宽度。
fn trailing_space_width(
    engine: &mut TextEngine,
    stream: &Stream<'_>,
    start: usize,
    end: usize,
) -> f32 {
    let mut total = 0.0f32;
    for tok in &stream.toks[start..end] {
        if let Tok::Char { flat, .. } = tok {
            if let Flat::Text { style, .. } = &stream.flats[*flat as usize] {
                total += space_width(engine, style);
            }
        }
    }
    total
}

/// 计算 token 区间 `[start, end)` 的宽度。
fn range_width(
    engine: &mut TextEngine,
    stream: &Stream<'_>,
    atomics: &[Option<AtomicInfo>],
    start: usize,
    end: usize,
) -> f32 {
    let mut total = 0.0f32;
    let mut index = start;
    while index < end {
        match &stream.toks[index] {
            Tok::Char { flat, .. } => {
                let flat = *flat as usize;
                let mut text = String::new();
                let mut cursor = index;
                // 片段末尾的可折叠空白：SkParagraph 的行度量会丢掉它，片段不在区间末尾时要补回。
                let mut trailing_space = false;
                while cursor < end {
                    match &stream.toks[cursor] {
                        Tok::Char {
                            flat: other,
                            c,
                            collapsible,
                        } if *other as usize == flat => {
                            text.push(*c);
                            trailing_space = *collapsible;
                            cursor += 1;
                        }
                        _ => break,
                    }
                }
                if let Flat::Text { style, .. } = &stream.flats[flat] {
                    let mut width = measure_text(engine, style, &text).width();
                    if trailing_space && cursor < end {
                        width += space_width(engine, style);
                    }
                    total += width;
                }
                index = cursor.max(index + 1);
            }
            Tok::Atomic { flat } => {
                if let Flat::Atomic { layout, .. } = &stream.flats[*flat as usize] {
                    total += atomics
                        .get(*layout)
                        .and_then(|info| info.as_ref())
                        .map_or(0.0, AtomicInfo::margin_width);
                }
                index += 1;
            }
            Tok::BoxOpen { b } => {
                total += stream.boxes[*b as usize].lead();
                index += 1;
            }
            Tok::BoxClose { b } => {
                total += stream.boxes[*b as usize].trail();
                index += 1;
            }
            Tok::EmptyBox { b } => {
                let info = &stream.boxes[*b as usize];
                total += info.lead() + info.trail();
                index += 1;
            }
            Tok::HardBreak => index += 1,
        }
    }
    total
}

fn can_break(prev: &Tok, next: &Tok, word_break: WordBreak) -> bool {
    // 硬换行属于上一行，单元在它之后结束。
    if matches!(prev, Tok::HardBreak) {
        return true;
    }
    if matches!(next, Tok::HardBreak) {
        return false;
    }
    let break_all = word_break == WordBreak::BreakAll;
    match (prev, next) {
        (Tok::Char { c: p, collapsible, .. }, Tok::Char { c: n, .. }) => {
            if *collapsible || *p == ' ' {
                return true;
            }
            if break_all {
                return true;
            }
            if word_break == WordBreak::KeepAll {
                return false;
            }
            cjk_break(*p, *n)
        }
        (Tok::Char { c: p, collapsible, .. }, Tok::Atomic { .. }) => {
            *collapsible || *p == ' ' || break_all || (is_cjk(*p) && word_break != WordBreak::KeepAll)
        }
        (Tok::Atomic { .. }, Tok::Char { c: n, collapsible, .. }) => {
            *collapsible || *n == ' ' || break_all || (is_cjk(*n) && word_break != WordBreak::KeepAll)
        }
        (Tok::EmptyBox { .. }, _) | (_, Tok::EmptyBox { .. }) => break_all,
        _ => false,
    }
}

fn build_unit(
    engine: &mut TextEngine,
    stream: &Stream<'_>,
    atomics: &[Option<AtomicInfo>],
    sig_from: usize,
    sig_to: usize,
    split: bool,
) -> Unit {
    let (start, end) = unit_range(&stream.toks, &stream.sig, sig_from, sig_to);
    let trim = trim_end(&stream.toks, start, end);
    // 流首的行首可折叠空白必然落在行首，宽度不计入。
    let start = if sig_from == 0 {
        trim_leading(&stream.toks, start, trim)
    } else {
        start
    };
    let base = range_width(engine, stream, atomics, start, end);
    let (trimmed_width, space) = if trim == end {
        (base, 0.0)
    } else {
        (
            range_width(engine, stream, atomics, start, trim) + marker_width(stream, trim, end),
            trailing_space_width(engine, stream, trim, end),
        )
    };
    Unit {
        sig_from,
        sig_to,
        start,
        end,
        trimmed_width,
        // 单元之间的空白要计入（行尾空白才悬挂），SkParagraph 丢掉行尾空白，这里补回。
        full_width: trimmed_width + space,
        split,
    }
}

/// 丢掉行首的可折叠空白。
fn trim_leading(toks: &[Tok], start: usize, end: usize) -> usize {
    let mut cursor = start;
    while cursor < end && matches!(toks[cursor], Tok::Char { collapsible: true, .. }) {
        cursor += 1;
    }
    cursor
}

/// 排一个 IFC。`avail = None` 表示不换行（max-content 度量）。
///
/// `emit = Some((emitter, root))` 时把片段落位到 `nodes`。
pub(crate) fn layout_ifc(
    input: &IfcInput<'_>,
    spec: &Ifc,
    avail: Option<f32>,
    atomics: &[Option<AtomicInfo>],
    engine: &mut TextEngine,
    mut emit: Option<(&mut Emitter<'_>, LayoutId)>,
) -> IfcResult {
    let root_style = box_style(input.styled, spec.root_src, spec.root_kind);
    let mut stream = Stream {
        boxes: Vec::new(),
        flats: Vec::new(),
        toks: Vec::new(),
        sig: Vec::new(),
    };
    let flatten_ctx = FlattenCtx {
        basis: avail,
        root_font: input.root_font,
        viewport_width: input.viewport_width,
        viewport_height: input.viewport_height,
        device_scale: input.device_scale,
    };
    let mut last_space = false;
    flatten(
        input.tree,
        input.styled,
        &spec.items,
        &flatten_ctx,
        &mut stream,
        &mut last_space,
    );
    stream.sig = stream
        .toks
        .iter()
        .enumerate()
        .filter(|(_, tok)| tok.significant())
        .map(|(index, _)| index)
        .collect();

    let sig_len = stream.sig.len();
    // 流首的可折叠空白永远丢弃，不参与断行（CSS 2.1 §16.6）：否则它会自成一个单元，
    // 把后面的内容挤到下一行。
    let first_sig = stream
        .sig
        .iter()
        .position(|&index| !matches!(stream.toks[index], Tok::Char { collapsible: true, .. }))
        .unwrap_or(sig_len);
    if first_sig >= sig_len {
        return IfcResult {
            width: 0.0,
            height: 0.0,
            first_baseline: None,
            last_baseline: None,
        };
    }

    let wrap = avail.is_some()
        && !matches!(
            root_style.white_space,
            WhiteSpace::NoWrap | WhiteSpace::Pre
        );
    let word_break = root_style.word_break;
    let allow_overflow_break = overflow_wrap(root_style);
    let avail_width = avail.unwrap_or(f32::MAX).max(0.0);

    let mut breaks = vec![false; sig_len];
    for k in (first_sig + 1)..sig_len {
        breaks[k] = can_break(
            &stream.toks[stream.sig[k - 1]],
            &stream.toks[stream.sig[k]],
            word_break,
        );
    }

    let mut units: Vec<Unit> = Vec::new();
    let mut k = first_sig;
    while k < sig_len {
        let mut to = k;
        while to + 1 < sig_len && !breaks[to + 1] {
            to += 1;
        }
        units.push(build_unit(engine, &stream, atomics, k, to, false));
        k = to + 1;
    }

    // 断行判定按逐单元累加，SkParagraph 的整行度量可能更小（丢行尾空白、字距、逐字
    // 累加的舍入）：把这个差值作为放行余量，否则「整行刚好放得下」的文本会被多拆一行。
    let slack = if wrap && units.len() > 1 {
        let mut sum = 0.0f32;
        for (index, unit) in units.iter().enumerate() {
            sum += if index + 1 == units.len() {
                unit.trimmed_width
            } else {
                unit.full_width
            };
        }
        let start = units[0].start;
        let end = units[units.len() - 1].end;
        let trim = trim_end(&stream.toks, start, end);
        let whole = range_width(engine, &stream, atomics, start, trim);
        (sum - whole).max(0.0)
    } else {
        0.0
    };

    // 贪心断行（`overflow-wrap: break-word` 时先把放不下的单元按字符拆开）
    let mut lines_range: Vec<(usize, usize)> = Vec::new();
    let mut unit_index = 0usize;
    while unit_index < units.len() {
        let first = unit_index;
        let mut last = unit_index;
        // 行内已收单元的完整宽度（含单元之间的空白）；候选行尾单元只算去掉尾随空白的
        // `trimmed_width`——行尾空白悬挂，不参与是否放得下的判断。
        let mut width = units[first].full_width;
        loop {
            if matches!(stream.toks[stream.sig[units[last].sig_to]], Tok::HardBreak) {
                break;
            }
            if last + 1 >= units.len() {
                break;
            }
            let candidate = width + units[last + 1].trimmed_width;
            if !wrap || candidate <= avail_width + slack {
                last += 1;
                width += units[last].full_width;
            } else {
                break;
            }
        }
        if wrap
            && last == first
            && units[first].trimmed_width > avail_width
            && allow_overflow_break
            && !units[first].split
            && units[first].sig_from < units[first].sig_to
        {
            let from = units[first].sig_from;
            let to = units[first].sig_to;
            for flag in breaks.iter_mut().take(to + 1).skip(from + 1) {
                *flag = true;
            }
            let mut replacement = Vec::new();
            let mut cursor = from;
            while cursor <= to {
                let mut end = cursor;
                while end < to && !breaks[end + 1] {
                    end += 1;
                }
                replacement.push(build_unit(engine, &stream, atomics, cursor, end, true));
                cursor = end + 1;
            }
            units.splice(first..=first, replacement);
            continue;
        }
        lines_range.push((first, last));
        unit_index = last + 1;
    }

    // 行盒
    let (strut_ascent, strut_descent) = probe(engine, root_style);
    let mut top = 0.0f32;
    let mut max_width = 0.0f32;
    let mut first_baseline = None;
    let mut last_baseline = None;
    for (first, last) in &lines_range {
        let start = units[*first].start;
        let end = units[*last].end;
        let trim = trim_end(&stream.toks, start, end);
        let line = build_line(
            input,
            &stream,
            atomics,
            engine,
            start,
            trim,
            end,
            root_style,
            strut_ascent,
            strut_descent,
            if avail.is_some() { Some(avail_width) } else { None },
        );
        // max-content 口径用整行度量（含单元之间的空白、行尾空白悬挂）：逐单元累加在
        // SkParagraph 下会略大（丢行尾空白、字距、舍入），拿它当固有宽度会偏宽。
        let width = line.width;
        max_width = max_width.max(width);
        let line_top = top;
        top += line.height;
        if first_baseline.is_none() {
            first_baseline = Some(line_top + line.baseline);
        }
        last_baseline = Some(line_top + line.baseline);
        if let Some((emitter, root)) = emit.as_mut() {
            emit_line(emitter, *root, &stream, atomics, engine, &line, line_top, root_style);
        }
    }

    IfcResult {
        width: max_width,
        height: top,
        first_baseline,
        last_baseline,
    }
}

/// 一行上的一个片段（文本或原子行内盒）。
struct Placed {
    flat: usize,
    parent: Option<usize>,
    x: f32,
    width: f32,
    text: String,
    layout: Option<TextLayout>,
}

/// 一行上的一个行内盒片段：`(盒下标, 外层盒, x0, x1, 是否开启, 是否闭合)`。
type BoxSpan = (usize, Option<usize>, f32, f32, bool, bool);

struct LineOut {
    width: f32,
    height: f32,
    baseline: f32,
    boxes: Vec<BoxSpan>,
    placed: Vec<Placed>,
    metrics: Vec<(f32, f32, VAlign)>,
}

/// 排一行：定位各片段并求行盒高度。
#[allow(clippy::too_many_arguments)]
fn build_line(
    input: &IfcInput<'_>,
    stream: &Stream<'_>,
    atomics: &[Option<AtomicInfo>],
    engine: &mut TextEngine,
    start: usize,
    trim: usize,
    end: usize,
    root_style: &ComputedStyle,
    strut_ascent: f32,
    strut_descent: f32,
    avail: Option<f32>,
) -> LineOut {
    let mut placed: Vec<Placed> = Vec::new();
    let mut spans: Vec<BoxSpan> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut x = 0.0f32;
    // 行首可折叠空白丢弃（CSS 2.1 §16.6）。
    let start = trim_leading(&stream.toks, start, trim);
    let mut index = start;
    while index < end {
        match &stream.toks[index] {
            Tok::Char { flat, .. } => {
                if index >= trim {
                    index += 1;
                    continue;
                }
                let flat = *flat as usize;
                let mut text = String::new();
                let mut cursor = index;
                // 片段末尾的可折叠空白：SkParagraph 的行度量会丢掉它，片段不在行尾时要补回。
                let mut trailing_space = false;
                while cursor < trim {
                    match &stream.toks[cursor] {
                        Tok::Char {
                            flat: other,
                            c,
                            collapsible,
                        } if *other as usize == flat => {
                            text.push(*c);
                            trailing_space = *collapsible;
                            cursor += 1;
                        }
                        _ => break,
                    }
                }
                let layout = match &stream.flats[flat] {
                    Flat::Text { style, .. } => Some(measure_text(engine, style, &text)),
                    Flat::Atomic { .. } => None,
                };
                let mut width = layout.as_ref().map_or(0.0, TextLayout::width);
                if trailing_space && cursor < trim {
                    if let Flat::Text { style, .. } = &stream.flats[flat] {
                        width += space_width(engine, style);
                    }
                }
                placed.push(Placed {
                    flat,
                    parent: stack.last().copied(),
                    x,
                    width,
                    text,
                    layout,
                });
                x += width;
                index = cursor.max(index + 1);
            }
            Tok::Atomic { flat } => {
                let flat = *flat as usize;
                let width = match &stream.flats[flat] {
                    Flat::Atomic { layout, .. } => atomics
                        .get(*layout)
                        .and_then(|info| info.as_ref())
                        .map_or(0.0, AtomicInfo::margin_width),
                    Flat::Text { .. } => 0.0,
                };
                placed.push(Placed {
                    flat,
                    parent: stack.last().copied(),
                    x,
                    width,
                    text: String::new(),
                    layout: None,
                });
                x += width;
                index += 1;
            }
            Tok::BoxOpen { b } => {
                let b = *b as usize;
                let parent = stack.last().copied();
                stack.push(b);
                let lead = stream.boxes[b].lead();
                spans.push((b, parent, x, x + lead, true, false));
                x += lead;
                index += 1;
            }
            Tok::BoxClose { b } => {
                let b = *b as usize;
                if stack.last() == Some(&b) {
                    stack.pop();
                }
                let trail = stream.boxes[b].trail();
                spans.push((b, stack.last().copied(), x, x + trail, false, true));
                x += trail;
                index += 1;
            }
            Tok::EmptyBox { b } => {
                let b = *b as usize;
                let lead = stream.boxes[b].lead();
                let trail = stream.boxes[b].trail();
                spans.push((b, stack.last().copied(), x, x + lead + trail, true, true));
                x += lead + trail;
                index += 1;
            }
            Tok::HardBreak => index += 1,
        }
    }
    let content_width = x;

    // 垂直对齐度量
    let mut metrics: Vec<(f32, f32, VAlign)> = Vec::with_capacity(placed.len());
    for item in &placed {
        let (above, below, align) = match &stream.flats[item.flat] {
            Flat::Text { .. } => {
                let layout = item.layout.as_ref().expect("文本片段应有排版结果");
                let ascent = layout.baseline().max(0.0);
                let descent = (layout.height() - layout.baseline()).max(0.0);
                let align = item.parent.map_or(VAlign::Baseline, |b| {
                    vertical_align(
                        stream.boxes[b].style,
                        input.root_font,
                        input.viewport_width,
                        input.viewport_height,
                    )
                });
                (ascent, descent, align)
            }
            Flat::Atomic { layout, style, .. } => {
                let info = atomics.get(*layout).and_then(|info| info.as_ref());
                let height = info.map_or(0.0, AtomicInfo::margin_height);
                let baseline = info.map_or(height, |info| info.baseline);
                let align = vertical_align(
                    style,
                    input.root_font,
                    input.viewport_width,
                    input.viewport_height,
                );
                (baseline.clamp(0.0, height), (height - baseline).max(0.0), align)
            }
        };
        metrics.push((above, below, align));
    }

    let mut above = strut_ascent;
    let mut below = strut_descent;
    let mut top_extent = 0.0f32;
    let mut bottom_extent = 0.0f32;
    let root_font = finite_font(root_style);
    for (item_above, item_below, align) in &metrics {
        match align {
            VAlign::Baseline => {
                above = above.max(*item_above);
                below = below.max(*item_below);
            }
            // `middle`：盒中点落在「基线 − x-height / 2」，按这个落点推它伸出行盒的量。
            VAlign::Middle => {
                let half_x = 0.25 * root_font;
                let height = item_above + item_below;
                above = above.max(half_x + height / 2.0);
                below = below.max(height / 2.0 - half_x);
            }
            VAlign::Sub => {
                above = above.max(*item_above - 0.2 * root_font);
                below = below.max(*item_below + 0.2 * root_font);
            }
            VAlign::Super => {
                above = above.max(*item_above + 0.3 * root_font);
                below = below.max(*item_below - 0.3 * root_font);
            }
            VAlign::Length(value) => {
                above = above.max(*item_above + *value);
                below = below.max(*item_below - *value);
            }
            VAlign::Top => top_extent = top_extent.max(item_above + item_below),
            VAlign::Bottom => bottom_extent = bottom_extent.max(item_above + item_below),
        }
    }
    for tok in &stream.toks[start..end] {
        if let Tok::EmptyBox { b } = tok {
            let (ascent, descent) = probe(engine, stream.boxes[*b as usize].style);
            above = above.max(ascent);
            below = below.max(descent);
        }
    }

    let mut height = above + below;
    if top_extent > height {
        height = top_extent;
    }
    if bottom_extent > height {
        above += bottom_extent - height;
        height = bottom_extent;
    }
    let baseline = above;

    // 行内盒片段：合并同一行的多个标记区间
    let mut boxes: Vec<BoxSpan> = Vec::new();
    for (b, parent, x0, x1, open, close) in &spans {
        match boxes.iter_mut().find(|entry| entry.0 == *b) {
            Some(entry) => {
                entry.2 = entry.2.min(*x0);
                entry.3 = entry.3.max(*x1);
                entry.4 |= *open;
                entry.5 |= *close;
            }
            None => boxes.push((*b, *parent, *x0, *x1, *open, *close)),
        }
    }
    for item in &placed {
        let Some(parent) = item.parent else { continue };
        let x0 = item.x;
        let x1 = item.x + item.width;
        match boxes.iter_mut().find(|entry| entry.0 == parent) {
            Some(entry) => {
                entry.2 = entry.2.min(x0);
                entry.3 = entry.3.max(x1);
            }
            None => boxes.push((parent, None, x0, x1, false, false)),
        }
    }
    boxes.sort_by_key(|entry| entry.0);

    // `text-align`
    let sole_text = placed.len() == 1
        && spans.is_empty()
        && matches!(stream.flats[placed[0].flat], Flat::Text { .. });
    let offset = match (avail, sole_text) {
        (Some(avail), true) => {
            let _ = avail;
            0.0
        }
        (Some(avail), false) => match root_style.text_align {
            TextAlign::Left | TextAlign::Start | TextAlign::Justify => 0.0,
            TextAlign::Right | TextAlign::End => (avail - content_width).max(0.0),
            TextAlign::Center => ((avail - content_width) / 2.0).max(0.0),
        },
        (None, _) => 0.0,
    };
    for item in &mut placed {
        item.x += offset;
    }
    for entry in &mut boxes {
        entry.2 += offset;
        entry.3 += offset;
    }

    // 独占一行的文本片段沿用 P2 的表示：片段盒占满行宽，对齐在 TextLayout 内部解析。
    if sole_text {
        if let (Some(avail), Some(item)) = (avail, placed.first_mut()) {
            if let Flat::Text { style, .. } = &stream.flats[item.flat] {
                let spec = text_spec(style);
                let align = match root_style.text_align {
                    TextAlign::Left | TextAlign::Start | TextAlign::Justify => LineAlign::Left,
                    TextAlign::Right | TextAlign::End => LineAlign::Right,
                    TextAlign::Center => LineAlign::Center,
                };
                let max_lines = if root_style.text_overflow == TextOverflow::Ellipsis {
                    Some(1)
                } else {
                    None
                };
                item.layout = Some(engine.layout_nowrap(&item.text, &spec, Some(avail), align, max_lines));
                item.width = avail;
                item.x = 0.0;
            }
        }
    }

    LineOut {
        width: content_width,
        height,
        baseline,
        boxes,
        placed,
        metrics,
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_line(
    emitter: &mut Emitter<'_>,
    root: LayoutId,
    stream: &Stream<'_>,
    atomics: &[Option<AtomicInfo>],
    engine: &mut TextEngine,
    line: &LineOut,
    line_top: f32,
    root_style: &ComputedStyle,
) {
    // 行内盒片段先建（父 id 必须小于子 id）
    let mut frag_ids: Vec<(usize, LayoutId)> = Vec::with_capacity(line.boxes.len());
    for (b, parent, x0, x1, _, _) in &line.boxes {
        let info = &stream.boxes[*b];
        let parent_id = parent
            .and_then(|p| frag_ids.iter().find(|(index, _)| *index == p).map(|(_, id)| *id))
            .unwrap_or(root);
        // 行内盒的绘制矩形 = 自身字体盒（ascent + descent，不含半行距）+ 垂直 border / padding。
        let (ascent, descent) = font_box(engine, info.style);
        let top = line_top + line.baseline - ascent - info.vtop();
        let height = (ascent + descent + info.vtop() + info.vbottom()).max(0.0);
        let x = *x0 + info.margin[3];
        let width = (*x1 - *x0 - info.margin[3] - info.margin[1]).max(0.0);
        let id = emitter.push(
            fragment_node(info.kind, info.src, parent_id, x, top, width, height),
            root,
            FLAG_MANUAL,
        );
        emitter.nodes[parent_id].children.push(id);
        emitter.remember(info.src, info.kind, id);
        frag_ids.push((*b, id));
    }

    let root_font = finite_font(root_style);
    for (item, (above, below, align)) in line.placed.iter().zip(line.metrics.iter()) {
        let parent_id = item
            .parent
            .and_then(|p| frag_ids.iter().find(|(index, _)| *index == p).map(|(_, id)| *id))
            .unwrap_or(root);
        let offset = match align {
            VAlign::Baseline => 0.0,
            // CSS 2.1 §10.8.1：外边距盒的垂直中点对齐到「行基线 − x-height / 2」。
            // x-height 用 0.5 × 根字号近似。
            VAlign::Middle => above - 0.25 * root_font - (above + below) / 2.0,
            VAlign::Sub => 0.2 * root_font,
            VAlign::Super => -0.3 * root_font,
            VAlign::Length(value) => -*value,
            // `top` / `bottom` 对齐到行盒的上 / 下沿。
            VAlign::Top => above - line.baseline,
            VAlign::Bottom => line.height - (above + below) - line.baseline + above,
        };
        let item_top = line.baseline - above + offset;
        match &stream.flats[item.flat] {
            Flat::Text { src, kind, .. } => {
                let Some(layout) = item.layout.clone() else { continue };
                let id = emitter.push(
                    LayoutNode {
                        kind: *kind,
                        source: *src,
                        parent: Some(parent_id),
                        children: Vec::new(),
                        x: item.x,
                        y: line_top + item_top,
                        width: item.width,
                        height: above + below,
                        content_x: item.x,
                        content_y: line_top + item_top,
                        content_width: item.width,
                        content_height: above + below,
                        padding: [0.0; 4],
                        border: [0.0; 4],
                        scroll_width: 0.0,
                        scroll_height: 0.0,
                        text: Some(layout.clone()),
                        text_x: item.x,
                        text_y: line_top + item_top,
                        baseline: Some(layout.baseline()),
                    },
                    root,
                    FLAG_MANUAL,
                );
                emitter.nodes[parent_id].children.push(id);
                emitter.remember(*src, *kind, id);
            }
            Flat::Atomic { layout, .. } => {
                let Some(info) = atomics.get(*layout).and_then(|info| *info) else {
                    continue;
                };
                let node = &mut emitter.nodes[*layout];
                node.x = item.x + info.margin[3];
                node.y = line_top + item_top + info.margin[0];
                emitter.inline_pos[*layout] = Some(InlinePos { root, x: node.x, y: node.y });
                if parent_id != root {
                    // 构建期已挂到 IFC 根上；改挂到行内片段，保持行内绘制顺序。
                    emitter.nodes[root].children.retain(|&child| child != *layout);
                    emitter.nodes[parent_id].children.push(*layout);
                }
            }
        }
    }
}

fn fragment_node(
    kind: LayoutKind,
    src: NodeId,
    parent: LayoutId,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
) -> LayoutNode {
    LayoutNode {
        kind,
        source: src,
        parent: Some(parent),
        children: Vec::new(),
        x,
        y,
        width,
        height,
        content_x: x,
        content_y: y,
        content_width: width,
        content_height: height,
        padding: [0.0; 4],
        border: [0.0; 4],
        scroll_width: 0.0,
        scroll_height: 0.0,
        text: None,
        text_x: x,
        text_y: y,
        baseline: None,
    }
}
