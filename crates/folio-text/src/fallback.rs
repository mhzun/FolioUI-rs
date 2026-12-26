//! Blink 的 Windows 系统回退链（`FontCache::PlatformFallbackFontForCharacter` 口径）。
//!
//! 不能直接用 Skia / DWrite 的 `matchFamilyStyleCharacter`：实测两者的选择并不一致。
//!
//! | 字符 | Blink | DWrite |
//! |---|---|---|
//! | `▾` U+25BE | Cambria Math | Segoe UI Symbol |
//! | `․` U+2024 | Lucida Sans Unicode | Microsoft YaHei UI |
//! | `≒` U+2252 | Cambria Math | Microsoft YaHei UI |
//! | `㇤` U+31E4 | SimSun | 无 |
//! | `ก` U+0E01 | Tahoma | Leelawadee UI |
//! | `✔` U+2714 | Segoe UI Symbol | Segoe UI Emoji |
//!
//! 口径来源（Chromium `third_party/blink/renderer/platform/fonts/win/`）：
//! `font_cache_skia_win.cc` 的 `PlatformFallbackFontForCharacter` /
//! `GetFallbackFamilyNameFromHardcodedChoices`，以及 `font_fallback_win.cc` 的
//! `GetFallbackFamily` + `ScriptToFontMap` + pan-unicode 探测表。
//!
//! 链的形状：
//!
//! 1. **标准样式回退**（`FallbackOnStandardFontStyle`）：请求样式是斜体或字重 ≥ 700 时，
//!    先用主字体（CSS 字体栈第一个族）的标准样式试一次；
//! 2. **硬编码候选**（`GetFallbackFamily`）：emoji 字体 → 块级开关（数学 / 符号 / 单色 emoji）
//!    → 脚本表 → plane 兜底 → `lucida sans unicode`；候选必须**存在且含该字形**；
//! 3. **pan-unicode 探测**：脚本是 Han 时走 CJK 表，否则走通用表，取第一个存在且含字形的族；
//! 4. **DWrite 兜底**（`GetDWriteFallbackFamily`）：`matchFamilyStyleCharacter`，
//!    基础族是 CSS 字体栈第一个族，locale 按 `FallbackLocaleForCharacter` 取。

use skia_safe::font_style::{Slant, Weight, Width as FontWidth};
use skia_safe::{FontMgr, FontStyle, Typeface};

use crate::fallback_data::{
    block_script_of, is_emoji, is_emoji_presentation, script_of, switch_block_of, Script,
    SwitchBlock,
};

/// `FontFallbackPriority` 里会影响字体选择的三个取值。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Priority {
    Text,
    EmojiText,
    EmojiEmoji,
}

/// 字素簇里的变体选择符：决定 emoji 用彩色还是单色字体。
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum VariationSelector {
    None,
    /// U+FE0E：强制文本呈现。
    Text,
    /// U+FE0F：强制 emoji 呈现。
    Emoji,
}

impl VariationSelector {
    /// 缓存键用的紧凑编码。
    pub(crate) fn key(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Text => 1,
            Self::Emoji => 2,
        }
    }

    /// 扫描一个字素簇，找出其中的变体选择符。
    pub(crate) fn of_cluster(cluster: &str) -> Self {
        let mut found = Self::None;
        for ch in cluster.chars() {
            match ch {
                '\u{FE0E}' => found = Self::Text,
                '\u{FE0F}' => found = Self::Emoji,
                _ => {}
            }
        }
        found
    }
}

/// `LayoutLocale::GetScriptForHan`：系统语言决定 Han 用哪一套字体。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HanScript {
    Simplified,
    Traditional,
    Japanese,
    Korean,
    /// 系统区域与 Han 无关：Blink 的 `LocaleScriptForHan` 退回 `USCRIPT_HAN`，
    /// 脚本表里 Han 这一格是空的，pan-unicode 探测也因此走 CJK 表。
    Unresolved,
}

