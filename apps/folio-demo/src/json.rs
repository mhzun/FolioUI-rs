//! 极简 JSON 解析（只吃 `xtask probe` 的输出，不做通用化）。
//!
//! workspace 没有引入 serde，这里手写一个够用的子集：对象 / 数组 / 字符串 / 数字 / 布尔 / null，
//! 支持 `\"` `\\` `\/` `\b` `\f` `\n` `\r` `\t` 与 `\uXXXX`。

#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Json::Num(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(items) => Some(items),
            _ => None,
        }
    }

    /// 读出 `[x, y, w, h]` 形式的四元组。
    pub fn as_rect(&self) -> Option<[f64; 4]> {
        let items = self.as_arr()?;
        if items.len() < 4 {
            return None;
        }
        Some([
            items[0].as_f64()?,
            items[1].as_f64()?,
            items[2].as_f64()?,
            items[3].as_f64()?,
        ])
    }
}

pub fn parse(src: &str) -> Result<Json, String> {
    let bytes: Vec<char> = src.chars().collect();
    let mut pos = 0usize;
    let value = parse_value(&bytes, &mut pos)?;
    skip_ws(&bytes, &mut pos);
    if pos != bytes.len() {
        return Err(format!("第 {pos} 个字符处有多余内容"));
    }
    Ok(value)
}

fn skip_ws(src: &[char], pos: &mut usize) {
    while *pos < src.len() && src[*pos].is_whitespace() {
        *pos += 1;
    }
}

fn parse_value(src: &[char], pos: &mut usize) -> Result<Json, String> {
    skip_ws(src, pos);
    let Some(&c) = src.get(*pos) else {
        return Err("内容意外结束".into());
    };
    match c {
        '{' => parse_object(src, pos),
        '[' => parse_array(src, pos),
        '"' => parse_string(src, pos).map(Json::Str),
        't' => expect(src, pos, "true").map(|_| Json::Bool(true)),
        'f' => expect(src, pos, "false").map(|_| Json::Bool(false)),
        'n' => expect(src, pos, "null").map(|_| Json::Null),
        _ => parse_number(src, pos),
    }
}

fn expect(src: &[char], pos: &mut usize, word: &str) -> Result<(), String> {
    for expected in word.chars() {
        if src.get(*pos) != Some(&expected) {
            return Err(format!("第 {pos} 个字符处应为 `{word}`"));
        }
        *pos += 1;
    }
    Ok(())
}

fn parse_object(src: &[char], pos: &mut usize) -> Result<Json, String> {
    *pos += 1; // '{'
    let mut pairs = Vec::new();
    skip_ws(src, pos);
    if src.get(*pos) == Some(&'}') {
        *pos += 1;
        return Ok(Json::Obj(pairs));
    }
    loop {
        skip_ws(src, pos);
        let key = parse_string(src, pos)?;
        skip_ws(src, pos);
        if src.get(*pos) != Some(&':') {
            return Err(format!("第 {pos} 个字符处应为 `:`"));
        }
        *pos += 1;
        let value = parse_value(src, pos)?;
        pairs.push((key, value));
        skip_ws(src, pos);
        match src.get(*pos) {
            Some(&',') => *pos += 1,
            Some(&'}') => {
                *pos += 1;
                return Ok(Json::Obj(pairs));
            }
            _ => return Err(format!("第 {pos} 个字符处应为 `,` 或 `}}`")),
        }
    }
}

fn parse_array(src: &[char], pos: &mut usize) -> Result<Json, String> {
    *pos += 1; // '['
    let mut items = Vec::new();
    skip_ws(src, pos);
    if src.get(*pos) == Some(&']') {
        *pos += 1;
        return Ok(Json::Arr(items));
    }
    loop {
        items.push(parse_value(src, pos)?);
        skip_ws(src, pos);
        match src.get(*pos) {
            Some(&',') => *pos += 1,
            Some(&']') => {
                *pos += 1;
                return Ok(Json::Arr(items));
            }
            _ => return Err(format!("第 {pos} 个字符处应为 `,` 或 `]`")),
        }
    }
}

fn parse_string(src: &[char], pos: &mut usize) -> Result<String, String> {
    if src.get(*pos) != Some(&'"') {
        return Err(format!("第 {pos} 个字符处应为 `\"`"));
    }
    *pos += 1;
    let mut out = String::new();
    while let Some(&c) = src.get(*pos) {
        *pos += 1;
        match c {
            '"' => return Ok(out),
            '\\' => {
                let Some(&esc) = src.get(*pos) else {
                    return Err("转义序列不完整".into());
                };
                *pos += 1;
                match esc {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    '/' => out.push('/'),
                    'b' => out.push('\u{8}'),
                    'f' => out.push('\u{c}'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'u' => {
                        let code = read_hex4(src, pos)?;
                        out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                    }
                    other => return Err(format!("未知转义 `\\{other}`")),
                }
            }
            other => out.push(other),
        }
    }
    Err("字符串没有结束引号".into())
}

fn read_hex4(src: &[char], pos: &mut usize) -> Result<u32, String> {
    let mut code = 0u32;
    for _ in 0..4 {
        let Some(&c) = src.get(*pos) else {
            return Err("\\u 转义不完整".into());
        };
        *pos += 1;
        let digit = c.to_digit(16).ok_or_else(|| format!("`{c}` 不是十六进制数字"))?;
        code = code * 16 + digit;
    }
    Ok(code)
}

fn parse_number(src: &[char], pos: &mut usize) -> Result<Json, String> {
    let start = *pos;
    if src.get(*pos) == Some(&'-') {
        *pos += 1;
    }
    while let Some(&c) = src.get(*pos) {
        if c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-') {
            *pos += 1;
        } else {
            break;
        }
    }
    let text: String = src[start..*pos].iter().collect();
    text.parse::<f64>()
        .map(Json::Num)
        .map_err(|_| format!("无法解析数字 `{text}`"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nested_values() {
        let json = parse(
            r#"{"viewport": {"width": 1440, "height": 1000, "dpr": 1},
                "elements": [{"path": [0, 3], "rect": [0, 0, 100.5, 20], "visible": true, "id": null}]}"#,
        )
        .expect("应可解析");
        assert_eq!(
            json.get("viewport").and_then(|v| v.get("width")).and_then(Json::as_f64),
            Some(1440.0)
        );
        let elements = json.get("elements").and_then(Json::as_arr).expect("数组");
        assert_eq!(elements.len(), 1);
        assert_eq!(elements[0].get("rect").and_then(Json::as_rect), Some([0.0, 0.0, 100.5, 20.0]));
        assert_eq!(elements[0].get("visible").and_then(Json::as_bool), Some(true));
        assert_eq!(elements[0].get("id"), Some(&Json::Null));
    }

    #[test]
    fn decodes_string_escapes() {
        let json = parse(r#"{"s": "a\"b\\c\nd\u4e2de"}"#).expect("应可解析");
        assert_eq!(json.get("s").and_then(Json::as_str), Some("a\"b\\c\nd中e"));
    }

    #[test]
    fn rejects_trailing_garbage() {
        assert!(parse("{} {}").is_err());
        assert!(parse("{\"a\": }").is_err());
    }
}
