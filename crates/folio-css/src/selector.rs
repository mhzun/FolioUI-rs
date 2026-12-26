//! 选择器 AST、解析与特异度。
//!
//! 覆盖 FolioUI 实际用到的子集：类型 / 通配 / 类 / id / 属性选择器、
//! `:hover` `:active` `:focus` `:focus-visible` `:focus-within` `:disabled`
//! `:checked` `:root` `:last-child` `:first-child`、`:not()` `:where()` `:is()`，
//! 伪元素 `::before` `::after` `::placeholder` `::-webkit-scrollbar*`，
//! 以及后代 / 子代 / 相邻兄弟 / 通用兄弟组合子。

use crate::lexer::Token;
use crate::util::{function_inner, split_commas, strip_ws};

/// 特异度 (id, class/attr/pseudo-class, type/pseudo-element)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Specificity {
    pub ids: u32,
    pub classes: u32,
    pub types: u32,
}

impl Specificity {
    pub fn add(&mut self, other: Specificity) {
        self.ids += other.ids;
        self.classes += other.classes;
        self.types += other.types;
    }

    pub fn key(&self) -> (u32, u32, u32) {
        (self.ids, self.classes, self.types)
    }
}

impl PartialOrd for Specificity {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Specificity {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.key().cmp(&other.key())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Combinator {
    Descendant,
    Child,
    NextSibling,
    SubsequentSibling,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttrOp {
    Equal,
    Includes,
    DashMatch,
    Prefix,
    Suffix,
    Substring,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttributeSelector {
    pub name: String,
    pub op: Option<AttrOp>,
    pub value: Option<String>,
    pub case_insensitive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PseudoClass {
    Hover,
    Active,
    Focus,
    FocusVisible,
    FocusWithin,
    Disabled,
    Checked,
    Root,
    LastChild,
    FirstChild,
    Not(Vec<Compound>),
    Where(Vec<Compound>),
    Is(Vec<Compound>),
    /// 未识别的伪类：保留名字，匹配时视为永不命中
    Other(String),
}

impl PseudoClass {
    fn from_name(name: &str) -> PseudoClass {
        match name.to_ascii_lowercase().as_str() {
            "hover" => PseudoClass::Hover,
            "active" => PseudoClass::Active,
            "focus" => PseudoClass::Focus,
            "focus-visible" => PseudoClass::FocusVisible,
            "focus-within" => PseudoClass::FocusWithin,
            "disabled" => PseudoClass::Disabled,
            "checked" => PseudoClass::Checked,
            "root" => PseudoClass::Root,
            "last-child" => PseudoClass::LastChild,
            "first-child" => PseudoClass::FirstChild,
            other => PseudoClass::Other(other.to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PseudoElement {
    Before,
    After,
    Placeholder,
    WebkitScrollbar,
    WebkitScrollbarThumb,
    WebkitScrollbarTrack,
    /// `input[type=color]` 的外层包裹盒
    WebkitColorSwatchWrapper,
    /// `input[type=color]` 的色块本体（背景取自 `value` 属性）
    WebkitColorSwatch,
    Other(String),
}

impl PseudoElement {
    fn from_name(name: &str) -> PseudoElement {
        match name.to_ascii_lowercase().as_str() {
            "before" => PseudoElement::Before,
            "after" => PseudoElement::After,
            "placeholder" => PseudoElement::Placeholder,
            "-webkit-scrollbar" => PseudoElement::WebkitScrollbar,
            "-webkit-scrollbar-thumb" => PseudoElement::WebkitScrollbarThumb,
            "-webkit-scrollbar-track" => PseudoElement::WebkitScrollbarTrack,
            "-webkit-color-swatch-wrapper" => PseudoElement::WebkitColorSwatchWrapper,
            "-webkit-color-swatch" => PseudoElement::WebkitColorSwatch,
            other => PseudoElement::Other(other.to_string()),
        }
    }
}

/// 复合选择器（无组合子）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Compound {
    /// 类型名；`Some("*")` 为通配，`None` 为省略
    pub tag: Option<String>,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attributes: Vec<AttributeSelector>,
    pub pseudos: Vec<PseudoClass>,
}

impl Compound {
    pub fn specificity(&self) -> Specificity {
        let mut s = Specificity::default();
        if self.id.is_some() {
            s.ids += 1;
        }
        s.classes += self.classes.len() as u32;
        s.classes += self.attributes.len() as u32;
        for p in &self.pseudos {
            match p {
                // :where() 特异度为 0
                PseudoClass::Where(_) => {}
                // :not() / :is() 取参数中最大的特异度
                PseudoClass::Not(args) | PseudoClass::Is(args) => {
                    let mut best = Specificity::default();
                    for a in args {
                        let sp = a.specificity();
                        if sp > best {
                            best = sp;
                        }
                    }
                    s.add(best);
                }
                _ => s.classes += 1,
            }
        }
        if let Some(tag) = &self.tag {
            if tag != "*" {
                s.types += 1;
            }
        }
        s
    }
}

/// 复杂选择器：`parts[0] combinators[0] parts[1] ...`，伪元素只允许出现在末尾。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selector {
    pub parts: Vec<Compound>,
    pub combinators: Vec<Combinator>,
    pub pseudo_element: Option<PseudoElement>,
    pub specificity: Specificity,
}

impl Selector {
    /// 是否为"无限定"选择器（只有通配或为空），用于规则分桶。
    pub fn is_universal(&self) -> bool {
        self.parts.iter().all(|p| {
            p.id.is_none()
                && p.classes.is_empty()
                && p.attributes.is_empty()
                && p.pseudos.is_empty()
                && matches!(p.tag.as_deref(), None | Some("*"))
        })
    }

    /// 规则分桶键：取主体（最右侧）复合选择器的第一个类名。
    pub fn bucket_key(&self) -> Option<&str> {
        self.parts
            .last()
            .and_then(|p| p.classes.first())
            .map(|s| s.as_str())
    }

    /// 还原成 CSS 文本。
    pub fn to_css(&self) -> String {
        let mut out = String::new();
        for (i, part) in self.parts.iter().enumerate() {
            if i > 0 {
                match self.combinators[i - 1] {
                    Combinator::Descendant => out.push(' '),
                    Combinator::Child => out.push_str(" > "),
                    Combinator::NextSibling => out.push_str(" + "),
                    Combinator::SubsequentSibling => out.push_str(" ~ "),
                }
            }
            out.push_str(&compound_to_css(part));
        }
        if let Some(pe) = &self.pseudo_element {
            out.push_str("::");
            out.push_str(match pe {
                PseudoElement::Before => "before",
                PseudoElement::After => "after",
                PseudoElement::Placeholder => "placeholder",
                PseudoElement::WebkitScrollbar => "-webkit-scrollbar",
                PseudoElement::WebkitScrollbarThumb => "-webkit-scrollbar-thumb",
                PseudoElement::WebkitScrollbarTrack => "-webkit-scrollbar-track",
                PseudoElement::WebkitColorSwatchWrapper => "-webkit-color-swatch-wrapper",
                PseudoElement::WebkitColorSwatch => "-webkit-color-swatch",
                PseudoElement::Other(name) => name,
            });
        }
        out
    }
}

fn compound_to_css(c: &Compound) -> String {
    let mut out = String::new();
    if let Some(tag) = &c.tag {
        out.push_str(tag);
    }
    if let Some(id) = &c.id {
        out.push('#');
        out.push_str(id);
    }
    for cls in &c.classes {
        out.push('.');
        out.push_str(cls);
    }
    for attr in &c.attributes {
        out.push('[');
        out.push_str(&attr.name);
        if let (Some(op), Some(value)) = (attr.op, &attr.value) {
            out.push_str(match op {
                AttrOp::Equal => "=",
                AttrOp::Includes => "~=",
                AttrOp::DashMatch => "|=",
                AttrOp::Prefix => "^=",
                AttrOp::Suffix => "$=",
                AttrOp::Substring => "*=",
            });
            out.push('"');
            out.push_str(value);
            out.push('"');
            if attr.case_insensitive {
                out.push_str(" i");
            }
        }
        out.push(']');
    }
    for p in &c.pseudos {
        out.push(':');
        match p {
            PseudoClass::Hover => out.push_str("hover"),
            PseudoClass::Active => out.push_str("active"),
            PseudoClass::Focus => out.push_str("focus"),
            PseudoClass::FocusVisible => out.push_str("focus-visible"),
            PseudoClass::FocusWithin => out.push_str("focus-within"),
            PseudoClass::Disabled => out.push_str("disabled"),
            PseudoClass::Checked => out.push_str("checked"),
            PseudoClass::Root => out.push_str("root"),
            PseudoClass::LastChild => out.push_str("last-child"),
            PseudoClass::FirstChild => out.push_str("first-child"),
            PseudoClass::Not(args) => {
                out.push_str("not(");
                out.push_str(
                    &args
                        .iter()
                        .map(compound_to_css)
                        .collect::<Vec<_>>()
                        .join(", "),
                );
                out.push(')');
            }
            PseudoClass::Where(args) => {
                out.push_str("where(");
                out.push_str(
                    &args
                        .iter()
                        .map(compound_to_css)
                        .collect::<Vec<_>>()
                        .join(", "),
                );
                out.push(')');
            }
            PseudoClass::Is(args) => {
                out.push_str("is(");
                out.push_str(
                    &args
                        .iter()
                        .map(compound_to_css)
                        .collect::<Vec<_>>()
                        .join(", "),
                );
                out.push(')');
            }
            PseudoClass::Other(name) => out.push_str(name),
        }
    }
    out
}

/// 解析选择器列表（逗号分隔）。
pub fn parse_selector_list(tokens: &[Token]) -> Vec<Selector> {
    split_commas(tokens)
        .into_iter()
        .filter_map(parse_complex)
        .collect()
}

fn parse_complex(tokens: &[Token]) -> Option<Selector> {
    let tokens = strip_ws(tokens);
    let mut parts: Vec<Compound> = Vec::new();
    let mut combinators: Vec<Combinator> = Vec::new();
    let mut pseudo_element: Option<PseudoElement> = None;
    let mut pending_ws = false;
    let mut pending_comb: Option<Combinator> = None;
    let mut i = 0usize;

    while i < tokens.len() {
        match &tokens[i] {
            Token::Whitespace => {
                pending_ws = true;
                i += 1;
            }
            Token::Delim('>') => {
                pending_comb = Some(Combinator::Child);
                pending_ws = false;
                i += 1;
            }
            Token::Delim('+') => {
                pending_comb = Some(Combinator::NextSibling);
                pending_ws = false;
                i += 1;
            }
            Token::Delim('~') => {
                pending_comb = Some(Combinator::SubsequentSibling);
                pending_ws = false;
                i += 1;
            }
            Token::Eof => break,
            _ => {
                let mut compound = Compound::default();
                if !parse_compound(tokens, &mut i, &mut compound, &mut pseudo_element) {
                    return None;
                }
                if !parts.is_empty() {
                    let comb = match pending_comb.take() {
                        Some(c) => c,
                        None if pending_ws => Combinator::Descendant,
                        None => return None,
                    };
                    combinators.push(comb);
                }
                pending_ws = false;
                pending_comb = None;
                parts.push(compound);
            }
        }
    }

    if parts.is_empty() {
        return None;
    }
    let mut specificity = Specificity::default();
    for p in &parts {
        specificity.add(p.specificity());
    }
    if pseudo_element.is_some() {
        specificity.types += 1;
    }
    Some(Selector {
        parts,
        combinators,
        pseudo_element,
        specificity,
    })
}

fn parse_compound(
    tokens: &[Token],
    i: &mut usize,
    out: &mut Compound,
    pseudo_element: &mut Option<PseudoElement>,
) -> bool {
    let mut consumed = false;
    while *i < tokens.len() {
        match &tokens[*i] {
            Token::Ident(name) => {
                if out.tag.is_some() {
                    break;
                }
                out.tag = Some(name.clone());
                *i += 1;
                consumed = true;
            }
            Token::Delim('*') => {
                if out.tag.is_some() {
                    break;
                }
                out.tag = Some("*".to_string());
                *i += 1;
                consumed = true;
            }
            Token::Hash(id) => {
                out.id = Some(id.clone());
                *i += 1;
                consumed = true;
            }
            Token::Delim('.') => match tokens.get(*i + 1) {
                Some(Token::Ident(class)) => {
                    out.classes.push(class.clone());
                    *i += 2;
                    consumed = true;
                }
                _ => break,
            },
            Token::LBracket => match parse_attribute(tokens, i) {
                Some(attr) => {
                    out.attributes.push(attr);
                    consumed = true;
                }
                None => break,
            },
            Token::Colon => {
                // ::伪元素
                if tokens.get(*i + 1) == Some(&Token::Colon) {
                    match tokens.get(*i + 2) {
                        Some(Token::Ident(name)) => {
                            *pseudo_element = Some(PseudoElement::from_name(name));
                            *i += 3;
                            consumed = true;
                        }
                        Some(Token::Function(name)) => {
                            match function_inner(tokens, *i + 2) {
                                Some((_, next)) => {
                                    *pseudo_element = Some(PseudoElement::from_name(name));
                                    *i = next;
                                    consumed = true;
                                }
                                None => break,
                            }
                        }
                        _ => break,
                    }
                } else {
                    match tokens.get(*i + 1) {
                        Some(Token::Ident(name)) => {
                            out.pseudos.push(PseudoClass::from_name(name));
                            *i += 2;
                            consumed = true;
                        }
                        Some(Token::Function(name)) => {
                            match function_inner(tokens, *i + 1) {
                                Some((inner, next)) => {
                                    out.pseudos.push(parse_functional_pseudo(name, inner));
                                    *i = next;
                                    consumed = true;
                                }
                                None => break,
                            }
                        }
                        _ => break,
                    }
                }
            }
            _ => break,
        }
    }
    consumed
}

fn parse_functional_pseudo(name: &str, inner: &[Token]) -> PseudoClass {
    let lower = name.to_ascii_lowercase();
    let args: Vec<Compound> = split_commas(inner)
        .into_iter()
        .filter_map(parse_compound_slice)
        .collect();
    match lower.as_str() {
        "not" => PseudoClass::Not(args),
        "where" => PseudoClass::Where(args),
        "is" => PseudoClass::Is(args),
        other => PseudoClass::Other(other.to_string()),
    }
}

fn parse_compound_slice(tokens: &[Token]) -> Option<Compound> {
    let tokens = strip_ws(tokens);
    let mut out = Compound::default();
    let mut pseudo_element = None;
    let mut i = 0usize;
    if !parse_compound(tokens, &mut i, &mut out, &mut pseudo_element) {
        return None;
    }
    if i != tokens.len() {
        // 内部出现组合子等不支持的结构
        return None;
    }
    Some(out)
}

fn parse_attribute(tokens: &[Token], i: &mut usize) -> Option<AttributeSelector> {
    let mut j = *i + 1;
    let name = match tokens.get(j) {
        Some(Token::Ident(n)) => {
            j += 1;
            n.clone()
        }
        _ => return None,
    };
    let mut op = None;
    let mut value = None;
    let mut case_insensitive = false;

    while matches!(tokens.get(j), Some(Token::Whitespace)) {
        j += 1;
    }
    match tokens.get(j) {
        Some(Token::Delim('=')) => {
            op = Some(AttrOp::Equal);
            j += 1;
        }
        Some(Token::Delim(c @ ('~' | '|' | '^' | '$' | '*')))
            if tokens.get(j + 1) == Some(&Token::Delim('=')) =>
        {
            op = Some(match c {
                '~' => AttrOp::Includes,
                '|' => AttrOp::DashMatch,
                '^' => AttrOp::Prefix,
                '$' => AttrOp::Suffix,
                _ => AttrOp::Substring,
            });
            j += 2;
        }
        _ => {}
    }

    if op.is_some() {
        while matches!(tokens.get(j), Some(Token::Whitespace)) {
            j += 1;
        }
        match tokens.get(j) {
            Some(Token::Str(v)) | Some(Token::Ident(v)) => {
                value = Some(v.clone());
                j += 1;
            }
            _ => return None,
        }
        while matches!(tokens.get(j), Some(Token::Whitespace)) {
            j += 1;
        }
        if let Some(Token::Ident(flag)) = tokens.get(j) {
            if flag.eq_ignore_ascii_case("i") {
                case_insensitive = true;
                j += 1;
            }
        }
    }

    while matches!(tokens.get(j), Some(Token::Whitespace)) {
        j += 1;
    }
    if tokens.get(j) != Some(&Token::RBracket) {
        return None;
    }
    *i = j + 1;
    Some(AttributeSelector {
        name,
        op,
        value,
        case_insensitive,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;

    fn parse(src: &str) -> Vec<Selector> {
        let tokens: Vec<Token> = tokenize(src)
            .into_iter()
            .map(|s| s.token)
            .filter(|t| *t != Token::Eof)
            .collect();
        parse_selector_list(&tokens)
    }

    #[test]
    fn simple_class() {
        let s = &parse(".f-card")[0];
        assert_eq!(s.parts.len(), 1);
        assert_eq!(s.parts[0].classes, vec!["f-card"]);
        assert_eq!(s.specificity.key(), (0, 1, 0));
    }

    #[test]
    fn descendant_and_pseudo_element() {
        let s = &parse(".f-switch input:checked + .f-switch__track::after")[0];
        assert_eq!(s.parts.len(), 3);
        assert_eq!(s.combinators, vec![Combinator::Descendant, Combinator::NextSibling]);
        assert_eq!(s.pseudo_element, Some(PseudoElement::After));
        assert_eq!(s.parts[1].tag.as_deref(), Some("input"));
        assert_eq!(s.parts[1].pseudos, vec![PseudoClass::Checked]);
        // 2 类 + 1 伪类 + 1 类型 + 1 伪元素
        assert_eq!(s.specificity.key(), (0, 3, 2));
    }

    #[test]
    fn attribute_and_where() {
        let s = &parse(r#"[data-folio-theme="dark"] .f-section__icon"#)[0];
        assert_eq!(s.parts[0].attributes.len(), 1);
        assert_eq!(s.parts[0].attributes[0].name, "data-folio-theme");
        assert_eq!(s.parts[0].attributes[0].op, Some(AttrOp::Equal));
        assert_eq!(s.parts[0].attributes[0].value.as_deref(), Some("dark"));

        let w = &parse(":where(a, button, [tabindex])")[0];
        assert_eq!(w.specificity.key(), (0, 0, 0));
        assert_eq!(w.parts[0].pseudos.len(), 1);
    }

    #[test]
    fn not_takes_arg_specificity() {
        let s = &parse(".f-list > .f-card:not(:last-child)")[0];
        assert_eq!(s.parts.len(), 2);
        assert_eq!(s.combinators, vec![Combinator::Child]);
        assert_eq!(s.specificity.key(), (0, 3, 0));
    }

    #[test]
    fn bucket_key() {
        let s = &parse(".f-app .f-card")[0];
        assert_eq!(s.bucket_key(), Some("f-card"));
        let u = &parse("*")[0];
        assert!(u.is_universal());
    }

    #[test]
    fn round_trip_css() {
        for src in [
            ".f-card",
            ".f-switch input:checked + .f-switch__track::after",
            r#"[data-folio-theme="dark"] .f-section__icon"#,
            ".f-list > .f-card:not(:last-child)",
        ] {
            let s = &parse(src)[0];
            assert_eq!(s.to_css(), src, "round trip failed for {src}");
        }
    }
}
