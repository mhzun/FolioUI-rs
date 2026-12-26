//! HTML 词法分析（子集）。
//!
//! 只实现能吃下原版 demo 页的那部分：标签（三种属性引号写法）、原始文本 / RCDATA、
//! 注释 / DOCTYPE / 处理指令 / CDATA 跳过。字符引用在产出文本时解码。

use crate::entities::decode;

/// 起始标签。
#[derive(Debug, PartialEq)]
pub(crate) struct StartTag {
    /// 标签名（小写）。
    pub(crate) name: String,
    /// 属性（名字小写；无值属性为空串）。
    pub(crate) attrs: Vec<(String, String)>,
    /// 是否写成 `/>`。
    pub(crate) self_closing: bool,
}

/// 词法单元。
#[derive(Debug, PartialEq)]
pub(crate) enum Token {
    /// 字符数据（已解码字符引用）。
    Text(String),
    StartTag(StartTag),
    /// 结束标签名（小写）。
    EndTag(String),
    /// 被跳过的构造：注释 / DOCTYPE / 处理指令 / CDATA。
    Skipped,
    Eof,
}

/// 逐字节扫描的词法分析器；所有切分点都落在 ASCII 分隔符上，因此切片始终落在字符边界。
pub(crate) struct Tokenizer<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Tokenizer<'a> {
    pub(crate) fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    /// 数据态下的下一个 token。
    pub(crate) fn next(&mut self) -> Token {
        if self.pos >= self.bytes.len() {
            return Token::Eof;
        }
        let start = self.pos;
        if self.peek() == Some(b'<') {
            if let Some(token) = self.markup() {
                return token;
            }
            // 不是标签：`<` 当作普通字符
            self.pos += 1;
        }
        while let Some(b) = self.peek() {
            if b == b'<' {
                break;
            }
            self.pos += 1;
        }
        Token::Text(decode(&self.src[start..self.pos]))
    }

    /// 消费原始文本 / RCDATA 内容，直到对应的结束标签（结束标签本身一并消费）。
    ///
    /// `decode_entities` 为真时按 RCDATA 解码字符引用；未闭合时内容取到末尾。
    pub(crate) fn raw_text(&mut self, tag: &str, decode_entities: bool) -> String {
        let needle = format!("</{tag}");
        let start = self.pos;
        let mut search = self.pos;
        let end = loop {
            let Some(offset) = self.src[search..].find('<') else {
                self.pos = self.src.len();
                break self.src.len();
            };
            let at = search + offset;
            let closes = matches!(
                self.bytes.get(at + needle.len()),
                Some(b) if is_space(*b) || *b == b'/' || *b == b'>'
            );
            if closes && self.matches_ignore_case(at, &needle) {
                self.pos = at;
                self.skip_to_gt(true);
                break at;
            }
            search = at + 1;
        };
        let raw = &self.src[start..end];
        if decode_entities {
            decode(raw)
        } else {
            raw.to_string()
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.pos + offset).copied()
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b) if is_space(b)) {
            self.pos += 1;
        }
    }

    fn matches_ignore_case(&self, at: usize, needle: &str) -> bool {
        self.bytes
            .get(at..at + needle.len())
            .is_some_and(|slice| slice.eq_ignore_ascii_case(needle.as_bytes()))
    }

    /// 解析 `<` 开头的构造；不是标签时返回 `None`（`<` 留给调用方当字符数据）。
    fn markup(&mut self) -> Option<Token> {
        match self.peek_at(1) {
            Some(b'!') => {
                if self.starts_with_at(self.pos + 2, "--") {
                    self.skip_comment();
                } else if self.starts_with_at(self.pos + 2, "[CDATA[") {
                    self.skip_cdata();
                } else {
                    // DOCTYPE 的公开 / 系统标识符可能带引号，引号内的 `>` 不结束声明
                    let doctype = self.matches_ignore_case(self.pos + 2, "doctype");
                    self.skip_to_gt(doctype);
                }
                Some(Token::Skipped)
            }
            Some(b'?') => {
                self.skip_to_gt(false);
                Some(Token::Skipped)
            }
            Some(b'/') if matches!(self.peek_at(2), Some(b) if b.is_ascii_alphabetic()) => {
                Some(self.end_tag())
            }
            Some(b'/') => {
                // `</` 后面不是字母：按 bogus comment 跳过
                self.skip_to_gt(false);
                Some(Token::Skipped)
            }
            Some(b) if b.is_ascii_alphabetic() => Some(self.start_tag()),
            _ => None,
        }
    }

    fn starts_with_at(&self, at: usize, needle: &str) -> bool {
        self.src
            .get(at..)
            .is_some_and(|rest| rest.starts_with(needle))
    }

    fn skip_comment(&mut self) {
        // 从 `--` 开始找 `-->`，兼容 `<!-->` 与 `<!--->`
        let start = self.pos + 2;
        self.pos = match self.src[start..].find("-->") {
            Some(offset) => start + offset + 3,
            None => self.src.len(),
        };
    }

    fn skip_cdata(&mut self) {
        let start = self.pos + "<![CDATA[".len();
        self.pos = match self.src[start..].find("]]>") {
            Some(offset) => start + offset + 3,
            None => self.src.len(),
        };
    }

    /// 前进到 `>` 之后；`quote_aware` 为真时引号内的 `>` 不算结束。
    fn skip_to_gt(&mut self, quote_aware: bool) {
        let mut quote = None;
        while let Some(b) = self.peek() {
            self.pos += 1;
            if let Some(open) = quote {
                if b == open {
                    quote = None;
                }
                continue;
            }
            match b {
                b'"' | b'\'' if quote_aware => quote = Some(b),
                b'>' => return,
                _ => {}
            }
        }
    }

    fn start_tag(&mut self) -> Token {
        self.pos += 1;
        let name = self.tag_name();
        let mut attrs = Vec::new();
        let mut self_closing = false;
        loop {
            self.skip_whitespace();
            match self.peek() {
                None => break,
                Some(b'>') => {
                    self.pos += 1;
                    break;
                }
                Some(b'/') if self.peek_at(1) == Some(b'>') => {
                    self.pos += 2;
                    self_closing = true;
                    break;
                }
                Some(b'/') => self.pos += 1,
                Some(_) => attrs.push(self.attribute()),
            }
        }
        Token::StartTag(StartTag {
            name,
            attrs,
            self_closing,
        })
    }

    fn end_tag(&mut self) -> Token {
        self.pos += 2;
        let name = self.tag_name();
        // 结束标签上的属性被忽略
        self.skip_to_gt(true);
        Token::EndTag(name)
    }

    fn tag_name(&mut self) -> String {
        let start = self.pos;
        while let Some(b) = self.peek() {
            if is_space(b) || b == b'/' || b == b'>' {
                break;
            }
            self.pos += 1;
        }
        self.src[start..self.pos].to_ascii_lowercase()
    }

    fn attribute(&mut self) -> (String, String) {
        let start = self.pos;
        while let Some(b) = self.peek() {
            if is_space(b) || matches!(b, b'=' | b'/' | b'>') {
                break;
            }
            self.pos += 1;
        }
        let name = self.src[start..self.pos].to_ascii_lowercase();
        let after_name = self.pos;
        self.skip_whitespace();
        if self.peek() == Some(b'=') {
            self.pos += 1;
            self.skip_whitespace();
            (name, self.attribute_value())
        } else {
            self.pos = after_name;
            (name, String::new())
        }
    }

    fn attribute_value(&mut self) -> String {
        match self.peek() {
            Some(quote @ (b'"' | b'\'')) => {
                self.pos += 1;
                let start = self.pos;
                while let Some(b) = self.peek() {
                    if b == quote {
                        break;
                    }
                    self.pos += 1;
                }
                let raw = &self.src[start..self.pos];
                if self.peek() == Some(quote) {
                    self.pos += 1;
                }
                decode(raw)
            }
            _ => {
                let start = self.pos;
                while let Some(b) = self.peek() {
                    if is_space(b) || b == b'>' {
                        break;
                    }
                    self.pos += 1;
                }
                decode(&self.src[start..self.pos])
            }
        }
    }
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0C)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(src: &str) -> Vec<Token> {
        let mut tokenizer = Tokenizer::new(src);
        let mut out = Vec::new();
        loop {
            let token = tokenizer.next();
            if token == Token::Eof {
                break;
            }
            out.push(token);
        }
        out
    }

    #[test]
    fn start_tag_with_three_quote_styles() {
        let toks = tokens("<A HREF=\"x\" title='y' data-z=w checked>");
        let [Token::StartTag(tag)] = toks.as_slice() else {
            panic!("应只有一个起始标签：{toks:?}");
        };
        assert_eq!(tag.name, "a");
        assert_eq!(
            tag.attrs,
            vec![
                ("href".to_string(), "x".to_string()),
                ("title".to_string(), "y".to_string()),
                ("data-z".to_string(), "w".to_string()),
                ("checked".to_string(), String::new()),
            ]
        );
        assert!(!tag.self_closing);
    }

    #[test]
    fn gt_inside_quotes_does_not_end_tag() {
        let toks = tokens("<div data-html=\"<b>x</b>\" data-y='a>b'>t</div>");
        let [Token::StartTag(tag), Token::Text(text), Token::EndTag(end)] = toks.as_slice() else {
            panic!("标签被引号内的 `>` 截断：{toks:?}");
        };
        assert_eq!(tag.attrs[0].1, "<b>x</b>");
        assert_eq!(tag.attrs[1].1, "a>b");
        assert_eq!(text, "t");
        assert_eq!(end, "div");
    }

    #[test]
    fn self_closing_and_end_tags() {
        let toks = tokens("<circle r=\"1\"/></svg >");
        let [Token::StartTag(tag), Token::EndTag(end)] = toks.as_slice() else {
            panic!("{toks:?}");
        };
        assert_eq!(tag.name, "circle");
        assert!(tag.self_closing);
        assert_eq!(end, "svg");
    }

    #[test]
    fn skips_comments_doctype_pi_and_cdata() {
        let toks = tokens("<!DOCTYPE html><!-- a -- b --><?php x ?><![CDATA[<p>]]>text");
        assert_eq!(
            toks,
            vec![
                Token::Skipped,
                Token::Skipped,
                Token::Skipped,
                Token::Skipped,
                Token::Text("text".to_string()),
            ]
        );
    }

    #[test]
    fn lone_lt_is_text() {
        assert_eq!(
            tokens("a < b <<c>"),
            vec![
                Token::Text("a ".to_string()),
                Token::Text("< b ".to_string()),
                Token::Text("<".to_string()),
                Token::StartTag(StartTag {
                    name: "c".to_string(),
                    attrs: Vec::new(),
                    self_closing: false,
                }),
            ]
        );
    }

    #[test]
    fn text_decodes_character_references() {
        assert_eq!(
            tokens("<p>a &amp; b &#65;</p>"),
            vec![
                Token::StartTag(StartTag {
                    name: "p".to_string(),
                    attrs: Vec::new(),
                    self_closing: false,
                }),
                Token::Text("a & b A".to_string()),
                Token::EndTag("p".to_string()),
            ]
        );
    }

    #[test]
    fn raw_text_stops_at_matching_end_tag() {
        let mut tokenizer = Tokenizer::new("if (a < b) {}\n</SCRIPT >tail");
        assert_eq!(tokenizer.raw_text("script", false), "if (a < b) {}\n");
        assert_eq!(tokenizer.next(), Token::Text("tail".to_string()));
    }

    #[test]
    fn rcdata_decodes_and_unterminated_text_runs_to_end() {
        let mut tokenizer = Tokenizer::new("&lt;b&gt; &amp;</textarea>");
        assert_eq!(tokenizer.raw_text("textarea", true), "<b> &");
        let mut tokenizer = Tokenizer::new("x &amp; y");
        assert_eq!(tokenizer.raw_text("style", true), "x & y");
    }
}
