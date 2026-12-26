//! Style types and font-stack parsing.

use std::sync::OnceLock;

use folio_values::Color;

/// CSS `line-height` 语义。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LineHeight {
    /// 字体自然行高。
    Normal,
    /// 行盒高度 = `multiplier * font_size`。
    Multiplier(f32),
    /// 行盒高度 = 指定像素值。
    Px(f32),
}

/// 文本对齐。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

/// 文本样式规格。
#[derive(Debug, Clone, PartialEq)]
pub struct TextStyleSpec {
    pub families: Vec<String>,
    pub size: f32,
    pub weight: u16,
    pub italic: bool,
    pub color: Color,
    pub letter_spacing: f32,
    pub line_height: LineHeight,
    pub tabular_nums: bool,
}

/// 归一化后的样式（用于缓存键与构建 Skia 样式）。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NormalizedStyle {
    pub families: Vec<String>,
    pub size: f32,
    pub weight: u16,
    pub italic: bool,
    pub color_argb: u32,
    pub letter_spacing: f32,
    pub line_height: LineHeight,
    pub tabular_nums: bool,
}

impl NormalizedStyle {
    pub(crate) fn from_spec(spec: &TextStyleSpec) -> Self {
        let size = finite_clamp(spec.size, 0.01, 1000.0);
        let weight = spec.weight.clamp(1, 1000);
        let letter_spacing = finite_clamp(spec.letter_spacing, -1000.0, 1000.0);
        let line_height = match spec.line_height {
            LineHeight::Normal => LineHeight::Normal,
            LineHeight::Multiplier(m) => LineHeight::Multiplier(finite_clamp(m, 0.0, 1000.0)),
            LineHeight::Px(px) => LineHeight::Px(finite_clamp(px, 0.0, 100_000.0)),
        };
        let families = if spec.families.is_empty() {
            // CSS 的初始值就是「默认字体」（见 [`default_font_family`]），不是 sans-serif。
            vec![default_font_family().to_string()]
        } else {
            spec.families.clone()
        };
        Self {
            families,
            size,
            weight,
            italic: spec.italic,
            color_argb: spec.color.to_argb(),
            letter_spacing,
            line_height,
            tabular_nums: spec.tabular_nums,
        }
    }
}

/// 把 `value` 夹到 `[min, max]`；NaN / 无穷先归零。
fn finite_clamp(value: f32, min: f32, max: f32) -> f32 {
    let value = if value.is_finite() { value } else { 0.0 };
    value.clamp(min, max)
}

/// 解析 CSS `font-family` 字符串。
///
/// - 按顶层逗号切分，去引号，trim。
/// - 泛型族映射：`sans-serif` → `Segoe UI`，`monospace` → `Consolas`，
///   `serif` → `Times New Roman`，`system-ui` → `Segoe UI`。
///
/// **不追加**任何 CJK 兜底族：Blink 的字体栈就是 CSS 写的那几个族，缺字时走
/// 「默认字体 → 系统回退」（见 `default_font_family` 与 `engine::resolved_families`）。
/// 往字体栈里塞 `Microsoft YaHei UI` 会让表单控件（`font-family: Arial`）的中文
/// 落到微软雅黑，行盒比浏览器矮 1px。
pub fn parse_font_stack(css_value: &str) -> Vec<String> {
    let parts = folio_values::split_top_level(css_value, ',');
    let mut out = Vec::with_capacity(parts.len());
    for part in parts {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let name = strip_quotes(trimmed);
        if name.is_empty() {
            continue;
        }
        out.push(map_generic(name).to_string());
    }
    out
}

/// 泛型族名 → Windows 上的具体族名；非泛型原样返回。
pub(crate) fn map_generic(name: &str) -> &str {
    match name.to_ascii_lowercase().as_str() {
        "sans-serif" | "system-ui" => "Segoe UI",
        "monospace" => "Consolas",
        "serif" => "Times New Roman",
        _ => name,
    }
}

