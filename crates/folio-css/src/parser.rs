//! 样式表解析：规则、`@media`、`@keyframes`。
//!
//! 容错策略与浏览器一致：遇到无法解析的片段记录错误并跳过，不中断整体解析。

use crate::lexer::{tokenize, Spanned, Token};
use crate::media::{parse_media_list, MediaQuery};
use crate::selector::{parse_selector_list, Selector};
use crate::util::{split_commas, strip_ws, to_text};

/// 一条声明。`value` 保持 token 形态（已去首尾空白、未做 var 替换）。
#[derive(Debug, Clone, PartialEq)]
pub struct Declaration {
    pub property: String,
    pub value: Vec<Token>,
    pub important: bool,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub selectors: Vec<Selector>,
    pub declarations: Vec<Declaration>,
    /// 空表示无条件
    pub media: Vec<MediaQuery>,
    /// 源顺序（用于层叠）
    pub order: u32,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum KeyframeSelector {
    From,
    To,
    Percent(f32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeyframeBlock {
    pub selector: KeyframeSelector,
    pub declarations: Vec<Declaration>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Keyframes {
    pub name: String,
    pub blocks: Vec<KeyframeBlock>,
    pub line: u32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stylesheet {
    pub rules: Vec<Rule>,
    pub keyframes: Vec<Keyframes>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    pub line: u32,
    pub message: String,
}

struct Parser {
    tokens: Vec<Spanned>,
    pos: usize,
    errors: Vec<ParseError>,
    order: u32,
    sheet: Stylesheet,
}

impl Parser {
    fn peek(&self) -> &Token {
        let idx = self.pos.min(self.tokens.len().saturating_sub(1));
        &self.tokens[idx].token
    }

    fn line(&self) -> u32 {
        let idx = self.pos.min(self.tokens.len().saturating_sub(1));
        self.tokens[idx].line
    }

    fn bump(&mut self) -> Token {
        let token = self.peek().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        token
    }

    fn skip_ws_and_semis(&mut self) {
        while matches!(self.peek(), Token::Whitespace | Token::Semicolon) {
            self.bump();
        }
    }

    /// 收集 token 直到顶层满足 `is_end`。
    fn collect_until(&mut self, is_end: impl Fn(&Token) -> bool) -> Vec<Token> {
        let mut out = Vec::new();
        let mut depth = 0usize;
        loop {
            let token = self.peek();
            if matches!(token, Token::Eof) {
                break;
            }
            if depth == 0 && is_end(token) {
                break;
            }
            match token {
                Token::Function(_) | Token::LParen | Token::LBracket => {
                    depth += 1;
                    out.push(self.bump());
                }
                Token::RParen | Token::RBracket => {
                    depth = depth.saturating_sub(1);
                    out.push(self.bump());
                }
                _ => out.push(self.bump()),
            }
        }
        out
    }

    fn parse_rules(&mut self, media: &[MediaQuery], stop_at_rbrace: bool) {
        loop {
            self.skip_ws_and_semis();
            match self.peek() {
                Token::Eof => break,
                Token::RBrace if stop_at_rbrace => {
                    self.bump();
                    break;
                }
                Token::RBrace => {
                    self.bump();
                }
                Token::AtKeyword(name) => {
                    let name = name.clone();
                    self.parse_at_rule(&name, media);
                }
                _ => self.parse_qualified_rule(media),
            }
        }
    }

    fn parse_at_rule(&mut self, name: &str, media: &[MediaQuery]) {
        let line = self.line();
        self.bump();
        let prelude = self.collect_until(|t| {
            matches!(t, Token::LBrace | Token::Semicolon | Token::Eof)
        });
        if matches!(self.peek(), Token::Semicolon) {
            self.bump();
        }

        match name.to_ascii_lowercase().as_str() {
            "media" => {
                let mut combined = media.to_vec();
                combined.extend(parse_media_list(&prelude));
                if matches!(self.peek(), Token::LBrace) {
                    self.bump();
                    self.parse_rules(&combined, true);
                }
            }
            "keyframes" | "-webkit-keyframes" => {
                let kf_name = prelude.iter().find_map(|t| match t {
                    Token::Ident(s) => Some(s.clone()),
                    _ => None,
                });
                match (kf_name, self.peek()) {
                    (Some(kf_name), Token::LBrace) => {
                        self.bump();
                        let blocks = self.parse_keyframe_blocks();
                        self.sheet.keyframes.push(Keyframes {
                            name: kf_name,
                            blocks,
                            line,
                        });
                    }
                    _ => self.skip_block(),
                }
            }
            _ => self.skip_block(),
        }
    }

    fn parse_qualified_rule(&mut self, media: &[MediaQuery]) {
        let line = self.line();
        let prelude = self.collect_until(|t| matches!(t, Token::LBrace | Token::Eof));
        if !matches!(self.peek(), Token::LBrace) {
            self.errors.push(ParseError {
                line,
                message: format!("选择器后缺少 '{{'：{}", to_text(&prelude)),
            });
            return;
        }
        self.bump();
        let declarations = self.parse_declarations();
        let selectors = parse_selector_list(&prelude);
        if selectors.is_empty() {
            self.errors.push(ParseError {
                line,
                message: format!("无法解析选择器：{}", to_text(&prelude)),
            });
            return;
        }
        self.sheet.rules.push(Rule {
            selectors,
            declarations,
            media: media.to_vec(),
            order: self.order,
            line,
        });
        self.order += 1;
    }

    fn parse_declarations(&mut self) -> Vec<Declaration> {
        let mut out = Vec::new();
        loop {
            self.skip_ws_and_semis();
            match self.peek() {
                Token::RBrace => {
                    self.bump();
                    break;
                }
                Token::Eof => break,
                _ => {}
            }
            let line = self.line();
            let property = match self.peek().clone() {
                Token::Ident(name) => {
                    self.bump();
                    name
                }
                other => {
                    self.errors.push(ParseError {
                        line,
                        message: format!("声明应以属性名开头，遇到 {other:?}"),
                    });
                    self.skip_to_decl_end();
                    continue;
                }
            };
            while matches!(self.peek(), Token::Whitespace) {
                self.bump();
            }
            if !matches!(self.peek(), Token::Colon) {
                self.errors.push(ParseError {
                    line,
                    message: format!("属性 {property} 后缺少 ':'"),
                });
                self.skip_to_decl_end();
                continue;
            }
            self.bump();

            let mut value = Vec::new();
            let mut depth = 0usize;
            loop {
                match self.peek() {
                    Token::Eof => break,
                    Token::Semicolon if depth == 0 => {
                        self.bump();
                        break;
                    }
                    Token::RBrace if depth == 0 => break,
                    Token::Function(_) | Token::LParen | Token::LBracket => {
                        depth += 1;
                        value.push(self.bump());
                    }
                    Token::RParen | Token::RBracket => {
                        depth = depth.saturating_sub(1);
                        value.push(self.bump());
                    }
                    _ => value.push(self.bump()),
                }
            }
            let value = strip_ws(&value).to_vec();
            let (value, important) = split_important(value);
            out.push(Declaration {
                property,
                value,
                important,
                line,
            });
        }
        out
    }

    fn parse_keyframe_blocks(&mut self) -> Vec<KeyframeBlock> {
        let mut out = Vec::new();
        loop {
            self.skip_ws_and_semis();
            match self.peek() {
                Token::RBrace => {
                    self.bump();
                    break;
                }
                Token::Eof => break,
                _ => {}
            }
            let prelude = self.collect_until(|t| matches!(t, Token::LBrace | Token::Eof));
            if !matches!(self.peek(), Token::LBrace) {
                break;
            }
            self.bump();
            let declarations = self.parse_declarations();
            for part in split_commas(&prelude) {
                let part = strip_ws(part);
                let selector = match part.first() {
                    Some(Token::Ident(name)) if name.eq_ignore_ascii_case("from") => {
                        Some(KeyframeSelector::From)
                    }
                    Some(Token::Ident(name)) if name.eq_ignore_ascii_case("to") => {
                        Some(KeyframeSelector::To)
                    }
                    Some(Token::Percentage(p)) => Some(KeyframeSelector::Percent(*p)),
                    _ => None,
                };
                if let Some(selector) = selector {
                    out.push(KeyframeBlock {
                        selector,
                        declarations: declarations.clone(),
                    });
                }
            }
        }
        out
    }

    fn skip_to_decl_end(&mut self) {
        let mut depth = 0usize;
        loop {
            match self.peek() {
                Token::Eof => break,
                Token::Semicolon if depth == 0 => {
                    self.bump();
                    break;
                }
                Token::RBrace if depth == 0 => break,
                Token::Function(_) | Token::LParen | Token::LBracket => {
                    depth += 1;
                    self.bump();
                }
                Token::RParen | Token::RBracket => {
                    depth = depth.saturating_sub(1);
                    self.bump();
                }
                _ => {
                    self.bump();
                }
            }
        }
    }

    fn skip_block(&mut self) {
        if !matches!(self.peek(), Token::LBrace) {
            return;
        }
        let mut depth = 0usize;
        loop {
            match self.peek() {
                Token::Eof => break,
                Token::LBrace => {
                    depth += 1;
                    self.bump();
                }
                Token::RBrace => {
                    depth = depth.saturating_sub(1);
                    self.bump();
                    if depth == 0 {
                        break;
                    }
                }
                _ => {
                    self.bump();
                }
            }
        }
    }
}

fn split_important(value: Vec<Token>) -> (Vec<Token>, bool) {
    let n = value.len();
    if n >= 2 && value[n - 1].is_name("important") && value[n - 2] == Token::Delim('!') {
        let mut v = value;
        v.truncate(n - 2);
        return (strip_ws(&v).to_vec(), true);
    }
    if n >= 3
        && value[n - 1].is_name("important")
        && value[n - 2].is_whitespace()
        && value[n - 3] == Token::Delim('!')
    {
        let mut v = value;
        v.truncate(n - 3);
        return (strip_ws(&v).to_vec(), true);
    }
    (value, false)
}

/// 解析整份样式表，返回（样式表, 错误列表）。
pub fn parse_stylesheet(src: &str) -> (Stylesheet, Vec<ParseError>) {
    let tokens = tokenize(src);
    let mut parser = Parser {
        tokens,
        pos: 0,
        errors: Vec::new(),
        order: 0,
        sheet: Stylesheet::default(),
    };
    parser.parse_rules(&[], false);
    (parser.sheet, parser.errors)
}

/// 解析声明列表（`style` 属性或声明块内容，不含花括号）。
pub fn parse_declaration_list(src: &str) -> (Vec<Declaration>, Vec<ParseError>) {
    let tokens = tokenize(src);
    let mut parser = Parser {
        tokens,
        pos: 0,
        errors: Vec::new(),
        order: 0,
        sheet: Stylesheet::default(),
    };
    let declarations = parser.parse_declarations();
    (declarations, parser.errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_rule() {
        let (sheet, errors) = parse_stylesheet(".f-card { color: red; padding: 12px 14px }");
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(sheet.rules.len(), 1);
        let rule = &sheet.rules[0];
        assert_eq!(rule.selectors[0].to_css(), ".f-card");
        assert_eq!(rule.declarations.len(), 2);
        assert_eq!(rule.declarations[0].property, "color");
        assert_eq!(rule.declarations[1].property, "padding");
        assert_eq!(to_text(&rule.declarations[1].value), "12px 14px");
    }

    #[test]
    fn custom_property_and_important() {
        let (sheet, errors) = parse_stylesheet(":root { --f-dur: 220ms } a { color: red !important }");
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(sheet.rules[0].declarations[0].property, "--f-dur");
        assert_eq!(to_text(&sheet.rules[0].declarations[0].value), "220ms");
        assert!(sheet.rules[1].declarations[0].important);
        assert_eq!(to_text(&sheet.rules[1].declarations[0].value), "red");
    }

    #[test]
    fn media_and_keyframes() {
        let src = r#"
            @media (max-width: 900px) { .f-workspace { grid-template-columns: 1fr } }
            @keyframes f-spin { from { transform: rotate(0) } to { transform: rotate(360deg) } }
        "#;
        let (sheet, errors) = parse_stylesheet(src);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(sheet.rules.len(), 1);
        assert_eq!(sheet.rules[0].media, vec![MediaQuery::MaxWidth(900.0)]);
        assert_eq!(sheet.keyframes.len(), 1);
        assert_eq!(sheet.keyframes[0].name, "f-spin");
        assert_eq!(sheet.keyframes[0].blocks.len(), 2);
        assert_eq!(sheet.keyframes[0].blocks[0].selector, KeyframeSelector::From);
        assert_eq!(sheet.keyframes[0].blocks[1].selector, KeyframeSelector::To);
    }

    #[test]
    fn selector_list_and_order() {
        let (sheet, _) = parse_stylesheet("a, .b { color: red } .c { color: blue }");
        assert_eq!(sheet.rules.len(), 2);
        assert_eq!(sheet.rules[0].selectors.len(), 2);
        assert_eq!(sheet.rules[0].order, 0);
        assert_eq!(sheet.rules[1].order, 1);
    }

    #[test]
    fn nested_function_values_are_kept() {
        let (sheet, errors) =
            parse_stylesheet(".x { background: rgba(var(--f-ic-rgb), .1); transition: none !important }");
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(
            to_text(&sheet.rules[0].declarations[0].value),
            "rgba(var(--f-ic-rgb), 0.1)"
        );
        assert!(sheet.rules[0].declarations[1].important);
    }
}