impl HanScript {
    /// 按系统区域名推导（Chromium `LocaleScriptForHan` 的前缀规则）。
    pub(crate) fn from_locale(locale: &str) -> Self {
        let lower = locale.to_ascii_lowercase();
        if lower.starts_with("zh-hant")
            || lower.starts_with("zh-tw")
            || lower.starts_with("zh-hk")
            || lower.starts_with("zh-mo")
        {
            Self::Traditional
        } else if lower.starts_with("zh") {
            Self::Simplified
        } else if lower.starts_with("ja") {
            Self::Japanese
        } else if lower.starts_with("ko") {
            Self::Korean
        } else {
            Self::Unresolved
        }
    }
}

/// 回退解析结果。
#[derive(Clone)]
pub(crate) struct FallbackFont {
    /// 族名（交给 SkParagraph 的 `set_font_families`）。
    pub family: String,
    /// 实际字重 / 斜体：硬编码链用请求样式，标准样式回退与 DWrite 兜底用字体自带样式。
    pub style: FontStyle,
    pub typeface: Typeface,
}

/// 回退解析上下文。
pub(crate) struct FallbackContext<'a> {
    pub font_mgr: &'a FontMgr,
    /// CSS 字体栈第一个族（泛型名已映射）：标准样式回退与 DWrite 兜底的基础族。
    pub primary_family: &'a str,
    /// `font-family` 是否以 monospace 泛型开头（Blink 只对 Arabic / Hebrew 生效）。
    pub monospace: bool,
    /// 请求的字重 / 斜体。
    pub style: FontStyle,
    pub han_script: HanScript,
    /// 系统 locale（BCP47），给 DWrite 兜底用。
    pub locale: &'a str,
}

fn normal_style() -> FontStyle {
    FontStyle::new(Weight::from(400), FontWidth::NORMAL, Slant::Upright)
}

fn is_italic_or_bold(style: FontStyle) -> bool {
    style.slant() != Slant::Upright || *style.weight() >= 700
}

fn contains(mgr: &FontMgr, family: &str, style: FontStyle, code: u32) -> Option<Typeface> {
    mgr.match_family_style(family, style)
        .filter(|face| face.unichar_to_glyph(code as i32) != 0)
}

