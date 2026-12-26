//! 极简 CSS 值扫描器：值类型解析共用，不依赖 folio-css 的 token 流。

/// 标识符起始字符（不含 `-`，由 [`Scanner::ident`] 单独处理）。
fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || !c.is_ascii()
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-' || !c.is_ascii()
}

/// 值字符串扫描器。
///
/// 失败时可能已经消费了部分输入（例如 [`Scanner::function`] 会先吃掉函数名），
/// 需要回退的调用方请用 [`Scanner::pos`] / [`Scanner::set_pos`]。
#[derive(Debug, Clone)]
pub struct Scanner<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> Scanner<'a> {
    pub fn new(src: &'a str) -> Self {
        Self { src, pos: 0 }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn set_pos(&mut self, pos: usize) {
        self.pos = pos.min(self.src.len());
    }

    pub fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    pub fn is_eof(&self) -> bool {
        self.pos >= self.src.len()
    }

    pub fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    pub fn skip_ws(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
    }

    pub fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.pos += c.len_utf8();
            true
        } else {
            false
        }
    }

    /// 读取一个标识符（允许前导 `-` / `--`）。
    pub fn ident(&mut self) -> Option<&'a str> {
        let start = self.pos;
        let mut chars = self.rest().char_indices();
        let (_, first) = chars.next()?;
        let mut end;
        if first == '-' {
            match chars.next() {
                Some((i, c)) if is_name_start(c) || c == '-' => end = i + c.len_utf8(),
                _ => return None,
            }
        } else if is_name_start(first) {
            end = first.len_utf8();
        } else {
            return None;
        }
        for (i, c) in chars {
            if is_name_char(c) {
                end = i + c.len_utf8();
            } else {
                break;
            }
        }
        self.pos = start + end;
        Some(&self.src[start..self.pos])
    }

    /// 读取一个数字及其单位（单位可能为空、`%` 或标识符）。
    pub fn number(&mut self) -> Option<(f32, &'a str)> {
        let rest = self.rest();
        let bytes = rest.as_bytes();
        let len = bytes.len();
        let mut i = 0usize;
        if i < len && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        let int_start = i;
        while i < len && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let int_digits = i - int_start;
        let mut frac_digits = 0usize;
        if i < len && bytes[i] == b'.' {
            let dot = i;
            i += 1;
            let frac_start = i;
            while i < len && bytes[i].is_ascii_digit() {
                i += 1;
            }
            frac_digits = i - frac_start;
            if frac_digits == 0 {
                i = dot;
            }
        }
        if int_digits == 0 && frac_digits == 0 {
            return None;
        }
        if i < len && (bytes[i] == b'e' || bytes[i] == b'E') {
            let save = i;
            let mut j = i + 1;
            if j < len && (bytes[j] == b'+' || bytes[j] == b'-') {
                j += 1;
            }
            let exp_start = j;
            while j < len && bytes[j].is_ascii_digit() {
                j += 1;
            }
            i = if j > exp_start { j } else { save };
        }
        let value: f32 = rest[..i].parse().ok()?;
        let unit_start = i;
        while i < len {
            let c = rest[i..].chars().next()?;
            if is_name_char(c) || c == '%' {
                i += c.len_utf8();
            } else {
                break;
            }
        }
        let unit = &rest[unit_start..i];
        self.pos += i;
        Some((value, unit))
    }

    /// 读取 `#` 开头的哈希值（不含 `#`）。
    pub fn hash(&mut self) -> Option<&'a str> {
        if !self.eat('#') {
            return None;
        }
        let start = self.pos;
        while let Some(c) = self.peek() {
            if is_name_char(c) {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
        if self.pos == start {
            return None;
        }
        Some(&self.src[start..self.pos])
    }

    /// 读取 `name(...)`，返回（函数名，括号内原文）。
    ///
    /// 括号必须配对；字符串字面量里的括号不计入深度。
    pub fn function(&mut self) -> Option<(&'a str, &'a str)> {
        let name = self.ident()?;
        if !self.eat('(') {
            return None;
        }
        let inner_start = self.pos;
        let bytes = self.src.as_bytes();
        let mut depth = 1usize;
        let mut i = self.pos;
        while i < bytes.len() {
            match bytes[i] {
                b'(' => {
                    depth += 1;
                    i += 1;
                }
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        let inner = &self.src[inner_start..i];
                        self.pos = i + 1;
                        return Some((name, inner));
                    }
                    i += 1;
                }
                b'"' | b'\'' => {
                    let quote = bytes[i];
                    i += 1;
                    while i < bytes.len() && bytes[i] != quote {
                        if bytes[i] == b'\\' {
                            i += 1;
                        }
                        i += 1;
                    }
                    i += 1;
                }
                _ => i += 1,
            }
        }
        None
    }
}

