//! CSS 词法分析（CSS Syntax Level 3 的实用子集）。
//!
//! 产出带行号的 token 流；值保持 token 形态，留给上层在"计算值"阶段
//! 做完 `var()` 替换后再解析，这样 `var(--x)` 这类未知类型的值不会被提前误判。

/// CSS token。
#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    /// 标识符（含 `--custom` 自定义属性名）
    Ident(String),
    /// 函数名，隐含一个未消费的左括号，例如 `var(`、`linear-gradient(`
    Function(String),
    /// `@media`、`@keyframes`
    AtKeyword(String),
    /// `#fff`、`#id`
    Hash(String),
    /// 字符串字面量（已解转义）
    Str(String),
    /// `url(...)`
    Url(String),
    Number(f32),
    Percentage(f32),
    /// 数值 + 单位，例如 `12px`、`220ms`、`1.5fr`、`45deg`
    Dimension(f32, String),
    /// 连续空白折叠为一个 token（用于后代组合子与值分隔）
    Whitespace,
    Colon,
    Semicolon,
    Comma,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Delim(char),
    Eof,
}

impl Token {
    pub fn is_whitespace(&self) -> bool {
        matches!(self, Token::Whitespace)
    }

    /// 若是标识符则返回其名字（大小写原样）。
    pub fn as_ident(&self) -> Option<&str> {
        match self {
            Token::Ident(s) => Some(s),
            _ => None,
        }
    }

    /// 标识符或函数名的名字。
    pub fn name(&self) -> Option<&str> {
        match self {
            Token::Ident(s) | Token::Function(s) => Some(s),
            _ => None,
        }
    }

    /// 忽略大小写比较标识符 / 函数名。
    pub fn is_name(&self, expected: &str) -> bool {
        self.name()
            .map(|n| n.eq_ignore_ascii_case(expected))
            .unwrap_or(false)
    }
}

/// 带行号的 token。
#[derive(Debug, Clone, PartialEq)]
pub struct Spanned {
    pub token: Token,
    pub line: u32,
}

struct Lexer<'a> {
    input: &'a str,
    src: &'a [u8],
    pos: usize,
    line: u32,
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

fn is_ident_char(b: u8) -> bool {
    is_ident_start(b) || b.is_ascii_digit() || b == b'-'
}

