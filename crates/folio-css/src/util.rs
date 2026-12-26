//! token 流的通用工具：切分、函数区间、文本还原。

use crate::lexer::Token;

/// 去掉首尾空白 token。
pub fn strip_ws(tokens: &[Token]) -> &[Token] {
    let mut start = 0;
    let mut end = tokens.len();
    while start < end && tokens[start].is_whitespace() {
        start += 1;
    }
    while end > start && tokens[end - 1].is_whitespace() {
        end -= 1;
    }
    &tokens[start..end]
}

/// 找到函数参数区间。
///
/// `tokens[i]` 必须是 [`Token::Function`]，返回（参数 token 切片，闭合括号之后的下标）。
pub fn function_inner(tokens: &[Token], i: usize) -> Option<(&[Token], usize)> {
    if !matches!(tokens.get(i), Some(Token::Function(_))) {
        return None;
    }
    let mut depth = 1usize;
    let mut j = i + 1;
    while j < tokens.len() {
        match &tokens[j] {
            Token::Function(_) | Token::LParen => depth += 1,
            Token::RParen => {
                depth -= 1;
                if depth == 0 {
                    return Some((&tokens[i + 1..j], j + 1));
                }
            }
            Token::Eof => return None,
            _ => {}
        }
        j += 1;
    }
    None
}

fn split_by(tokens: &[Token], is_sep: impl Fn(&Token) -> bool) -> Vec<&[Token]> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, t) in tokens.iter().enumerate() {
        match t {
            Token::Function(_) | Token::LParen | Token::LBracket => depth += 1,
            Token::RParen | Token::RBracket => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth == 0 && is_sep(t) {
            out.push(&tokens[start..idx]);
            start = idx + 1;
        }
    }
    out.push(&tokens[start..]);
    out.into_iter().filter(|s| !s.is_empty()).collect()
}

/// 按顶层逗号切分。
pub fn split_commas(tokens: &[Token]) -> Vec<&[Token]> {
    split_by(tokens, |t| matches!(t, Token::Comma))
}

/// 按顶层空白切分（函数 / 括号内部不切）。
pub fn split_whitespace(tokens: &[Token]) -> Vec<&[Token]> {
    split_by(tokens, |t| matches!(t, Token::Whitespace))
}

/// 第一个顶层逗号的下标。
pub fn first_top_level_comma(tokens: &[Token]) -> Option<usize> {
    let mut depth = 0usize;
    for (idx, t) in tokens.iter().enumerate() {
        match t {
            Token::Function(_) | Token::LParen | Token::LBracket => depth += 1,
            Token::RParen | Token::RBracket => depth = depth.saturating_sub(1),
            Token::Comma if depth == 0 => return Some(idx),
            _ => {}
        }
    }
    None
}

/// 把 token 流还原成可读文本（用于诊断、漂移检查与日志）。
pub fn to_text(tokens: &[Token]) -> String {
    let mut out = String::new();
    for t in tokens {
        match t {
            Token::Ident(s) => out.push_str(s),
            Token::Function(s) => {
                out.push_str(s);
                out.push('(');
            }
            Token::AtKeyword(s) => {
                out.push('@');
                out.push_str(s);
            }
            Token::Hash(s) => {
                out.push('#');
                out.push_str(s);
            }
            Token::Str(s) => {
                out.push('"');
                out.push_str(s);
                out.push('"');
            }
            Token::Url(s) => {
                out.push_str("url(");
                out.push_str(s);
                out.push(')');
            }
            Token::Number(v) => out.push_str(&format_number(*v)),
            Token::Percentage(v) => {
                out.push_str(&format_number(*v));
                out.push('%');
            }
            Token::Dimension(v, unit) => {
                out.push_str(&format_number(*v));
                out.push_str(unit);
            }
            Token::Whitespace => out.push(' '),
            Token::Colon => out.push(':'),
            Token::Semicolon => out.push(';'),
            Token::Comma => out.push(','),
            Token::LParen => out.push('('),
            Token::RParen => out.push(')'),
            Token::LBracket => out.push('['),
            Token::RBracket => out.push(']'),
            Token::LBrace => out.push('{'),
            Token::RBrace => out.push('}'),
            Token::Delim(c) => out.push(*c),
            Token::Eof => {}
        }
    }
    out
}

fn format_number(v: f32) -> String {
    if v.fract() == 0.0 && v.abs() < 1e9 {
        format!("{}", v as i64)
    } else {
        let s = format!("{}", v);
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;

    fn toks(src: &str) -> Vec<Token> {
        tokenize(src)
            .into_iter()
            .map(|s| s.token)
            .filter(|t| *t != Token::Eof)
            .collect()
    }

    #[test]
    fn splits() {
        let t = toks("1px 2px, rgba(1, 2, 3, .5)");
        let ws = split_whitespace(&t);
        assert_eq!(ws.len(), 3);
        assert_eq!(to_text(ws[0]), "1px");
        assert_eq!(to_text(ws[1]), "2px,");
        assert_eq!(to_text(ws[2]), "rgba(1, 2, 3, 0.5)");
        let cs = split_commas(&t);
        assert_eq!(cs.len(), 2);
        assert_eq!(to_text(strip_ws(cs[0])), "1px 2px");
        assert_eq!(to_text(strip_ws(cs[1])), "rgba(1, 2, 3, 0.5)");
    }

    #[test]
    fn function_range() {
        let t = toks("var(--a, var(--b, 1px)) x");
        let (inner, next) = function_inner(&t, 0).unwrap();
        assert_eq!(to_text(inner), "--a, var(--b, 1px)");
        assert_eq!(next, 11);
        assert_eq!(to_text(&t[next..]), " x");
    }

    #[test]
    fn first_comma() {
        let t = toks("a, b");
        assert_eq!(first_top_level_comma(&t), Some(1));
        let t2 = toks("f(1, 2)");
        assert_eq!(first_top_level_comma(&t2), None);
    }
}
