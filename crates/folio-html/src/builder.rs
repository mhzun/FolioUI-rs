//! 树构建：把 token 流变成 [`folio_style::Tree`]。
//!
//! 插入模式只保留主干（before html / before head / in head / after head / in body /
//! after body / after after body），足以复刻浏览器对 demo 页的 DOM 形状。
//! 相邻字符数据合并进同一个文本节点（与浏览器"插入字符"的合并规则一致），
//! 而注释这类被跳过的构造会打断合并——浏览器在那里会插入注释节点。

use crate::tokenizer::{StartTag, Token, Tokenizer};
use folio_style::{NodeId, Tree};
use std::borrow::Cow;

/// 解析 HTML 文本，返回节点树（根是 `html` 元素）。
pub fn parse(html: &str) -> Tree {
    let source = preprocess(html);
    let mut tokenizer = Tokenizer::new(source.as_ref());
    let mut builder = Builder::new();
    loop {
        match tokenizer.next() {
            Token::Eof => break,
            Token::Text(text) => builder.on_text(&text),
            Token::Skipped => builder.on_skipped(),
            Token::EndTag(name) => builder.on_end_tag(&name),
            Token::StartTag(tag) => {
                if let Some(kind) = builder.on_start_tag(&tag) {
                    let text = tokenizer.raw_text(&tag.name, kind == RawText::Rcdata);
                    builder.on_raw_text(&text);
                    builder.close_raw_text(&tag.name);
                }
            }
        }
    }
    builder.finish();
    builder.tree
}

/// 输入流预处理：去掉开头的 BOM，CRLF / CR 统一成 LF（与 HTML 规范一致）。
fn preprocess(html: &str) -> Cow<'_, str> {
    let source = html.strip_prefix('\u{FEFF}').unwrap_or(html);
    if !source.contains('\r') {
        return Cow::Borrowed(source);
    }
    Cow::Owned(source.replace("\r\n", "\n").replace('\r', "\n"))
}

/// 原始文本元素的内容模式。
#[derive(Clone, Copy, PartialEq, Eq)]
enum RawText {
    /// `script` / `style`：内容不解码字符引用。
    Raw,
    /// `textarea` / `title`：内容解码字符引用。
    Rcdata,
}

/// 插入模式（只保留主干）。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    BeforeHtml,
    BeforeHead,
    InHead,
    AfterHead,
    InBody,
    AfterBody,
    AfterAfterBody,
}

/// 关闭元素时使用的作用域。
#[derive(Clone, Copy)]
enum Scope {
    /// 通用作用域。
    General,
    /// 表格作用域（表格相关标签用）。
    Table,
    /// 列表项作用域（`li` 用）。
    ListItem,
    /// 按钮作用域（`p` 用：通用作用域再加 `button`）。
    Button,
}

impl Scope {
    fn is_boundary(self, tag: &str) -> bool {
        match self {
            Scope::General => matches!(
                tag,
                "applet"
                    | "caption"
                    | "html"
                    | "table"
                    | "td"
                    | "th"
                    | "marquee"
                    | "object"
                    | "template"
            ),
            Scope::Button => matches!(
                tag,
                "applet"
                    | "caption"
                    | "html"
                    | "table"
                    | "td"
                    | "th"
                    | "marquee"
                    | "object"
                    | "template"
                    | "button"
            ),
            Scope::Table => matches!(tag, "html" | "table" | "template"),
            Scope::ListItem => matches!(
                tag,
                "applet"
                    | "caption"
                    | "html"
                    | "table"
                    | "td"
                    | "th"
                    | "marquee"
                    | "object"
                    | "template"
                    | "ol"
                    | "ul"
            ),
        }
    }
}

struct Builder {
    tree: Tree,
    /// 打开的元素栈（栈底是 `html`）。
    stack: Vec<NodeId>,
    mode: Mode,
    html: Option<NodeId>,
    head: Option<NodeId>,
    body: Option<NodeId>,
    /// 上一个插入点是否仍是文本节点（决定相邻字符数据是否合并）。
    merge_text: bool,
}