impl<'a> Lexer<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            input,
            src: input.as_bytes(),
            pos: 0,
            line: 1,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.src.get(self.pos + offset).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        if b == b'\n' {
            self.line += 1;
        }
        Some(b)
    }

    /// 前进一个完整字符（多字节安全）。
    fn bump_char(&mut self) -> Option<char> {
        let ch = self.input[self.pos..].chars().next()?;
        self.pos += ch.len_utf8();
        if ch == '\n' {
            self.line += 1;
        }
        Some(ch)
    }

    fn starts_ident(&self) -> bool {
        match self.peek() {
            Some(b'-') => matches!(self.peek_at(1), Some(c) if is_ident_start(c) || c == b'-' || c == b'\\'),
            Some(b'\\') => true,
            Some(b) => is_ident_start(b),
            None => false,
        }
    }

    fn starts_number(&self) -> bool {
        match self.peek() {
            Some(b'+') | Some(b'-') => match self.peek_at(1) {
                Some(c) if c.is_ascii_digit() => true,
                Some(b'.') => matches!(self.peek_at(2), Some(d) if d.is_ascii_digit()),
                _ => false,
            },
            Some(b'.') => matches!(self.peek_at(1), Some(d) if d.is_ascii_digit()),
            Some(b) => b.is_ascii_digit(),
            None => false,
        }
    }

    fn consume_ident(&mut self) -> String {
        let start = self.pos;
        while let Some(b) = self.peek() {
            if is_ident_char(b) {
                self.bump();
            } else if b == b'\\' {
                self.bump();
                self.bump();
            } else {
                break;
            }
        }
        self.input[start..self.pos].to_string()
    }

    fn consume_number_text(&mut self) -> String {
        let start = self.pos;
        if matches!(self.peek(), Some(b'+') | Some(b'-')) {
            self.bump();
        }
        while matches!(self.peek(), Some(b) if b.is_ascii_digit()) {
            self.bump();
        }
        if self.peek() == Some(b'.') && matches!(self.peek_at(1), Some(b) if b.is_ascii_digit()) {
            self.bump();
            while matches!(self.peek(), Some(b) if b.is_ascii_digit()) {
                self.bump();
            }
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            let next = self.peek_at(1);
            let exp_ok = match next {
                Some(b'+') | Some(b'-') => matches!(self.peek_at(2), Some(b) if b.is_ascii_digit()),
                Some(b) => b.is_ascii_digit(),
                None => false,
            };
            if exp_ok {
                self.bump();
                if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                    self.bump();
                }
                while matches!(self.peek(), Some(b) if b.is_ascii_digit()) {
                    self.bump();
                }
            }
        }
        self.input[start..self.pos].to_string()
    }

    fn consume_string(&mut self, quote: u8) -> String {
        let mut out = String::new();
        while let Some(b) = self.peek() {
            if b == quote {
                self.bump();
                break;
            }
            if b == b'\n' {
                // 未闭合的字符串在换行处结束（CSS 规范行为）
                break;
            }
            if b == b'\\' {
                self.bump();
                match self.peek() {
                    Some(b'\n') => {
                        self.bump();
                    }
                    Some(c) if c.is_ascii_hexdigit() => {
                        let mut code: u32 = 0;
                        let mut count = 0;
                        while count < 6 {
                            match self.peek() {
                                Some(h) if h.is_ascii_hexdigit() => {
                                    code = code * 16 + (h as char).to_digit(16).unwrap_or(0);
                                    self.bump();
                                    count += 1;
                                }
                                _ => break,
                            }
                        }
                        if let Some(ch) = char::from_u32(code) {
                            out.push(ch);
                        }
                        // 十六进制转义后可跟一个空白，需消费
                        if matches!(self.peek(), Some(b' ') | Some(b'\t')) {
                            self.bump();
                        }
                    }
                    Some(_) => {
                        if let Some(ch) = self.bump_char() {
                            out.push(ch);
                        }
                    }
                    None => break,
                }
                continue;
            }
            match self.bump_char() {
                Some(ch) => out.push(ch),
                None => break,
            }
        }
        out
    }

    fn next_token(&mut self) -> Token {
        // 跳过注释
        loop {
            if self.peek() == Some(b'/') && self.peek_at(1) == Some(b'*') {
                self.bump();
                self.bump();
                loop {
                    match self.peek() {
                        None => return Token::Eof,
                        Some(b'*') if self.peek_at(1) == Some(b'/') => {
                            self.bump();
                            self.bump();
                            break;
                        }
                        Some(_) => {
                            self.bump();
                        }
                    }
                }
                continue;
            }
            break;
        }

        let Some(b) = self.peek() else {
            return Token::Eof;
        };

        // 空白
        if matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0C) {
            while matches!(self.peek(), Some(c) if matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0C)) {
                self.bump();
            }
            return Token::Whitespace;
        }

        // 字符串
        if b == b'"' || b == b'\'' {
            self.bump();
            let s = self.consume_string(b);
            return Token::Str(s);
        }

        // 数字 / 百分比 / 维度
        if self.starts_number() {
            let text = self.consume_number_text();
            let value: f32 = text.parse().unwrap_or(0.0);
            if self.peek() == Some(b'%') {
                self.bump();
                return Token::Percentage(value);
            }
            if self.starts_ident() {
                let unit = self.consume_ident();
                return Token::Dimension(value, unit);
            }
            return Token::Number(value);
        }

        // 标识符 / 函数 / url(
        if self.starts_ident() {
            let name = self.consume_ident();
            if self.peek() == Some(b'(') {
                self.bump();
                if name.eq_ignore_ascii_case("url") {
                    // url( 允许带引号或不带引号
                    while matches!(self.peek(), Some(c) if matches!(c, b' ' | b'\t' | b'\n' | b'\r')) {
                        self.bump();
                    }
                    let raw = match self.peek() {
                        Some(q @ (b'"' | b'\'')) => {
                            self.bump();
                            self.consume_string(q)
                        }
                        _ => {
                            let start = self.pos;
                            while let Some(c) = self.peek() {
                                if c == b')' {
                                    break;
                                }
                                self.bump();
                            }
                            self.input[start..self.pos].trim().to_string()
                        }
                    };
                    while let Some(c) = self.peek() {
                        if c == b')' {
                            self.bump();
                            break;
                        }
                        self.bump();
                    }
                    return Token::Url(raw);
                }
                return Token::Function(name);
            }
            return Token::Ident(name);
        }

        match b {
            b'@' => {
                self.bump();
                if self.starts_ident() {
                    let name = self.consume_ident();
                    return Token::AtKeyword(name);
                }
                Token::Delim('@')
            }
            b'#' => {
                self.bump();
                if self.starts_ident() || matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                    let start = self.pos;
                    while matches!(self.peek(), Some(c) if is_ident_char(c)) {
                        self.bump();
                    }
                    return Token::Hash(self.input[start..self.pos].to_string());
                }
                Token::Delim('#')
            }
            b':' => {
                self.bump();
                Token::Colon
            }
            b';' => {
                self.bump();
                Token::Semicolon
            }
            b',' => {
                self.bump();
                Token::Comma
            }
            b'(' => {
                self.bump();
                Token::LParen
            }
            b')' => {
                self.bump();
                Token::RParen
            }
            b'[' => {
                self.bump();
                Token::LBracket
            }
            b']' => {
                self.bump();
                Token::RBracket
            }
            b'{' => {
                self.bump();
                Token::LBrace
            }
            b'}' => {
                self.bump();
                Token::RBrace
            }
            _ => {
                self.bump();
                Token::Delim(b as char)
            }
        }
    }
}

