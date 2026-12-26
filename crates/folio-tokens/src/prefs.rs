//! 偏好持久化：主题 / 密度 / 品牌。
//!
//! 原版用三个 localStorage 键（`folio.theme` / `folio.density` / `folio.brand`），
//! 桌面端落到一个 JSON 对象里、键名沿用这三个，迁移时可以直接搬。
//!
//! 这里只做序列化 / 反序列化（往返测试），文件读写由运行时负责。

use crate::brand::{BrandExport, BrandInput};

/// 主题键。
pub const THEME_KEY: &str = "folio.theme";
/// 密度键。
pub const DENSITY_KEY: &str = "folio.density";
/// 品牌键。
pub const BRAND_KEY: &str = "folio.brand";

/// 一份偏好。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Preferences {
    /// `data-folio-theme`；`None` 表示没存过（启动时决定是否跟随系统）。
    pub theme: Option<String>,
    /// `data-f-density`；`None` 表示默认密度。
    pub density: Option<String>,
    /// 自定义品牌；`None` 表示用 CSS 默认主色。
    pub brand: Option<BrandExport>,
}

impl Preferences {
    /// 序列化成 JSON 对象。
    pub fn to_json(&self) -> String {
        let mut out = String::from("{");
        let mut first = true;
        let mut field = |out: &mut String, key: &str, value: String| {
            if !first {
                out.push(',');
            }
            first = false;
            out.push_str(&quote(key));
            out.push(':');
            out.push_str(&value);
        };

        if let Some(theme) = &self.theme {
            field(&mut out, THEME_KEY, quote(theme));
        }
        if let Some(density) = &self.density {
            field(&mut out, DENSITY_KEY, quote(density));
        }
        if let Some(brand) = &self.brand {
            let mut value = String::from("{");
            value.push_str(&format!("{}:{}", quote("name"), quote(&brand.name)));
            if let Some(input) = &brand.value {
                let encoded = match input {
                    BrandInput::Single(text) => quote(text),
                    BrandInput::Pair(first, second) => {
                        format!("[{},{}]", quote(first), quote(second))
                    }
                };
                value.push_str(&format!(",{}:{}", quote("value"), encoded));
            }
            value.push_str(&format!(",{}:{}", quote("ink"), quote(&brand.ink)));
            value.push_str(&format!(",{}:{}", quote("aa"), brand.aa));
            value.push_str(&format!(",{}:{}", quote("theme"), quote(&brand.theme)));
            value.push('}');
            field(&mut out, BRAND_KEY, value);
        }

        out.push('}');
        out
    }

    /// 从 JSON 对象解析；键缺失即 `None`，格式错误返回 `Err`。
    pub fn from_json(text: &str) -> Result<Self, String> {
        let value = parse_json(text)?;
        let Json::Object(fields) = value else {
            return Err("顶层必须是对象".to_string());
        };
        let get = |key: &str| {
            fields
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value)
        };

        let theme = match get(THEME_KEY) {
            Some(Json::Str(text)) => Some(text.clone()),
            Some(Json::Null) | None => None,
            Some(_) => return Err(format!("{THEME_KEY} 必须是字符串")),
        };
        let density = match get(DENSITY_KEY) {
            Some(Json::Str(text)) => Some(text.clone()),
            Some(Json::Null) | None => None,
            Some(_) => return Err(format!("{DENSITY_KEY} 必须是字符串")),
        };
        let brand = match get(BRAND_KEY) {
            Some(Json::Object(brand)) => Some(brand_export_from_json(brand)?),
            Some(Json::Null) | None => None,
            Some(_) => return Err(format!("{BRAND_KEY} 必须是对象")),
        };

        Ok(Self {
            theme,
            density,
            brand,
        })
    }
}

