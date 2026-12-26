//! 字符引用解码：具名实体子集与十进制 / 十六进制数字实体。
//!
//! 只覆盖 demo 页用得到的具名实体；识别不出的引用按原样保留（与浏览器一致）。

/// 把文本里的字符引用解码成字符。
pub fn decode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        match parse_reference(rest) {
            Some((ch, len)) => {
                out.push(ch);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// 解析以 `&` 开头的字符引用，返回（解码结果、消耗的字节数）。
fn parse_reference(s: &str) -> Option<(char, usize)> {
    if s.as_bytes().get(1) == Some(&b'#') {
        return numeric_reference(s);
    }
    let end = s[1..].find(';')? + 1;
    let name = &s[1..end];
    named(name).map(|ch| (ch, end + 1))
}

/// 数字字符引用：`&#NN;` / `&#xHH;`。
fn numeric_reference(s: &str) -> Option<(char, usize)> {
    let bytes = s.as_bytes();
    let (digits, radix) = match bytes.get(2) {
        Some(b'x' | b'X') => (3, 16),
        _ => (2, 10),
    };
    let mut len = digits;
    let mut code = 0u32;
    while let Some(digit) = bytes.get(len).and_then(|b| (*b as char).to_digit(radix)) {
        code = code.saturating_mul(radix).saturating_add(digit);
        len += 1;
    }
    if len == digits || bytes.get(len) != Some(&b';') {
        return None;
    }
    Some((code_point(code), len + 1))
}

/// 数字引用的码点规范化：空码点、代理区与越界值统一成 U+FFFD。
fn code_point(code: u32) -> char {
    match code {
        0 | 0xD800..=0xDFFF | 0x110000.. => '\u{FFFD}',
        _ => char::from_u32(code).unwrap_or('\u{FFFD}'),
    }
}

/// 具名实体（子集）。
fn named(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{00A0}',
        "copy" => '\u{00A9}',
        "reg" => '\u{00AE}',
        "hellip" => '\u{2026}',
        "mdash" => '\u{2014}',
        "ndash" => '\u{2013}',
        "times" => '\u{00D7}',
        "middot" => '\u{00B7}',
        "yen" => '\u{00A5}',
        "rarr" => '\u{2192}',
        "larr" => '\u{2190}',
        "uarr" => '\u{2191}',
        "darr" => '\u{2193}',
        "bull" => '\u{2022}',
        "deg" => '\u{00B0}',
        "plusmn" => '\u{00B1}',
        "frac12" => '\u{00BD}',
        "sup2" => '\u{00B2}',
        "sup3" => '\u{00B3}',
        "micro" => '\u{00B5}',
        "para" => '\u{00B6}',
        "sect" => '\u{00A7}',
        "laquo" => '\u{00AB}',
        "raquo" => '\u{00BB}',
        "ldquo" => '\u{201C}',
        "rdquo" => '\u{201D}',
        "lsquo" => '\u{2018}',
        "rsquo" => '\u{2019}',
        "euro" => '\u{20AC}',
        "pound" => '\u{00A3}',
        "cent" => '\u{00A2}',
        "trade" => '\u{2122}',
        "check" => '\u{2713}',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_named_entities() {
        assert_eq!(decode("a &amp; b"), "a & b");
        assert_eq!(decode("&lt;div&gt;"), "<div>");
        assert_eq!(decode("&quot;&apos;"), "\"'");
        assert_eq!(decode("&nbsp;"), "\u{00A0}");
        assert_eq!(decode("&copy;&reg;&trade;"), "\u{00A9}\u{00AE}\u{2122}");
        assert_eq!(decode("&hellip;&mdash;&ndash;"), "\u{2026}\u{2014}\u{2013}");
        assert_eq!(decode("&rarr;&larr;&uarr;&darr;"), "\u{2192}\u{2190}\u{2191}\u{2193}");
        assert_eq!(decode("&check;&frac12;&plusmn;"), "\u{2713}\u{00BD}\u{00B1}");
    }

    #[test]
    fn decodes_numeric_entities() {
        assert_eq!(decode("&#65;&#x41;&#x4e2d;"), "AA\u{4E2D}");
        assert_eq!(decode("&#160;"), "\u{00A0}");
        assert_eq!(decode("&#x1F600;"), "\u{1F600}");
        // 非法码点：空、代理区、越界都换成 U+FFFD
        assert_eq!(decode("&#0;&#xD800;&#x110000;"), "\u{FFFD}\u{FFFD}\u{FFFD}");
    }

    #[test]
    fn keeps_unknown_or_unterminated_references() {
        assert_eq!(decode("a & b && c"), "a & b && c");
        assert_eq!(decode("&nope;"), "&nope;");
        assert_eq!(decode("&amp"), "&amp");
        assert_eq!(decode("&#;"), "&#;");
        assert_eq!(decode("100% & more"), "100% & more");
    }
}