/// 把 CSS 源码切成带行号的 token 流（末尾带 `Eof`）。
pub fn tokenize(input: &str) -> Vec<Spanned> {
    let mut lexer = Lexer::new(input);
    let mut out = Vec::new();
    loop {
        let line = lexer.line;
        let token = lexer.next_token();
        let is_eof = token == Token::Eof;
        out.push(Spanned { token, line });
        if is_eof {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(src: &str) -> Vec<Token> {
        tokenize(src).into_iter().map(|s| s.token).collect()
    }

    #[test]
    fn basic_tokens() {
        assert_eq!(
            toks("a{b:12px}"),
            vec![
                Token::Ident("a".into()),
                Token::LBrace,
                Token::Ident("b".into()),
                Token::Colon,
                Token::Dimension(12.0, "px".into()),
                Token::RBrace,
                Token::Eof,
            ]
        );
    }

    #[test]
    fn numbers_and_units() {
        assert_eq!(
            toks(".5 -1 2e3 50% 1.5fr 220ms"),
            vec![
                Token::Number(0.5),
                Token::Whitespace,
                Token::Number(-1.0),
                Token::Whitespace,
                Token::Number(2000.0),
                Token::Whitespace,
                Token::Percentage(50.0),
                Token::Whitespace,
                Token::Dimension(1.5, "fr".into()),
                Token::Whitespace,
                Token::Dimension(220.0, "ms".into()),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn functions_and_custom_props() {
        assert_eq!(
            toks("--f-dur:var(--f-x,12px)"),
            vec![
                Token::Ident("--f-dur".into()),
                Token::Colon,
                Token::Function("var".into()),
                Token::Ident("--f-x".into()),
                Token::Comma,
                Token::Dimension(12.0, "px".into()),
                Token::RParen,
                Token::Eof,
            ]
        );
    }

    #[test]
    fn hash_and_strings() {
        assert_eq!(
            toks(r##"#f6f3f0 "•" url(a.png)"##),
            vec![
                Token::Hash("f6f3f0".into()),
                Token::Whitespace,
                Token::Str("•".into()),
                Token::Whitespace,
                Token::Url("a.png".into()),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn comments_are_skipped() {
        assert_eq!(
            toks("a/* x */b"),
            vec![
                Token::Ident("a".into()),
                Token::Ident("b".into()),
                Token::Eof
            ]
        );
    }

    #[test]
    fn at_keyword_and_pseudo() {
        assert_eq!(
            toks("@media (max-width:640px){a::before{}}"),
            vec![
                Token::AtKeyword("media".into()),
                Token::Whitespace,
                Token::LParen,
                Token::Ident("max-width".into()),
                Token::Colon,
                Token::Dimension(640.0, "px".into()),
                Token::RParen,
                Token::LBrace,
                Token::Ident("a".into()),
                Token::Colon,
                Token::Colon,
                Token::Ident("before".into()),
                Token::LBrace,
                Token::RBrace,
                Token::RBrace,
                Token::Eof,
            ]
        );
    }

    #[test]
    fn line_numbers() {
        let spanned = tokenize("a\nb\n\nc");
        let lines: Vec<u32> = spanned
            .iter()
            .filter(|s| matches!(s.token, Token::Ident(_)))
            .map(|s| s.line)
            .collect();
        assert_eq!(lines, vec![1, 2, 4]);
    }
}