fn brand_export_from_json(fields: &[(String, Json)]) -> Result<BrandExport, String> {
    let get = |key: &str| {
        fields
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    };
    let text = |key: &str| match get(key) {
        Some(Json::Str(value)) => Ok(value.clone()),
        Some(Json::Null) | None => Ok(String::new()),
        Some(_) => Err(format!("brand.{key} 必须是字符串")),
    };
    let value = match get("value") {
        Some(Json::Str(single)) => Some(BrandInput::Single(single.clone())),
        Some(Json::Array(items)) => match items.as_slice() {
            [Json::Str(first), Json::Str(second)] => {
                Some(BrandInput::Pair(first.clone(), second.clone()))
            }
            _ => return Err("brand.value 数组必须恰好是两个字符串".to_string()),
        },
        Some(Json::Null) | None => None,
        Some(_) => return Err("brand.value 必须是字符串或双元素数组".to_string()),
    };

    Ok(BrandExport {
        name: text("name")?,
        value,
        ink: text("ink")?,
        aa: matches!(get("aa"), Some(Json::Bool(true))),
        theme: text("theme")?,
    })
}

fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// ---------------------------------------------------------------------------
// 最小 JSON 子集：对象 / 数组 / 字符串 / 布尔 / null / 数字
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Number(f64),
    Str(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

fn parse_json(text: &str) -> Result<Json, String> {
    let mut parser = Parser {
        chars: text.chars().collect(),
        pos: 0,
    };
    parser.skip_ws();
    let value = parser.value()?;
    parser.skip_ws();
    if parser.pos != parser.chars.len() {
        return Err(format!("第 {} 个字符之后还有多余内容", parser.pos));
    }
    Ok(value)
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek();
        if ch.is_some() {
            self.pos += 1;
        }
        ch
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(c) if c.is_whitespace()) {
            self.pos += 1;
        }
    }

    fn expect(&mut self, expected: char) -> Result<(), String> {
        match self.bump() {
            Some(ch) if ch == expected => Ok(()),
            other => Err(format!("期望 {expected:?}，实际 {other:?}")),
        }
    }

    fn literal(&mut self, word: &str) -> Result<(), String> {
        for expected in word.chars() {
            self.expect(expected)?;
        }
        Ok(())
    }

    fn value(&mut self) -> Result<Json, String> {
        self.skip_ws();
        match self.peek() {
            Some('{') => self.object(),
            Some('[') => self.array(),
            Some('"') => Ok(Json::Str(self.string()?)),
            Some('t') => {
                self.literal("true")?;
                Ok(Json::Bool(true))
            }
            Some('f') => {
                self.literal("false")?;
                Ok(Json::Bool(false))
            }
            Some('n') => {
                self.literal("null")?;
                Ok(Json::Null)
            }
            Some(c) if c == '-' || c.is_ascii_digit() => self.number(),
            other => Err(format!("无法解析 {other:?}")),
        }
    }

    fn object(&mut self) -> Result<Json, String> {
        self.expect('{')?;
        let mut fields = Vec::new();
        self.skip_ws();
        if self.peek() == Some('}') {
            self.pos += 1;
            return Ok(Json::Object(fields));
        }
        loop {
            self.skip_ws();
            let key = self.string()?;
            self.skip_ws();
            self.expect(':')?;
            let value = self.value()?;
            fields.push((key, value));
            self.skip_ws();
            match self.bump() {
                Some(',') => continue,
                Some('}') => return Ok(Json::Object(fields)),
                other => return Err(format!("对象里期望 ',' 或 '}}'，实际 {other:?}")),
            }
        }
    }

    fn array(&mut self) -> Result<Json, String> {
        self.expect('[')?;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(']') {
            self.pos += 1;
            return Ok(Json::Array(items));
        }
        loop {
            items.push(self.value()?);
            self.skip_ws();
            match self.bump() {
                Some(',') => continue,
                Some(']') => return Ok(Json::Array(items)),
                other => return Err(format!("数组里期望 ',' 或 ']'，实际 {other:?}")),
            }
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.expect('"')?;
        let mut out = String::new();
        loop {
            match self.bump() {
                Some('"') => return Ok(out),
                Some('\\') => {
                    let escape = self.bump().ok_or("转义序列不完整")?;
                    match escape {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'b' => out.push('\u{8}'),
                        'f' => out.push('\u{c}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let mut code = 0u32;
                            for _ in 0..4 {
                                let digit = self.bump().ok_or("\\u 转义不完整")?;
                                code = code * 16
                                    + digit.to_digit(16).ok_or("\\u 转义不是十六进制")?;
                            }
                            out.push(char::from_u32(code).ok_or("\\u 转义超出范围")?);
                        }
                        other => return Err(format!("未知转义 \\{other}")),
                    }
                }
                Some(ch) => out.push(ch),
                None => return Err("字符串没有闭合".to_string()),
            }
        }
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.pos;
        if self.peek() == Some('-') {
            self.pos += 1;
        }
        while matches!(self.peek(), Some(c) if c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))
        {
            self.pos += 1;
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        text.parse::<f64>()
            .map(Json::Number)
            .map_err(|_| format!("数字解析失败：{text}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_theme_density_and_brand() {
        let prefs = Preferences {
            theme: Some("dark".to_string()),
            density: Some("compact".to_string()),
            brand: Some(BrandExport {
                name: "blue".to_string(),
                value: Some(BrandInput::Pair("#3b82f6".into(), "#2563eb".into())),
                ink: String::new(),
                aa: true,
                theme: "dark".to_string(),
            }),
        };
        let json = prefs.to_json();
        let parsed = Preferences::from_json(&json).expect("往返解析");
        assert_eq!(parsed, prefs);
    }

    #[test]
    fn round_trips_single_color_brand_and_empty_prefs() {
        let prefs = Preferences {
            theme: None,
            density: None,
            brand: Some(BrandExport {
                name: "custom".to_string(),
                value: Some(BrandInput::Single("#10b981".into())),
                ink: "#ffffff".to_string(),
                aa: false,
                theme: "light".to_string(),
            }),
        };
        let parsed = Preferences::from_json(&prefs.to_json()).expect("往返解析");
        assert_eq!(parsed, prefs);

        let empty = Preferences::default();
        assert_eq!(empty.to_json(), "{}");
        assert_eq!(Preferences::from_json("{}").expect("空对象"), empty);
    }

    #[test]
    fn escapes_are_written_and_read() {
        let prefs = Preferences {
            theme: Some("引号\" 反斜杠\\ 换行\n 制表\t".to_string()),
            density: None,
            brand: None,
        };
        let json = prefs.to_json();
        assert!(json.contains("\\\""));
        assert!(json.contains("\\n"));
        let parsed = Preferences::from_json(&json).expect("往返解析");
        assert_eq!(parsed, prefs);
        // \u 转义
        let parsed = Preferences::from_json("{\"folio.theme\":\"\\u4e2d\\u6587\"}").expect("解析");
        assert_eq!(parsed.theme.as_deref(), Some("中文"));
    }

    #[test]
    fn malformed_input_is_an_error() {
        assert!(Preferences::from_json("[]").is_err());
        assert!(Preferences::from_json("{\"folio.theme\":1}").is_err());
        assert!(Preferences::from_json("{\"folio.brand\":{\"value\":[\"#fff\"]}}").is_err());
        assert!(Preferences::from_json("{\"folio.theme\":\"dark\"} 多余").is_err());
        assert!(Preferences::from_json("{\"folio.theme\":\"dark\"").is_err());
    }

    #[test]
    fn null_fields_are_treated_as_absent() {
        let parsed = Preferences::from_json(
            "{\"folio.theme\":null,\"folio.density\":null,\"folio.brand\":null}",
        )
        .expect("解析");
        assert_eq!(parsed, Preferences::default());
    }
}