/// 角度单位折算成度。单位为空时返回 `None`（CSS 角度必须带单位，变换函数里的无单位 0 由调用方特判）。
pub fn angle_to_deg(value: f32, unit: &str) -> Option<f32> {
    if unit.eq_ignore_ascii_case("deg") {
        Some(value)
    } else if unit.eq_ignore_ascii_case("grad") {
        Some(value * 0.9)
    } else if unit.eq_ignore_ascii_case("rad") {
        Some(value.to_degrees())
    } else if unit.eq_ignore_ascii_case("turn") {
        Some(value * 360.0)
    } else {
        None
    }
}

/// 按顶层分隔符切分（括号 / 方括号 / 字符串内部不切），每段去掉首尾空白。
///
/// 保留空段，由调用方判定是否非法。`sep` 必须是 ASCII 字符。
pub fn split_top_level(src: &str, sep: char) -> Vec<&str> {
    let sep_byte = sep as u8;
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' => {
                depth += 1;
                i += 1;
            }
            b')' | b']' => {
                depth -= 1;
                i += 1;
            }
            b'"' | b'\'' => {
                let quote = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != quote {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i += 1;
            }
            b if b == sep_byte && depth == 0 => {
                out.push(src[start..i].trim());
                start = i + 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    out.push(src[start..].trim());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_units() {
        let mut s = Scanner::new("12px -6px 50% .5 0 1.5e2px");
        assert_eq!(s.number(), Some((12.0, "px")));
        s.skip_ws();
        assert_eq!(s.number(), Some((-6.0, "px")));
        s.skip_ws();
        assert_eq!(s.number(), Some((50.0, "%")));
        s.skip_ws();
        assert_eq!(s.number(), Some((0.5, "")));
        s.skip_ws();
        assert_eq!(s.number(), Some((0.0, "")));
        s.skip_ws();
        assert_eq!(s.number(), Some((150.0, "px")));
        assert!(s.is_eof());
    }

    #[test]
    fn idents_hashes_and_functions() {
        let mut s = Scanner::new("inset #f6a01a rgba(1, 2, 3, .5) --f-x");
        assert_eq!(s.ident(), Some("inset"));
        s.skip_ws();
        assert_eq!(s.hash(), Some("f6a01a"));
        s.skip_ws();
        assert_eq!(s.function(), Some(("rgba", "1, 2, 3, .5")));
        s.skip_ws();
        assert_eq!(s.ident(), Some("--f-x"));
        assert!(s.is_eof());
    }

    #[test]
    fn nested_functions_keep_inner_text() {
        let mut s = Scanner::new("linear-gradient(90deg, rgba(1, 2, 3, .5) 25%, transparent 25%)");
        let (name, inner) = s.function().unwrap();
        assert_eq!(name, "linear-gradient");
        assert_eq!(inner, "90deg, rgba(1, 2, 3, .5) 25%, transparent 25%");
        assert!(s.is_eof());
    }

    #[test]
    fn split_keeps_nested_commas() {
        let parts = split_top_level("0 1px 2px rgba(16, 24, 40, .05), 0 4px 12px -6px red", ',');
        assert_eq!(
            parts,
            vec!["0 1px 2px rgba(16, 24, 40, .05)", "0 4px 12px -6px red"]
        );
        assert_eq!(split_top_level("a,,b", ','), vec!["a", "", "b"]);
    }

    #[test]
    fn strings_do_not_break_scanning() {
        let parts = split_top_level("\"a,b\", c", ',');
        assert_eq!(parts, vec!["\"a,b\"", "c"]);
    }
}