/// `FirstAvailableFont`：第一个**存在**的候选族（不看字形）。
fn first_available(mgr: &FontMgr, candidates: &[&'static str]) -> Option<&'static str> {
    candidates
        .iter()
        .copied()
        .find(|family| mgr.match_family_style(family, normal_style()).is_some())
}

const COLOR_EMOJI_FONTS: &[&str] = &["Segoe UI Emoji", "Segoe UI Symbol"];
const MONO_EMOJI_FONTS: &[&str] = &["Segoe UI Symbol", "Segoe UI Emoji"];
const MATH_FONTS: &[&str] = &["Cambria Math", "Segoe UI Symbol", "Code2000"];
const SYMBOL_FONTS: &[&str] = &["Segoe UI Symbol"];

const SIMPLIFIED_HAN_FONTS: &[&str] = &[
    "Noto Sans SC",
    "Noto Sans CJK SC",
    "Microsoft YaHei",
    "simsun",
];
const TRADITIONAL_HAN_FONTS: &[&str] = &[
    "Noto Sans TC",
    "Noto Sans CJK TC",
    "Microsoft JhengHei",
    "pmingli",
];
const KANA_FONTS: &[&str] = &[
    "Noto Sans JP",
    "Noto Sans CJK JP",
    "Meiryo",
    "Yu Gothic",
    "MS PGothic",
    "Microsoft YaHei",
];
const HANGUL_FONTS: &[&str] = &[
    "Noto Sans KR",
    "Noto Sans CJK KR",
    "Malgun Gothic",
    "Gulim",
];

/// `kCjkFonts`（pan-unicode，脚本是 Han 时用）。
const CJK_PAN_FONTS: &[&str] = &[
    "arial unicode ms",
    "ms pgothic",
    "simsun",
    "gulim",
    "pmingliu",
    "wenquanyi zen hei",
    "ar pl shanheisun uni",
    "ar pl zenkai uni",
    "han nom a",
    "code2000",
];

/// `kCommonFonts`（pan-unicode，其余情况用；`dejavu sasns` 是 Chromium 里的原样拼写）。
const COMMON_PAN_FONTS: &[&str] = &[
    "tahoma",
    "arial unicode ms",
    "lucida sans unicode",
    "microsoft sans serif",
    "palatino linotype",
    "dejavu serif",
    "dejavu sasns",
    "freeserif",
    "freesans",
    "gentium",
    "gentiumalt",
    "ms pgothic",
    "simsun",
    "gulim",
    "pmingliu",
    "code2000",
];

/// `kScriptToFontFamilies`。
fn script_candidates(script: Script) -> Option<&'static [&'static str]> {
    Some(match script {
        Script::Arabic => &["Tahoma", "Segoe UI"],
        Script::Armenian => &["Segoe UI", "Sylfaen"],
        Script::Bengali => &["Nirmala UI", "Vrinda"],
        Script::Bopomofo => TRADITIONAL_HAN_FONTS,
        Script::Brahmi => &["Segoe UI Historic"],
        Script::Braille => SYMBOL_FONTS,
        Script::Buginese => &["Leelawadee UI"],
        Script::CanadianAboriginal => &["Gadugi", "Euphemia"],
        Script::Carian => &["Segoe UI Historic"],
        Script::Cherokee => &["Gadugi", "Plantagenet"],
        Script::Coptic => SYMBOL_FONTS,
        Script::Cuneiform => &["Segoe UI Historic"],
        Script::Cypriot => &["Segoe UI Historic"],
        Script::Cyrillic => &["Times New Roman"],
        Script::Deseret => SYMBOL_FONTS,
        Script::Devanagari => &["Nirmala UI", "Mangal"],
        Script::EgyptianHieroglyphs => &["Segoe UI Historic"],
        Script::Ethiopic => &[
            "Nyala",
            "Abyssinica SIL",
            "Ethiopia Jiret",
            "Visual Geez Unicode",
            "GF Zemen Unicode",
            "Ebrima",
        ],
        Script::Georgian => &["Sylfaen", "Segoe UI"],
        Script::Glagolitic => &["Segoe UI Historic", "Segoe UI Symbol"],
        Script::Gothic => &["Segoe UI Historic", "Segoe UI Symbol"],
        Script::Greek => &["Times New Roman"],
        Script::Gujarati => &["Nirmala UI", "Shruti"],
        Script::Gurmukhi => &["Nirmala UI", "Raavi"],
        Script::Hangul => HANGUL_FONTS,
        Script::Hebrew => &["David", "Segoe UI"],
        Script::Hiragana => KANA_FONTS,
        Script::ImperialAramaic => &["Segoe UI Historic"],
        Script::InscriptionalPahlavi => &["Segoe UI Historic"],
        Script::InscriptionalParthian => &["Segoe UI Historic"],
        Script::Javanese => &["Javanese Text"],
        Script::Kannada => &["Tunga", "Nirmala UI"],
        Script::Katakana => KANA_FONTS,
        Script::Kharoshthi => &["Segoe UI Historic"],
        Script::Khmer => &["Leelawadee UI", "Khmer UI", "Khmer OS", "MoolBoran", "DaunPenh"],
        Script::Lao => &[
            "Leelawadee UI",
            "Lao UI",
            "DokChampa",
            "Saysettha OT",
            "Phetsarath OT",
            "Code2000",
        ],
        Script::Latin => &["Times New Roman"],
        Script::Lisu => &["Segoe UI"],
        Script::Lycian => &["Segoe UI Historic"],
        Script::Lydian => &["Segoe UI Historic"],
        Script::Malayalam => &["Nirmala UI", "Kartika"],
        Script::MeeteiMayek => &["Nirmala UI"],
        Script::MeroiticCursive => &["Segoe UI Historic", "Segoe UI Symbol"],
        Script::Mongolian => &["Mongolian Baiti"],
        Script::Myanmar => &["Myanmar Text", "Padauk", "Parabaik", "Myanmar3", "Code2000"],
        Script::NewTaiLue => &["Microsoft New Tai Lue"],
        Script::Nko => &["Ebrima"],
        Script::Ogham => &["Segoe UI Historic", "Segoe UI Symbol"],
        Script::OlChiki => &["Nirmala UI"],
        Script::OldItalic => &["Segoe UI Historic", "Segoe UI Symbol"],
        Script::OldPersian => &["Segoe UI Historic"],
        Script::OldSouthArabian => &["Segoe UI Historic"],
        Script::Oriya => &["Kalinga", "ori1Uni", "Lohit Oriya", "Nirmala UI"],
        Script::Orkhon => &["Segoe UI Historic", "Segoe UI Symbol"],
        Script::Osmanya => &["Ebrima"],
        Script::PhagsPa => &["Microsoft PhagsPa"],
        Script::Runic => &["Segoe UI Historic", "Segoe UI Symbol"],
        Script::Shavian => &["Segoe UI Historic"],
        Script::Sinhala => &["Iskoola Pota", "AksharUnicode", "Nirmala UI"],
        Script::SoraSompeng => &["Nirmala UI"],
        Script::Syriac => &["Estrangelo Edessa", "Estrangelo Nisibin", "Code2000"],
        Script::TaiLe => &["Microsoft Tai Le"],
        Script::Tamil => &["Nirmala UI", "Latha"],
        Script::Telugu => &["Nirmala UI", "Gautami"],
        Script::Thaana => &["MV Boli"],
        Script::Thai => &["Tahoma", "Leelawadee UI", "Leelawadee"],
        Script::Tibetan => &["Microsoft Himalaya", "Jomolhari", "Tibetan Machine Uni"],
        Script::Tifinagh => &["Ebrima"],
        Script::Vai => &["Ebrima"],
        Script::Yi => &["Microsoft Yi Baiti", "Nuosu SIL", "Code2000"],
        // Han 由调用方按系统语言展开；Common / Other 没有映射。
        Script::Han | Script::Common | Script::Other => return None,
    })
}

/// `FindMonospaceFontForScript` + `GetFontFamilyForScript`。
fn family_for_script(script: Script, ctx: &FallbackContext<'_>) -> Option<&'static str> {
    if ctx.monospace && matches!(script, Script::Arabic | Script::Hebrew) {
        return Some("courier new");
    }
    let candidates = script_candidates(script)?;
    first_available(ctx.font_mgr, candidates)
}

fn priority_for(code: u32, vs: VariationSelector) -> Priority {
    if !is_emoji(code) {
        return Priority::Text;
    }
    match vs {
        VariationSelector::Emoji => Priority::EmojiEmoji,
        VariationSelector::Text => Priority::EmojiText,
        VariationSelector::None => {
            if is_emoji_presentation(code) {
                Priority::EmojiEmoji
            } else {
                Priority::EmojiText
            }
        }
    }
}

/// `GetFallbackFamily`：返回 `(候选族, 是否按 Han 走 CJK pan-unicode 表)`。
fn hardcoded_family(
    code: u32,
    priority: Priority,
    ctx: &FallbackContext<'_>,
) -> (Option<&'static str>, bool) {
    match priority {
        Priority::EmojiEmoji => return (first_available(ctx.font_mgr, COLOR_EMOJI_FONTS), false),
        Priority::EmojiText => return (first_available(ctx.font_mgr, MONO_EMOJI_FONTS), false),
        Priority::Text => {}
    }

    // `GetFontBasedOnUnicodeBlock`
    if let Some(block) = switch_block_of(code) {
        let fonts = match block {
            SwitchBlock::MonoEmoji => MONO_EMOJI_FONTS,
            SwitchBlock::Symbol => SYMBOL_FONTS,
            SwitchBlock::Math => MATH_FONTS,
        };
        return (first_available(ctx.font_mgr, fonts), false);
    }

    // `GetScript`
    let mut script = script_of(code);
    if (0xFF00..0xFF5F).contains(&code) {
        script = Script::Han;
    }
    if script == Script::Common {
        script = block_script_of(code);
    }
    // Han 按系统语言展开成具体脚本（Blink 用 content locale，缺失时用系统 locale）。
    // 只有展开不出具体脚本时 `script_out` 才仍是 `USCRIPT_HAN`，pan-unicode 才走 CJK 表。
    if script == Script::Han {
        let han_fonts = match ctx.han_script {
            HanScript::Simplified => Some(SIMPLIFIED_HAN_FONTS),
            HanScript::Traditional => Some(TRADITIONAL_HAN_FONTS),
            HanScript::Japanese => Some(KANA_FONTS),
            HanScript::Korean => Some(HANGUL_FONTS),
            HanScript::Unresolved => None,
        };
        if code <= 0xFFFF {
            if let Some(family) = han_fonts.and_then(|fonts| first_available(ctx.font_mgr, fonts)) {
                return (Some(family), false);
            }
        }
    } else if code <= 0xFFFF {
        if let Some(family) = family_for_script(script, ctx) {
            return (Some(family), false);
        }
    }

    // plane 兜底
    let family = match code >> 16 {
        1 => "code2001",
        2 => {
            if (0x2EBF0..=0x2EE5F).contains(&code) {
                "simsun-extg"
            } else if ctx.han_script == HanScript::Traditional {
                "pmingliu-extb"
            } else {
                "simsun-extb"
            }
        }
        3 => "simsun-extg",
        _ => "lucida sans unicode",
    };
    (Some(family), script == Script::Han && ctx.han_script == HanScript::Unresolved)
}

/// `FallbackLocaleForCharacter`。
fn dwrite_locale<'a>(priority: Priority, code: u32, ctx: &'a FallbackContext<'a>) -> &'a str {
    match priority {
        Priority::EmojiEmoji => return "und-zsye",
        Priority::EmojiText => return "und-zsmth",
        Priority::Text => {}
    }
    // Han 走 `LayoutLocale::LocaleForHan`，拿不到具体脚本时 Blink 兜底成 "zh-Hant"。
    if script_of(code) == Script::Han || (0xFF00..0xFF5F).contains(&code) {
        return match ctx.han_script {
            HanScript::Simplified => "zh-Hans",
            HanScript::Traditional => "zh-Hant",
            HanScript::Japanese => "ja",
            HanScript::Korean => "ko",
            HanScript::Unresolved => "zh-Hant",
        };
    }
    ctx.locale
}

/// 解析单个字符的系统回退字体。
pub(crate) fn resolve(
    ctx: &FallbackContext<'_>,
    ch: char,
    vs: VariationSelector,
) -> Option<FallbackFont> {
    let code = ch as u32;
    let mgr = ctx.font_mgr;

    // 1. 标准样式回退。
    if is_italic_or_bold(ctx.style) {
        if let Some(face) = contains(mgr, ctx.primary_family, normal_style(), code) {
            return Some(FallbackFont {
                family: ctx.primary_family.to_string(),
                style: normal_style(),
                typeface: face,
            });
        }
    }

    // 2. 硬编码候选。
    let priority = priority_for(code, vs);
    let (candidate, use_cjk_pan) = hardcoded_family(code, priority, ctx);
    if let Some(family) = candidate {
        if let Some(face) = contains(mgr, family, ctx.style, code) {
            return Some(FallbackFont {
                family: family.to_string(),
                style: ctx.style,
                typeface: face,
            });
        }
    }

    // 3. pan-unicode 探测。
    let pan = if use_cjk_pan {
        CJK_PAN_FONTS
    } else {
        COMMON_PAN_FONTS
    };
    for family in pan {
        if let Some(face) = contains(mgr, family, ctx.style, code) {
            return Some(FallbackFont {
                family: (*family).to_string(),
                style: ctx.style,
                typeface: face,
            });
        }
    }

    // 4. DWrite 兜底。
    let locale = dwrite_locale(priority, code, ctx);
    mgr.match_family_style_character(ctx.primary_family, ctx.style, &[locale], code as i32)
        .map(|face| FallbackFont {
            family: face.family_name(),
            style: face.font_style(),
            typeface: face,
        })
}
