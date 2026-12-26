//! 媒体查询解析（FolioUI 只用到 max-width / prefers-reduced-motion / print）。

use crate::lexer::Token;
use crate::util::{split_commas, strip_ws, to_text};

#[derive(Debug, Clone, PartialEq)]
pub enum MediaQuery {
    /// `(max-width: Npx)`
    MaxWidth(f32),
    /// `(prefers-reduced-motion: reduce)`
    PrefersReducedMotionReduce,
    /// `print`
    Print,
    /// 其它（保留文本，匹配时视为不命中）
    Other(String),
}

/// 解析逗号分隔的媒体查询列表。
pub fn parse_media_list(tokens: &[Token]) -> Vec<MediaQuery> {
    split_commas(tokens).into_iter().map(parse_one).collect()
}

fn parse_one(tokens: &[Token]) -> MediaQuery {
    let t = strip_ws(tokens);
    if t.len() == 1 {
        if let Token::Ident(name) = &t[0] {
            if name.eq_ignore_ascii_case("print") {
                return MediaQuery::Print;
            }
            return MediaQuery::Other(name.clone());
        }
    }
    if t.first() == Some(&Token::LParen) && t.last() == Some(&Token::RParen) {
        let inner = strip_ws(&t[1..t.len() - 1]);
        if let Some(Token::Ident(feature)) = inner.first() {
            if inner.get(1) == Some(&Token::Colon) {
                let value = strip_ws(&inner[2..]);
                match feature.to_ascii_lowercase().as_str() {
                    "max-width" => {
                        if let Some(Token::Dimension(v, unit)) = value.first() {
                            if unit.eq_ignore_ascii_case("px") {
                                return MediaQuery::MaxWidth(*v);
                            }
                        }
                        if let Some(Token::Number(v)) = value.first() {
                            return MediaQuery::MaxWidth(*v);
                        }
                    }
                    "prefers-reduced-motion" => {
                        if let Some(Token::Ident(v)) = value.first() {
                            if v.eq_ignore_ascii_case("reduce") {
                                return MediaQuery::PrefersReducedMotionReduce;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    MediaQuery::Other(to_text(t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;

    fn parse(src: &str) -> Vec<MediaQuery> {
        let tokens: Vec<Token> = tokenize(src)
            .into_iter()
            .map(|s| s.token)
            .filter(|t| *t != Token::Eof)
            .collect();
        parse_media_list(&tokens)
    }

    #[test]
    fn max_width() {
        assert_eq!(parse("(max-width: 640px)"), vec![MediaQuery::MaxWidth(640.0)]);
        assert_eq!(parse("(max-width:900px)"), vec![MediaQuery::MaxWidth(900.0)]);
    }

    #[test]
    fn reduced_motion_and_print() {
        assert_eq!(
            parse("(prefers-reduced-motion: reduce)"),
            vec![MediaQuery::PrefersReducedMotionReduce]
        );
        assert_eq!(parse("print"), vec![MediaQuery::Print]);
    }

    #[test]
    fn unknown_is_preserved() {
        assert_eq!(parse("screen"), vec![MediaQuery::Other("screen".into())]);
    }
}