impl Builder {
    fn new() -> Self {
        Self {
            tree: Tree::new(),
            stack: Vec::new(),
            mode: Mode::BeforeHtml,
            html: None,
            head: None,
            body: None,
            merge_text: false,
        }
    }

    fn on_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        match self.mode {
            Mode::BeforeHtml | Mode::BeforeHead => {
                // 纯空白在 html / head 之前被丢弃
                if !is_whitespace(text) {
                    self.enter_body();
                    self.push_text(text);
                }
            }
            Mode::InHead => self.push_text(text),
            Mode::AfterHead => {
                if is_whitespace(text) {
                    // head 与 body 之间的空白挂在 html 下
                    self.push_text(text);
                } else {
                    self.open_body(None);
                    self.mode = Mode::InBody;
                    self.push_text(text);
                }
            }
            Mode::InBody => self.push_text(text),
            Mode::AfterBody | Mode::AfterAfterBody => {
                if !is_whitespace(text) {
                    self.mode = Mode::InBody;
                }
                self.push_text(text);
            }
        }
    }

    fn on_skipped(&mut self) {
        // 浏览器会在这些位置插入注释 / DOCTYPE 节点，文本节点不能跨越它们合并
        self.merge_text = false;
    }

    fn on_raw_text(&mut self, text: &str) {
        self.push_text(text);
    }

    fn on_start_tag(&mut self, tag: &StartTag) -> Option<RawText> {
        let name = tag.name.as_str();
        match self.mode {
            Mode::BeforeHtml => {
                self.open_html(if name == "html" { Some(&tag.attrs) } else { None });
                self.mode = Mode::BeforeHead;
                if name == "html" {
                    None
                } else {
                    self.on_start_tag(tag)
                }
            }
            Mode::BeforeHead => {
                if name == "head" {
                    let id = self.open_head(Some(&tag.attrs));
                    self.stack.push(id);
                    self.mode = Mode::InHead;
                    return None;
                }
                self.open_head(None);
                self.mode = Mode::AfterHead;
                self.on_start_tag(tag)
            }
            Mode::InHead => {
                if name == "head" {
                    return None;
                }
                if let Some(kind) = raw_text_kind(name) {
                    let id = self.insert_element(name, &tag.attrs);
                    self.stack.push(id);
                    return Some(kind);
                }
                if is_head_void(name) {
                    self.insert_element(name, &tag.attrs);
                    return None;
                }
                self.pop_to("head");
                self.mode = Mode::AfterHead;
                self.on_start_tag(tag)
            }
            Mode::AfterHead => {
                if name == "body" {
                    self.open_body(Some(&tag.attrs));
                    self.mode = Mode::InBody;
                    return None;
                }
                if name == "html" {
                    // 重复的 <html> 只合并属性，不会逼出隐式 body
                    return None;
                }
                self.open_body(None);
                self.mode = Mode::InBody;
                self.on_start_tag(tag)
            }
            Mode::InBody => self.start_in_body(tag),
            Mode::AfterBody | Mode::AfterAfterBody => {
                self.mode = Mode::InBody;
                self.start_in_body(tag)
            }
        }
    }

    fn on_end_tag(&mut self, name: &str) {
        match self.mode {
            Mode::InBody => self.close_in_body(name),
            Mode::AfterBody | Mode::AfterAfterBody => {
                if name == "html" {
                    self.mode = Mode::AfterAfterBody;
                } else {
                    self.mode = Mode::InBody;
                    self.close_in_body(name);
                }
            }
            Mode::InHead => {
                self.pop_to("head");
                self.mode = Mode::AfterHead;
                if name != "head" {
                    self.on_end_tag(name);
                }
            }
            Mode::BeforeHtml | Mode::BeforeHead | Mode::AfterHead => {
                self.enter_body();
                self.on_end_tag(name);
            }
        }
    }

    /// 补齐 html / head / body 三件套并进入 body。
    fn enter_body(&mut self) {
        if self.html.is_none() {
            self.open_html(None);
        }
        if self.head.is_none() {
            self.open_head(None);
        }
        if self.body.is_none() {
            // 文档在 head 里结束时（EOF），先把 head 弹出
            self.pop_to("head");
            self.open_body(None);
        }
        self.mode = Mode::InBody;
    }

    fn open_html(&mut self, attrs: Option<&[(String, String)]>) -> NodeId {
        let id = self.tree.element("html");
        if let Some(attrs) = attrs {
            apply_attrs(&mut self.tree, id, attrs);
        }
        self.tree.set_root(id);
        self.stack.push(id);
        self.html = Some(id);
        id
    }

    fn open_head(&mut self, attrs: Option<&[(String, String)]>) -> NodeId {
        let id = self.tree.element("head");
        if let Some(attrs) = attrs {
            apply_attrs(&mut self.tree, id, attrs);
        }
        let html = self.html.expect("head 之前必须有 html");
        self.tree.append(html, id);
        self.head = Some(id);
        id
    }

    fn open_body(&mut self, attrs: Option<&[(String, String)]>) -> NodeId {
        let id = self.tree.element("body");
        if let Some(attrs) = attrs {
            apply_attrs(&mut self.tree, id, attrs);
        }
        let html = self.html.expect("body 之前必须有 html");
        self.tree.append(html, id);
        self.stack.push(id);
        self.body = Some(id);
        id
    }

    /// 在当前插入点写入字符数据；上一个节点仍是文本时合并进去。
    fn push_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let Some(parent) = self.stack.last().copied() else {
            return;
        };
        if self.merge_text {
            if let Some(&last) = self.tree.children(parent).last() {
                if !self.tree.is_element(last) {
                    self.tree.node_mut(last).text.push_str(text);
                    return;
                }
            }
        }
        let id = self.tree.text(text);
        self.tree.append(parent, id);
        self.merge_text = true;
    }

    fn insert_element(&mut self, name: &str, attrs: &[(String, String)]) -> NodeId {
        let id = self.tree.element(name);
        let parent = *self.stack.last().expect("插入元素时栈不能为空");
        self.tree.append(parent, id);
        apply_attrs(&mut self.tree, id, attrs);
        id
    }

    /// 弹出到（含）最近的同名元素；找不到则不动。
    fn pop_to(&mut self, tag: &str) -> bool {
        let Some(index) = self.stack.iter().rposition(|&id| self.tree.node(id).tag == tag) else {
            return false;
        };
        self.stack.truncate(index);
        true
    }

    /// 在作用域内关闭最近的同名元素（连同未闭合的后代）；不在作用域内则忽略。
    fn close_open(&mut self, tag: &str, scope: Scope) -> bool {
        let Some(index) = self.stack.iter().rposition(|&id| self.tree.node(id).tag == tag) else {
            return false;
        };
        let blocked = self.stack[index + 1..]
            .iter()
            .any(|&id| scope.is_boundary(&self.tree.node(id).tag));
        if blocked {
            return false;
        }
        self.stack.truncate(index);
        true
    }

    /// 通用结束标签：从栈顶向下找同名元素，遇到特殊元素就放弃。
    fn close_generic(&mut self, tag: &str) {
        let mut index = self.stack.len();
        while index > 0 {
            let current = self.tree.node(self.stack[index - 1]).tag.as_str();
            if current == tag {
                self.stack.truncate(index - 1);
                return;
            }
            if is_special(current) {
                return;
            }
            index -= 1;
        }
    }

    fn close_raw_text(&mut self, name: &str) {
        self.pop_to(name);
    }

    fn close_in_body(&mut self, name: &str) {
        match name {
            "body" => self.mode = Mode::AfterBody,
            "html" => self.mode = Mode::AfterAfterBody,
            "table" | "caption" | "colgroup" | "tbody" | "tfoot" | "thead" | "tr" | "td"
            | "th" => {
                self.close_open(name, Scope::Table);
            }
            "li" => {
                self.close_open(name, Scope::ListItem);
            }
            "p" => {
                // 规范：按钮作用域里没有 <p> 时遇到 </p> 是解析错误，但仍要插入一个空 <p>。
                if !self.close_open(name, Scope::Button) {
                    self.insert_element("p", &[]);
                }
            }
            _ if is_structural_end(name) => {
                self.close_open(name, Scope::General);
            }
            _ => self.close_generic(name),
        }
    }

    fn start_in_body(&mut self, tag: &StartTag) -> Option<RawText> {
        let name = tag.name.as_str();
        if matches!(name, "html" | "head" | "body") {
            return None;
        }
        self.auto_close(name);
        let id = self.insert_element(name, &tag.attrs);
        if is_void(name) {
            return None;
        }
        // 只有外来内容（svg / math）里的 `/>` 才被当作自闭合
        if tag.self_closing && self.in_foreign() {
            return None;
        }
        self.stack.push(id);
        raw_text_kind(name)
    }

    /// 起始标签触发的隐式闭合。
    fn auto_close(&mut self, name: &str) {
        if closes_paragraph(name) {
            self.close_open("p", Scope::Button);
        }
        match name {
            "li" => {
                self.close_open("li", Scope::ListItem);
            }
            "dt" | "dd" => {
                self.close_open("dt", Scope::General);
                self.close_open("dd", Scope::General);
            }
            "option" => {
                self.close_open("option", Scope::General);
            }
            "optgroup" => {
                self.close_open("option", Scope::General);
                self.close_open("optgroup", Scope::General);
            }
            "td" | "th" => {
                self.close_open("td", Scope::Table);
                self.close_open("th", Scope::Table);
            }
            "tr" => {
                self.close_open("td", Scope::Table);
                self.close_open("th", Scope::Table);
                self.close_open("tr", Scope::Table);
            }
            "thead" | "tbody" | "tfoot" => {
                self.close_open("td", Scope::Table);
                self.close_open("th", Scope::Table);
                self.close_open("tr", Scope::Table);
                self.close_open("thead", Scope::Table);
                self.close_open("tbody", Scope::Table);
                self.close_open("tfoot", Scope::Table);
            }
            _ => {}
        }
    }

    /// 当前插入点是否位于 svg / math 子树内。
    fn in_foreign(&self) -> bool {
        self.stack
            .iter()
            .any(|&id| matches!(self.tree.node(id).tag.as_str(), "svg" | "math"))
    }

    /// 文档结束：补齐三件套（空文档也要有 html / head / body）。
    fn finish(&mut self) {
        self.enter_body();
    }
}