/// Blink 的「默认字体」阶段：`font-family` 的初始值。
///
/// Chromium 的初始 `font-family` 不是 `serif`，而是按浏览器语言取的默认标准字体
/// （`IDS_STANDARD_FONT_FAMILY`）。实测 Edge headless（`--lang` 切换、用户偏好为空）：
/// `en-US` → `Times New Roman`，`zh-CN` / `zh-TW` / `zh-HK` / `ja` / `ko` → `Noto Sans SC`。
///
/// Blink 的回退链是「字体栈 → 默认字体 → 系统回退」，默认字体排在系统回退**之前**：
/// 字体栈里没有中文字体时（表单控件的 `Arial`），中文落到 Noto Sans SC，
/// 而不是 DWrite 系统回退给出的微软雅黑。行盒口径差 1px 就是这么来的
/// （11px Arial + 中文：浏览器 A=13 D=3，微软雅黑 A=11 D=3）。
pub(crate) fn default_font_family() -> &'static str {
    static FAMILY: OnceLock<&'static str> = OnceLock::new();
    FAMILY.get_or_init(|| match primary_language().as_str() {
        "zh" | "ja" | "ko" => "Noto Sans SC",
        _ => "Times New Roman",
    })
}

/// 系统用户区域的主语言子标签（小写，如 `zh`）。
fn primary_language() -> String {
    static LANG: OnceLock<String> = OnceLock::new();
    LANG.get_or_init(|| {
        platform::user_locale()
            .split('-')
            .next()
            .unwrap_or("en")
            .to_ascii_lowercase()
    })
    .clone()
}

/// 系统用户区域名（如 `zh-CN`）；取不到时返回 `en-US`。
///
/// Blink 的默认字体与 Han 回退都按浏览器语言取，这里统一用系统用户区域。
pub(crate) fn user_locale() -> &'static str {
    static LOCALE: OnceLock<String> = OnceLock::new();
    LOCALE.get_or_init(platform::user_locale).as_str()
}

#[cfg(target_os = "windows")]
mod platform {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultLocaleName(lp_locale_name: *mut u16, cch_locale_name: i32) -> i32;
    }

    /// 系统用户区域名（如 `zh-CN`）；取不到时返回 `en-US`。
    pub fn user_locale() -> String {
        // LOCALE_NAME_MAX_LENGTH = 85，含结尾 NUL。
        let mut buf = [0u16; 85];
        // SAFETY: 缓冲区长度随 `cchLocaleName` 传入，API 只写不超过该长度的
        // UTF-16 串并保证以 NUL 结尾，返回值是含 NUL 的字符数。
        let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
        if len <= 1 {
            return "en-US".to_string();
        }
        String::from_utf16_lossy(&buf[..(len as usize - 1)])
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    pub fn user_locale() -> String {
        "en-US".to_string()
    }
}

fn strip_quotes(s: &str) -> &str {
    let bytes = s.as_bytes();
    if bytes.len() >= 2 {
        let first = bytes[0];
        let last = bytes[bytes.len() - 1];
        if (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'') {
            return &s[1..s.len() - 1];
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_stack_handles_quotes_and_generics() {
        let stack = parse_font_stack("\"Helvetica Neue\", sans-serif, 'Arial', monospace");
        assert_eq!(
            stack,
            vec![
                "Helvetica Neue".to_string(),
                "Segoe UI".to_string(),
                "Arial".to_string(),
                "Consolas".to_string(),
            ]
        );
    }

    #[test]
    fn font_stack_keeps_explicit_cjk_family() {
        let stack = parse_font_stack("Segoe UI, Microsoft YaHei UI");
        assert_eq!(
            stack,
            vec!["Segoe UI".to_string(), "Microsoft YaHei UI".to_string()]
        );
    }

    /// 字体栈不再追加 CJK 兜底族：缺字时走「默认字体 → 系统回退」。
    #[test]
    fn font_stack_empty() {
        let stack = parse_font_stack("");
        assert!(stack.is_empty(), "stack={stack:?}");
    }

    #[test]
    fn default_font_family_matches_locale() {
        // 浏览器实测：zh-CN → Noto Sans SC，en-US → Times New Roman。
        let family = default_font_family();
        assert!(
            family == "Noto Sans SC" || family == "Times New Roman",
            "family={family}"
        );
        let locale = platform::user_locale();
        let expect_cjk = locale.starts_with("zh") || locale.starts_with("ja") || locale.starts_with("ko");
        assert_eq!(family == "Noto Sans SC", expect_cjk, "locale={locale}");
    }

    #[test]
    fn generics_map_to_windows_families() {
        assert_eq!(map_generic("sans-serif"), "Segoe UI");
        assert_eq!(map_generic("system-ui"), "Segoe UI");
        assert_eq!(map_generic("monospace"), "Consolas");
        assert_eq!(map_generic("serif"), "Times New Roman");
        assert_eq!(map_generic("Arial"), "Arial");
    }
}