/// 把属性写进节点：`class` / `id` / `style` 走专用字段，其余进 `attrs`。
fn apply_attrs(tree: &mut Tree, id: NodeId, attrs: &[(String, String)]) {
    for (name, value) in attrs {
        match name.as_str() {
            "class" => {
                let classes = split_classes(value);
                tree.classes(id, &classes);
            }
            "id" => tree.node_mut(id).id = Some(value.clone()),
            "style" => {
                tree.set_style(id, value);
            }
            _ => {
                tree.set_attr(id, name, value);
                // 伪类读的是 state 而不是属性
                match name.as_str() {
                    "checked" => tree.node_mut(id).state.checked = true,
                    "disabled" => tree.node_mut(id).state.disabled = true,
                    _ => {}
                }
            }
        }
    }
}

/// 按 ASCII 空白切分类名（与 HTML 规范一致，`&nbsp;` 不算分隔符）。
fn split_classes(value: &str) -> Vec<&str> {
    value
        .split([' ', '\t', '\n', '\r', '\u{0C}'])
        .filter(|class| !class.is_empty())
        .collect()
}

fn is_whitespace(text: &str) -> bool {
    text.chars()
        .all(|c| matches!(c, ' ' | '\t' | '\n' | '\u{0C}'))
}

fn raw_text_kind(name: &str) -> Option<RawText> {
    match name {
        "script" | "style" => Some(RawText::Raw),
        "textarea" | "title" => Some(RawText::Rcdata),
        _ => None,
    }
}

/// 空元素：不产生子节点，也不等待结束标签。
fn is_void(name: &str) -> bool {
    matches!(
        name,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

/// head 里的空元素：插入后立即弹出。
fn is_head_void(name: &str) -> bool {
    matches!(name, "base" | "basefont" | "bgsound" | "link" | "meta")
}

/// 会隐式闭合 `<p>` 的起始标签（块级元素 + `li` / `dd` / `dt`）。
fn closes_paragraph(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "details"
            | "div"
            | "dl"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hgroup"
            | "hr"
            | "main"
            | "menu"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "table"
            | "ul"
            | "li"
            | "dd"
            | "dt"
    )
}

/// 有专门结束标签规则（按作用域关闭）的元素。
fn is_structural_end(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "button"
            | "dd"
            | "details"
            | "div"
            | "dl"
            | "dt"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hgroup"
            | "main"
            | "menu"
            | "nav"
            | "ol"
            | "optgroup"
            | "option"
            | "p"
            | "pre"
            | "section"
            | "select"
            | "summary"
            | "ul"
    )
}

/// HTML 规范里的"特殊元素"：通用结束标签向下查找时遇到就放弃。
fn is_special(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "applet"
            | "area"
            | "article"
            | "aside"
            | "base"
            | "basefont"
            | "bgsound"
            | "blockquote"
            | "body"
            | "br"
            | "button"
            | "caption"
            | "center"
            | "col"
            | "colgroup"
            | "dd"
            | "details"
            | "dir"
            | "div"
            | "dl"
            | "dt"
            | "embed"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "frame"
            | "frameset"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "head"
            | "header"
            | "hgroup"
            | "hr"
            | "html"
            | "iframe"
            | "img"
            | "input"
            | "keygen"
            | "li"
            | "link"
            | "listing"
            | "main"
            | "marquee"
            | "menu"
            | "meta"
            | "nav"
            | "noembed"
            | "noframes"
            | "noscript"
            | "object"
            | "ol"
            | "p"
            | "param"
            | "plaintext"
            | "pre"
            | "script"
            | "section"
            | "select"
            | "source"
            | "style"
            | "summary"
            | "table"
            | "tbody"
            | "td"
            | "template"
            | "textarea"
            | "tfoot"
            | "th"
            | "thead"
            | "title"
            | "tr"
            | "track"
            | "ul"
            | "wbr"
            | "xmp"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 元素子节点的标签名。
    fn tags(tree: &Tree, id: NodeId) -> Vec<String> {
        tree.element_children(id)
            .map(|child| tree.node(child).tag.clone())
            .collect()
    }

    /// `body` 元素。
    fn body(tree: &Tree) -> NodeId {
        let root = tree.root().expect("必须有根");
        tree.element_children(root).nth(1).expect("body")
    }

    /// `body` 的第 `index` 个元素子节点。
    fn body_child(tree: &Tree, index: usize) -> NodeId {
        tree.element_children(body(tree))
            .nth(index)
            .expect("body 的元素子节点")
    }

    /// 第一个文本子节点的内容。
    fn text_of(tree: &Tree, id: NodeId) -> String {
        let child = *tree.children(id).first().expect("文本子节点");
        assert!(!tree.is_element(child), "第一个子节点应是文本");
        tree.node(child).text.clone()
    }

    #[test]
    fn void_elements_do_not_nest() {
        let tree = parse("<div><img src=\"a.png\"><br><input type=\"text\"><hr></div>");
        let div = body_child(&tree, 0);
        assert_eq!(tags(&tree, div), vec!["img", "br", "input", "hr"]);
        for child in tree.element_children(div) {
            assert!(tree.children(child).is_empty());
        }
    }

    #[test]
    fn raw_text_and_rcdata_elements() {
        let tree = parse(concat!(
            "<div>",
            "<script>if (a < b && c) { d(\"</p>\") }</script>",
            "<style>a > b { color: red }</style>",
            "<textarea>&amp; &lt;x&gt;</textarea>",
            "<title>t&amp;t</title>",
            "</div>",
        ));
        let div = body_child(&tree, 0);
        let children: Vec<NodeId> = tree.element_children(div).collect();
        assert_eq!(tags(&tree, div), vec!["script", "style", "textarea", "title"]);
        assert_eq!(
            text_of(&tree, children[0]),
            "if (a < b && c) { d(\"</p>\") }"
        );
        assert_eq!(text_of(&tree, children[1]), "a > b { color: red }");
        assert_eq!(text_of(&tree, children[2]), "& <x>");
        assert_eq!(text_of(&tree, children[3]), "t&t");
    }

    #[test]
    fn attribute_quotes_and_gt_inside_values() {
        let tree = parse("<div data-a=\"x>y\" data-b='p\"q' data-c=z>t</div>");
        let div = body_child(&tree, 0);
        assert_eq!(tree.attr(div, "data-a"), Some("x>y"));
        assert_eq!(tree.attr(div, "data-b"), Some("p\"q"));
        assert_eq!(tree.attr(div, "data-c"), Some("z"));
        assert_eq!(text_of(&tree, div), "t");
    }

    #[test]
    fn comments_doctype_pi_and_cdata_are_skipped() {
        let tree = parse(concat!(
            "<!DOCTYPE html>",
            "<!-- <p>x</p> -->",
            "<?php echo 1; ?>",
            "<![CDATA[<p>y</p>]]>",
            "<p>ok</p>",
        ));
        let body = body(&tree);
        assert_eq!(tags(&tree, body), vec!["p"]);
        assert_eq!(tree.children(body).len(), 1);
        assert_eq!(text_of(&tree, body_child(&tree, 0)), "ok");
    }

    #[test]
    fn block_start_tag_closes_paragraph() {
        let tree = parse("<p>a<ul><li>b</li></ul>");
        let body = body(&tree);
        assert_eq!(tags(&tree, body), vec!["p", "ul"]);
        let p = body_child(&tree, 0);
        let ul = body_child(&tree, 1);
        // ul 是 p 的兄弟，不是子节点
        assert_eq!(tree.parent(ul), Some(body));
        assert_eq!(tree.prev_element_sibling(ul), Some(p));
        assert_eq!(tree.children(p).len(), 1);
        assert_eq!(text_of(&tree, p), "a");
        assert_eq!(tags(&tree, ul), vec!["li"]);
    }

    #[test]
    fn list_items_and_description_lists_close_implicitly() {
        let tree = parse("<ul><li>a<li>b</ul><dl><dt>t<dd>d<dt>t2</dl>");
        let ul = body_child(&tree, 0);
        let items: Vec<NodeId> = tree.element_children(ul).collect();
        assert_eq!(items.len(), 2);
        assert_eq!(text_of(&tree, items[0]), "a");
        assert_eq!(text_of(&tree, items[1]), "b");

        let dl = body_child(&tree, 1);
        assert_eq!(tags(&tree, dl), vec!["dt", "dd", "dt"]);
        let items: Vec<NodeId> = tree.element_children(dl).collect();
        assert_eq!(text_of(&tree, items[0]), "t");
        assert_eq!(text_of(&tree, items[1]), "d");
        assert_eq!(text_of(&tree, items[2]), "t2");
    }

    #[test]
    fn table_sections_rows_and_cells_close_implicitly() {
        let tree = parse("<table><thead><tr><th>h<tbody><tr><td>a<td>b<tr><td>c</table>");
        let table = body_child(&tree, 0);
        assert_eq!(tags(&tree, table), vec!["thead", "tbody"]);

        let thead = tree.element_children(table).next().expect("thead");
        let head_row = tree.element_children(thead).next().expect("tr");
        assert_eq!(tags(&tree, head_row), vec!["th"]);
        let th = tree.element_children(head_row).next().expect("th");
        assert_eq!(text_of(&tree, th), "h");

        let tbody = tree.element_children(table).nth(1).expect("tbody");
        let rows: Vec<NodeId> = tree.element_children(tbody).collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(tags(&tree, rows[0]), vec!["td", "td"]);
        assert_eq!(tags(&tree, rows[1]), vec!["td"]);
        let cells: Vec<NodeId> = tree.element_children(rows[0]).collect();
        assert_eq!(text_of(&tree, cells[0]), "a");
        assert_eq!(text_of(&tree, cells[1]), "b");
        let last_cell = tree.element_children(rows[1]).next().expect("td");
        assert_eq!(text_of(&tree, last_cell), "c");
    }

    #[test]
    fn options_and_optgroups_close_implicitly() {
        let tree = parse("<select><option>a<option>b<optgroup><option>c<optgroup><option>d</select>");
        let select = body_child(&tree, 0);
        assert_eq!(
            tags(&tree, select),
            vec!["option", "option", "optgroup", "optgroup"]
        );
        let groups: Vec<NodeId> = tree.element_children(select).collect();
        assert_eq!(tags(&tree, groups[2]), vec!["option"]);
        assert_eq!(tags(&tree, groups[3]), vec!["option"]);
        assert_eq!(text_of(&tree, groups[0]), "a");
        assert_eq!(text_of(&tree, groups[1]), "b");
    }

    #[test]
    fn missing_html_head_body_are_created() {
        let tree = parse("<div>x</div>");
        let root = tree.root().expect("必须有根");
        assert_eq!(tree.node(root).tag, "html");
        assert_eq!(tags(&tree, root), vec!["head", "body"]);
        let head = tree.element_children(root).next().expect("head");
        assert!(tree.children(head).is_empty());
        assert_eq!(tags(&tree, body(&tree)), vec!["div"]);
    }

    #[test]
    fn explicit_html_head_body_are_reused() {
        let tree = parse(
            "<html lang=\"zh\"><head><title>t</title></head><body class=\"b\"><p>x</p></body></html>",
        );
        let root = tree.root().expect("必须有根");
        assert_eq!(tree.attr(root, "lang"), Some("zh"));
        let head = tree.element_children(root).next().expect("head");
        assert_eq!(tags(&tree, head), vec!["title"]);
        let title = tree.element_children(head).next().expect("title");
        assert_eq!(text_of(&tree, title), "t");
        let body = body(&tree);
        assert_eq!(tree.node(body).classes, vec!["b"]);
        assert_eq!(tags(&tree, body), vec!["p"]);
    }

    #[test]
    fn empty_document_still_has_three_pieces() {
        let tree = parse("");
        let root = tree.root().expect("必须有根");
        assert_eq!(tags(&tree, root), vec!["head", "body"]);
        assert_eq!(tree.len(), 3);
    }

    #[test]
    fn text_nodes_keep_content_and_whitespace() {
        let tree = parse("<div>\n  <span>x</span>  y\n</div><p>  a   b  </p>");
        let div = body_child(&tree, 0);
        let children = tree.children(div);
        assert_eq!(children.len(), 3);
        assert_eq!(tree.node(children[0]).text, "\n  ");
        assert!(tree.is_element(children[1]));
        assert_eq!(tree.node(children[2]).text, "  y\n");
        assert_eq!(text_of(&tree, body_child(&tree, 1)), "  a   b  ");
    }

    #[test]
    fn comments_split_adjacent_text_nodes() {
        let tree = parse("<p>a<!-- c -->b</p>");
        let p = body_child(&tree, 0);
        let children = tree.children(p);
        assert_eq!(children.len(), 2);
        assert_eq!(tree.node(children[0]).text, "a");
        assert_eq!(tree.node(children[1]).text, "b");
    }

    #[test]
    fn attributes_map_to_tree_fields() {
        let tree = parse(concat!(
            "<input class=\"a  b c\" id=\"x\" style=\"color: red; width: 12px\"",
            " type=\"checkbox\" checked disabled hidden>",
        ));
        let input = body_child(&tree, 0);
        let node = tree.node(input);
        assert_eq!(node.classes, vec!["a", "b", "c"]);
        assert_eq!(node.id.as_deref(), Some("x"));
        assert_eq!(node.inline_style.len(), 2);
        assert!(node.state.checked);
        assert!(node.state.disabled);
        assert!(!node.state.hover);
        assert_eq!(tree.attr(input, "type"), Some("checkbox"));
        assert_eq!(tree.attr(input, "checked"), Some(""));
        assert_eq!(tree.attr(input, "disabled"), Some(""));
        assert_eq!(tree.attr(input, "hidden"), Some(""));
        // class / id / style 走专用字段，不进 attrs
        assert_eq!(tree.attr(input, "class"), None);
        assert_eq!(tree.attr(input, "id"), None);
        assert_eq!(tree.attr(input, "style"), None);
    }

    #[test]
    fn unmatched_end_tags_are_ignored_except_stray_paragraph() {
        // `</span>` 没有对应开始标签，被忽略；孤立的 `</p>` 按规范要补一个空 `<p>`。
        let tree = parse("<div>a</span></p></div><p>b<div>c</div></p>");
        let body = body(&tree);
        assert_eq!(tags(&tree, body), vec!["div", "p", "div", "p"]);
        assert_eq!(tree.children(body).len(), 4);
        assert_eq!(text_of(&tree, body_child(&tree, 0)), "a");
        assert_eq!(text_of(&tree, body_child(&tree, 1)), "b");
        assert_eq!(text_of(&tree, body_child(&tree, 2)), "c");
        // 第一个 div 里的孤立 `</p>` 也在 div 内部补了空 `<p>`。
        assert_eq!(tags(&tree, body_child(&tree, 0)), vec!["p"]);
        // 末尾的 `</p>`：`<p>` 已被 `<div>` 自动闭合，所以同样补一个空 `<p>`。
        assert!(tree.children(body_child(&tree, 3)).is_empty());
    }

    #[test]
    fn end_tags_do_not_cross_scope_boundaries() {
        // 单元格里的 </div> 不能把表格外面的 div 关掉
        let tree = parse("<div><table><tr><td>x</div></td></tr></table></div>");
        let div = body_child(&tree, 0);
        let table = tree.element_children(div).next().expect("table");
        let row = tree.element_children(table).next().expect("tr");
        let cell = tree.element_children(row).next().expect("td");
        assert_eq!(text_of(&tree, cell), "x");
        assert_eq!(tree.parent(div), Some(body(&tree)));
    }

    #[test]
    fn self_closing_only_applies_inside_svg() {
        let tree = parse(
            "<div><svg viewBox=\"0 0 2 2\"><circle r=\"1\"/><path d=\"M0\"/></svg><span>x</span></div>",
        );
        let div = body_child(&tree, 0);
        assert_eq!(tags(&tree, div), vec!["svg", "span"]);
        let svg = tree.element_children(div).next().expect("svg");
        assert_eq!(tags(&tree, svg), vec!["circle", "path"]);
        for child in tree.element_children(svg) {
            assert!(tree.children(child).is_empty());
        }

        // HTML 里的 `/>` 不自闭合：span 成为 div 的子节点
        let tree = parse("<div/><span>x</span>");
        assert_eq!(tags(&tree, body(&tree)), vec!["div"]);
        assert_eq!(tags(&tree, body_child(&tree, 0)), vec!["span"]);
    }

    #[test]
    fn whitespace_between_head_and_body_belongs_to_html() {
        let tree = parse("<html><head>\n<meta charset=\"utf-8\">\n</head>\n<body>x</body></html>");
        let root = tree.root().expect("必须有根");
        let head = tree.element_children(root).next().expect("head");
        let head_children = tree.children(head);
        assert_eq!(head_children.len(), 3);
        assert_eq!(tree.node(head_children[0]).text, "\n");
        assert_eq!(tree.node(head_children[1]).tag, "meta");
        assert_eq!(tree.node(head_children[2]).text, "\n");

        // html 的子节点依次是 head、"\n"、body
        let html_children = tree.children(root);
        assert_eq!(html_children.len(), 3);
        assert_eq!(tree.node(html_children[1]).text, "\n");
    }

    #[test]
    fn whitespace_after_body_and_html_lands_in_body() {
        let tree = parse("<html><head></head><body><p>x</p>\n</body>\n</html>\n");
        let body = body(&tree);
        let last = *tree.children(body).last().expect("末尾文本节点");
        assert!(!tree.is_element(last));
        assert_eq!(tree.node(last).text, "\n\n\n");
    }

    #[test]
    fn input_stream_preprocessing() {
        let tree = parse("\u{FEFF}<!DOCTYPE html>\r\n<p>a\r\nb</p>\r\n");
        let body = body(&tree);
        assert_eq!(text_of(&tree, body_child(&tree, 0)), "a\nb");
        // BOM 不产生文本节点；body 只有 p 与末尾换行
        assert_eq!(tree.children(body).len(), 2);
        let last = *tree.children(body).last().expect("末尾文本节点");
        assert_eq!(tree.node(last).text, "\n");
    }
}
