//! 样式引擎：层叠、继承、自定义属性解析与伪元素。
//!
//! 每个元素的处理流程：
//! 1. 按规则索引取候选规则，过滤媒体查询，用选择器匹配求出最高特异度；
//! 2. 自定义属性先定出胜者，再解析（元素声明 → 父元素已解析值 → 令牌表）；
//! 3. 普通属性完成 `var()` 替换与简写展开后，按层叠键竞争（简写会把它没写的长属性重置为初始值）；
//! 4. 先应用 `font-size`（后续 `em` 的基准），再按首次出现顺序应用其余长属性；
//! 5. `::before` / `::after` 单独层叠，仅当 `content` 非 `none` 时生成盒子。
//!
//! 层叠键为 `(来源等级, 是否内联, 特异度, 出现序号)`：
//! UA 普通 < 作者普通 < 作者 `!important` < UA `!important`，
//! 同一等级内内联样式优先于选择器，再比较特异度与出现顺序。

use crate::computed::{is_inherited, ComputedStyle, StyleCtx};
use crate::form::{is_color_input, placeholder_text};
use crate::index::RuleIndex;
use crate::matcher::matches;
use crate::tree::{NodeId, Tree};
use crate::ua;
use folio_css::{
    expand, is_shorthand, longhands, parse_color, strip_ws, subst_var, tokenize, Declaration,
    KeyframeTable, Keyframes, MediaQuery, PseudoElement, Rule, Specificity, Stylesheet, Token,
};
use folio_tokens::{TokenScope, TokenTable, THEME_LIGHT};
use folio_values::{Color, ColorValue};
use std::collections::HashMap;

/// 声明来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    UserAgent,
    Author,
}

/// 样式计算环境（视口、媒体特性、根字号）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Environment {
    pub viewport_width: f32,
    pub viewport_height: f32,
    /// `prefers-reduced-motion: reduce`
    pub prefers_reduced_motion: bool,
    /// `print` 媒体
    pub print: bool,
    /// 根元素字号的初值（根元素自己的 `font-size` 生效后以它为准）。
    pub root_font_size: f32,
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            viewport_width: 1440.0,
            viewport_height: 1000.0,
            prefers_reduced_motion: false,
            print: false,
            root_font_size: 16.0,
        }
    }
}

/// 元素的计算样式与它的伪元素样式。
#[derive(Debug, Clone)]
pub struct StyledNode {
    pub style: ComputedStyle,
    pub before: Option<Box<ComputedStyle>>,
    pub after: Option<Box<ComputedStyle>>,
    /// `::placeholder`：仅带 `placeholder` 属性且没有值的 `input` / `textarea` 才有。
    pub placeholder: Option<Box<ComputedStyle>>,
    /// `input[type=color]` 的 `::-webkit-color-swatch-wrapper`。
    pub swatch_wrapper: Option<Box<ComputedStyle>>,
    /// `input[type=color]` 的 `::-webkit-color-swatch`（背景取自 `value` 属性）。
    pub swatch: Option<Box<ComputedStyle>>,
}

/// 层叠键。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    rank: u8,
    inline: bool,
    specificity: (u32, u32, u32),
    seq: u32,
}

fn rank(origin: Origin, important: bool) -> u8 {
    match (origin, important) {
        (Origin::UserAgent, false) => 0,
        (Origin::Author, false) => 1,
        (Origin::Author, true) => 2,
        (Origin::UserAgent, true) => 3,
    }
}

/// 胜出的声明值。
#[derive(Debug, Clone)]
enum WinnerValue {
    Tokens(Vec<Token>),
    /// 简写未提及的长属性：重置为初始值。
    Initial,
    /// `var()` 替换失败：按 `unset` 处理。
    Unset,
}

#[derive(Debug, Clone)]
struct Winner {
    value: WinnerValue,
    key: Key,
}

/// 元素上匹配到的声明（自定义属性已定出胜者，普通属性待替换 `var()`）。
struct Collected<'d> {
    customs: HashMap<String, (Vec<Token>, Key)>,
    matched: Vec<(&'d Declaration, Key)>,
}

struct Frame<'t> {
    node: NodeId,
    parent: Option<NodeId>,
    theme: Option<&'t str>,
    density: Option<&'t str>,
}

/// 样式引擎：UA 样式 + 作者样式 + 令牌表。
pub struct StyleEngine<'a> {
    rules: Vec<Rule>,
    origins: Vec<Origin>,
    index: RuleIndex,
    tokens: &'a TokenTable,
    keyframes: KeyframeTable,
}

impl<'a> StyleEngine<'a> {
    /// 用 UA 样式表 + 若干作者样式表构建引擎（后出现的样式表优先级更高）。
    pub fn new(tokens: &'a TokenTable, sheets: &[&Stylesheet]) -> Self {
        let mut rules: Vec<Rule> = Vec::new();
        let mut origins: Vec<Origin> = Vec::new();
        let mut keyframes: Vec<Keyframes> = Vec::new();
        let mut order = 0u32;

        for rule in &ua::sheet().rules {
            let mut rule = rule.clone();
            rule.order = order;
            order += 1;
            rules.push(rule);
            origins.push(Origin::UserAgent);
        }
        for sheet in sheets {
            for rule in &sheet.rules {
                let mut rule = rule.clone();
                rule.order = order;
                order += 1;
                rules.push(rule);
                origins.push(Origin::Author);
            }
            keyframes.extend(sheet.keyframes.iter().cloned());
        }

        let index = RuleIndex::new(&rules);
        let keyframes =
            KeyframeTable::from_stylesheet(&Stylesheet { rules: Vec::new(), keyframes });
        Self {
            rules,
            origins,
            index,
            tokens,
            keyframes,
        }
    }

    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    pub fn keyframes(&self) -> &KeyframeTable {
        &self.keyframes
    }

    pub fn tokens(&self) -> &'a TokenTable {
        self.tokens
    }

    /// 计算整棵树的样式；返回数组以下标即 [`NodeId`]。
    pub fn compute(&self, tree: &Tree, env: &Environment) -> Vec<StyledNode> {
        let applicable: Vec<bool> = self
            .rules
            .iter()
            .map(|rule| media_matches(&rule.media, env))
            .collect();
        let mut out: Vec<Option<StyledNode>> = (0..tree.len()).map(|_| None).collect();
        let mut root_font_size = env.root_font_size;

        if let Some(root) = tree.root() {
            let mut stack = vec![Frame {
                node: root,
                parent: None,
                theme: None,
                density: None,
            }];
            while let Some(frame) = stack.pop() {
                let theme = tree.attr(frame.node, "data-folio-theme").or(frame.theme);
                let density = tree.attr(frame.node, "data-f-density").or(frame.density);
                let scope = TokenScope::new(theme.unwrap_or(THEME_LIGHT), density);

                // 父样式临时取出，避免与写入子节点冲突
                let parent = frame.parent.and_then(|p| out[p].take());
                let parent_style = parent.as_ref().map(|p| &p.style);
                let styled = if tree.is_element(frame.node) {
                    let styled = self.compute_element(
                        tree,
                        frame.node,
                        parent_style,
                        env,
                        &applicable,
                        &scope,
                        root_font_size,
                    );
                    if frame.parent.is_none() {
                        root_font_size = styled.style.font_size;
                    }
                    styled
                } else {
                    StyledNode {
                        style: ComputedStyle::from_parent(parent_style),
                        before: None,
                        after: None,
                        placeholder: None,
                        swatch_wrapper: None,
                        swatch: None,
                    }
                };
                out[frame.node] = Some(styled);
                if let (Some(p), Some(parent)) = (frame.parent, parent) {
                    out[p] = Some(parent);
                }

                for &child in tree.children(frame.node) {
                    stack.push(Frame {
                        node: child,
                        parent: Some(frame.node),
                        theme,
                        density,
                    });
                }
            }
        }

        out.into_iter()
            .map(|slot| {
                slot.unwrap_or_else(|| StyledNode {
                    style: ComputedStyle::default(),
                    before: None,
                    after: None,
                    placeholder: None,
                    swatch_wrapper: None,
                    swatch: None,
                })
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn compute_element(
        &self,
        tree: &Tree,
        node: NodeId,
        parent: Option<&ComputedStyle>,
        env: &Environment,
        applicable: &[bool],
        scope: &TokenScope<'_>,
        root_font_size: f32,
    ) -> StyledNode {
        let collected = self.collect(tree, node, None, applicable);
        let style = self.build_style(collected, parent, scope, env, root_font_size);
        let before = self.compute_pseudo(
            tree,
            node,
            &PseudoElement::Before,
            &style,
            env,
            applicable,
            scope,
            root_font_size,
            true,
        );
        let after = self.compute_pseudo(
            tree,
            node,
            &PseudoElement::After,
            &style,
            env,
            applicable,
            scope,
            root_font_size,
            true,
        );
        let placeholder = if placeholder_text(tree, node).is_some() {
            self.compute_pseudo(
                tree,
                node,
                &PseudoElement::Placeholder,
                &style,
                env,
                applicable,
                scope,
                root_font_size,
                false,
            )
        } else {
            None
        };
        let color_input = is_color_input(tree, node);
        let swatch_wrapper = if color_input {
            self.compute_pseudo(
                tree,
                node,
                &PseudoElement::WebkitColorSwatchWrapper,
                &style,
                env,
                applicable,
                scope,
                root_font_size,
                false,
            )
        } else {
            None
        };
        let mut swatch = if color_input {
            self.compute_pseudo(
                tree,
                node,
                &PseudoElement::WebkitColorSwatch,
                &style,
                env,
                applicable,
                scope,
                root_font_size,
                false,
            )
        } else {
            None
        };
        // Chromium 把 `value` 解析出的颜色写成色块的内联样式，因此它压过任何作者声明。
        if let Some(swatch) = swatch.as_deref_mut() {
            swatch.background_color = swatch_color(tree, node);
        }
        StyledNode {
            style,
            before,
            after,
            placeholder,
            swatch_wrapper,
            swatch,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn compute_pseudo(
        &self,
        tree: &Tree,
        node: NodeId,
        pseudo: &PseudoElement,
        host: &ComputedStyle,
        env: &Environment,
        applicable: &[bool],
        scope: &TokenScope<'_>,
        root_font_size: f32,
        needs_content: bool,
    ) -> Option<Box<ComputedStyle>> {
        let collected = self.collect(tree, node, Some(pseudo), applicable);
        if collected.matched.is_empty() && collected.customs.is_empty() {
            return None;
        }
        let style = self.build_style(collected, Some(host), scope, env, root_font_size);
        if needs_content {
            style.content.as_ref()?;
        }
        Some(Box::new(style))
    }

    /// 收集元素（或其伪元素）匹配到的声明。
    fn collect<'d>(
        &'d self,
        tree: &'d Tree,
        node: NodeId,
        pseudo: Option<&PseudoElement>,
        applicable: &[bool],
    ) -> Collected<'d> {
        let mut customs: HashMap<String, (Vec<Token>, Key)> = HashMap::new();
        let mut matched: Vec<(&'d Declaration, Key)> = Vec::new();
        let mut seq = 0u32;

        for &index in &self.index.candidates(&tree.node(node).classes) {
            let index = index as usize;
            if !applicable[index] {
                continue;
            }
            let rule = &self.rules[index];
            let mut best: Option<Specificity> = None;
            for selector in &rule.selectors {
                if matches(tree, node, selector, pseudo)
                    && best.is_none_or(|b| selector.specificity > b)
                {
                    best = Some(selector.specificity);
                }
            }
            let Some(specificity) = best else {
                continue;
            };
            for declaration in &rule.declarations {
                seq += 1;
                let key = Key {
                    rank: rank(self.origins[index], declaration.important),
                    inline: false,
                    specificity: specificity.key(),
                    seq,
                };
                if declaration.property.starts_with("--") {
                    push_custom(&mut customs, declaration, key);
                } else {
                    matched.push((declaration, key));
                }
            }
        }

        if pseudo.is_none() {
            for declaration in &tree.node(node).inline_style {
                seq += 1;
                let key = Key {
                    rank: rank(Origin::Author, declaration.important),
                    inline: true,
                    specificity: (0, 0, 0),
                    seq,
                };
                if declaration.property.starts_with("--") {
                    push_custom(&mut customs, declaration, key);
                } else {
                    matched.push((declaration, key));
                }
            }
        }

        Collected { customs, matched }
    }

    /// 解析自定义属性、替换 `var()`、展开简写并应用胜出的声明。
    fn build_style(
        &self,
        collected: Collected<'_>,
        parent: Option<&ComputedStyle>,
        scope: &TokenScope<'_>,
        env: &Environment,
        root_font_size: f32,
    ) -> ComputedStyle {
        let parent_custom: HashMap<String, Vec<Token>> =
            parent.map(|p| p.custom.clone()).unwrap_or_default();
        let mut resolved_custom = parent_custom.clone();
        let mut winners: HashMap<String, Winner> = HashMap::new();
        let mut order: Vec<String> = Vec::new();

        {
            let customs = &collected.customs;
            let mut lookup = |name: &str| -> Option<Vec<Token>> {
                if let Some((raw, _)) = customs.get(name) {
                    return Some(raw.clone());
                }
                if let Some(value) = parent_custom.get(name) {
                    return Some(value.clone());
                }
                self.tokens.raw(name, scope).map(|tokens| tokens.to_vec())
            };

            for (name, (raw, _)) in customs {
                if let Ok(tokens) = subst_var(raw, &mut lookup) {
                    resolved_custom.insert(name.clone(), tokens);
                }
            }

            for (declaration, key) in &collected.matched {
                push_declaration(&mut winners, &mut order, declaration, *key, &mut lookup);
            }
        }

        let mut style = ComputedStyle::from_parent(parent);
        style.custom = resolved_custom;

        let parent_font_size = parent.map(|p| p.font_size).unwrap_or(env.root_font_size);
        let mut ctx = StyleCtx {
            font_size: parent_font_size,
            parent_font_size,
            root_font_size,
            viewport_width: env.viewport_width,
            viewport_height: env.viewport_height,
        };

        if let Some(winner) = winners.get("font-size") {
            apply_winner(&mut style, parent, "font-size", winner, &ctx);
        }
        ctx.font_size = style.font_size;

        for property in &order {
            if property == "font-size" {
                continue;
            }
            if let Some(winner) = winners.get(property) {
                apply_winner(&mut style, parent, property, winner, &ctx);
            }
        }

        style
    }
}

impl StyleEngine<'static> {
    /// 内嵌的原版 FolioUI 样式表 + 令牌表。
    pub fn folio() -> Self {
        Self::new(folio_tokens::tokens(), &[folio_tokens::sheet()])
    }
}

fn media_matches(queries: &[MediaQuery], env: &Environment) -> bool {
    queries.is_empty()
        || queries.iter().any(|query| match query {
            MediaQuery::MaxWidth(width) => env.viewport_width <= *width,
            MediaQuery::PrefersReducedMotionReduce => env.prefers_reduced_motion,
            MediaQuery::Print => env.print,
            MediaQuery::Other(_) => false,
        })
}

/// 取色器色块的背景色：解析 `value` 属性，非法值按 Chromium 的行为退化为黑色。
fn swatch_color(tree: &Tree, node: NodeId) -> ColorValue {
    let Some(value) = tree.attr(node, "value") else {
        return ColorValue::Rgba(Color::rgb(0, 0, 0));
    };
    let tokens: Vec<Token> = tokenize(value)
        .into_iter()
        .map(|spanned| spanned.token)
        .filter(|token| *token != Token::Eof)
        .collect();
    parse_color(&tokens).unwrap_or(ColorValue::Rgba(Color::rgb(0, 0, 0)))
}

fn push_custom(
    customs: &mut HashMap<String, (Vec<Token>, Key)>,
    declaration: &Declaration,
    key: Key,
) {
    match customs.get_mut(&declaration.property) {
        Some(slot) => {
            if key >= slot.1 {
                slot.0 = declaration.value.clone();
                slot.1 = key;
            }
        }
        None => {
            customs.insert(
                declaration.property.clone(),
                (declaration.value.clone(), key),
            );
        }
    }
}

fn push_winner(
    winners: &mut HashMap<String, Winner>,
    order: &mut Vec<String>,
    property: String,
    value: WinnerValue,
    key: Key,
) {
    match winners.get_mut(&property) {
        Some(slot) => {
            if key >= slot.key {
                slot.value = value;
                slot.key = key;
            }
        }
        None => {
            order.push(property.clone());
            winners.insert(property, Winner { value, key });
        }
    }
}

/// 把一条普通声明拆成若干长属性参与层叠。
fn push_declaration(
    winners: &mut HashMap<String, Winner>,
    order: &mut Vec<String>,
    declaration: &Declaration,
    key: Key,
    lookup: &mut dyn FnMut(&str) -> Option<Vec<Token>>,
) {
    let property = declaration.property.to_ascii_lowercase();

    let Ok(tokens) = subst_var(&declaration.value, lookup) else {
        // 无效于计算值时：该属性按 unset 处理
        let properties: Vec<String> = if is_shorthand(&property) {
            longhands(&property)
                .into_iter()
                .map(|p| p.to_string())
                .collect()
        } else {
            vec![property]
        };
        for property in properties {
            push_winner(winners, order, property, WinnerValue::Unset, key);
        }
        return;
    };

    let tokens = strip_ws(&tokens).to_vec();
    if tokens.is_empty() {
        // 替换后为空：声明无效，丢弃（保留更低优先级的声明）
        return;
    }

    if !is_shorthand(&property) {
        push_winner(winners, order, property, WinnerValue::Tokens(tokens), key);
        return;
    }

    let Some(pairs) = expand(&property, &tokens) else {
        return;
    };
    if pairs.is_empty() {
        return;
    }
    for (name, value) in &pairs {
        push_winner(
            winners,
            order,
            name.clone(),
            WinnerValue::Tokens(value.clone()),
            key,
        );
    }
    // 简写会把它没写的长属性重置为初始值
    for longhand in longhands(&property) {
        if !pairs.iter().any(|(name, _)| name == longhand) {
            push_winner(
                winners,
                order,
                longhand.to_string(),
                WinnerValue::Initial,
                key,
            );
        }
    }
}

fn apply_winner(
    style: &mut ComputedStyle,
    parent: Option<&ComputedStyle>,
    property: &str,
    winner: &Winner,
    ctx: &StyleCtx,
) {
    match &winner.value {
        WinnerValue::Tokens(tokens) => {
            if let Some(keyword) = global_keyword(tokens) {
                apply_global(style, parent, property, keyword);
            } else if !style.apply_longhand(property, tokens, ctx) {
                set_extra(style, property, tokens.clone());
            }
        }
        WinnerValue::Initial => apply_global(style, parent, property, "initial"),
        WinnerValue::Unset => apply_global(style, parent, property, "unset"),
    }
}

fn global_keyword(tokens: &[Token]) -> Option<&'static str> {
    if tokens.len() != 1 {
        return None;
    }
    let Token::Ident(name) = &tokens[0] else {
        return None;
    };
    ["inherit", "initial", "unset", "revert", "revert-layer"]
        .iter()
        .find(|keyword| name.eq_ignore_ascii_case(keyword))
        .copied()
}

/// 全局关键字：inherit / initial / unset / revert（revert 按 unset 处理）。
fn apply_global(
    style: &mut ComputedStyle,
    parent: Option<&ComputedStyle>,
    property: &str,
    keyword: &str,
) {
    let inherit = match keyword {
        "inherit" => true,
        "initial" => false,
        // unset / revert / revert-layer
        _ => is_inherited(property),
    };
    if inherit {
        match parent {
            Some(parent) => {
                style.copy_field(property, parent);
                match parent.extra.iter().find(|(name, _)| name == property) {
                    Some((_, tokens)) => set_extra(style, property, tokens.clone()),
                    None => remove_extra(style, property),
                }
            }
            None => {
                style.reset_field(property);
                remove_extra(style, property);
            }
        }
    } else {
        style.reset_field(property);
        remove_extra(style, property);
    }
}

fn set_extra(style: &mut ComputedStyle, property: &str, tokens: Vec<Token>) {
    match style.extra.iter_mut().find(|(name, _)| name == property) {
        Some(slot) => slot.1 = tokens,
        None => style.extra.push((property.to_string(), tokens)),
    }
}

fn remove_extra(style: &mut ComputedStyle, property: &str) {
    style.extra.retain(|(name, _)| name != property);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::computed::{Display, LineHeight, Overflow};
    use crate::tree::Tree;
    use folio_css::parse_stylesheet;
    use folio_values::{Color, ColorValue, Length};

    fn parse_sheet(css: &str) -> (TokenTable, Stylesheet) {
        let (sheet, errors) = parse_stylesheet(css);
        assert!(errors.is_empty(), "{errors:?}");
        (TokenTable::default(), sheet)
    }

    fn single(css: &str, tag: &str, classes: &[&str]) -> (Tree, NodeId, Vec<StyledNode>) {
        let (tokens, sheet) = parse_sheet(css);
        let engine = StyleEngine::new(&tokens, &[&sheet]);
        let mut tree = Tree::new();
        let root = tree.element(tag);
        tree.classes(root, classes);
        tree.set_root(root);
        let styled = engine.compute(&tree, &Environment::default());
        (tree, root, styled)
    }

    #[test]
    fn specificity_then_order() {
        let (_, root, styled) = single(
            ".a { color: #ff0000 } .b { color: #00ff00 } .a.b { color: #0000ff }",
            "div",
            &["a", "b"],
        );
        assert_eq!(styled[root].style.color, Color::rgb(0, 0, 255));

        let (_, root, styled) = single(
            ".a { color: #ff0000 } .b { color: #00ff00 }",
            "div",
            &["a", "b"],
        );
        assert_eq!(styled[root].style.color, Color::rgb(0, 255, 0));
    }

    #[test]
    fn inline_and_important() {
        let (tokens, sheet) = parse_sheet(".a { color: #ff0000 } .b { color: #00ff00 !important }");
        let engine = StyleEngine::new(&tokens, &[&sheet]);
        let mut tree = Tree::new();
        let root = tree.element("div");
        tree.classes(root, &["a", "b"]);
        tree.set_style(root, "color: #0000ff");
        tree.set_root(root);
        let styled = engine.compute(&tree, &Environment::default());
        // 重要声明压过内联
        assert_eq!(styled[root].style.color, Color::rgb(0, 255, 0));

        let (tokens, sheet) = parse_sheet(".a { color: #ff0000 }");
        let engine = StyleEngine::new(&tokens, &[&sheet]);
        let mut tree = Tree::new();
        let root = tree.element("div");
        tree.classes(root, &["a"]);
        tree.set_style(root, "color: #0000ff");
        tree.set_root(root);
        let styled = engine.compute(&tree, &Environment::default());
        // 普通内联压过选择器
        assert_eq!(styled[root].style.color, Color::rgb(0, 0, 255));
    }

    #[test]
    fn ua_loses_to_author() {
        let (_, root, styled) = single(".a { display: flex }", "div", &["a"]);
        assert_eq!(styled[root].style.display, Display::Flex);
        let (_, root, styled) = single(".a { color: #ff0000 }", "div", &["a"]);
        assert_eq!(styled[root].style.display, Display::Block);
        let (_, root, styled) = single(".a { color: #ff0000 }", "span", &["a"]);
        assert_eq!(styled[root].style.display, Display::Inline);
        let (_, root, styled) = single(".a { color: #ff0000 }", "button", &["a"]);
        assert_eq!(styled[root].style.display, Display::InlineBlock);
        // UA 的按钮默认字号与 line-height
        assert_eq!(styled[root].style.font_size, 13.3333);
        assert_eq!(styled[root].style.line_height, LineHeight::Normal);
    }

    #[test]
    fn custom_properties_and_var() {
        let (tokens, sheet) = parse_sheet(
            ":root { --x: 10px } .a { width: var(--x); height: var(--missing, 5px) } .b { --x: 20px }",
        );
        let engine = StyleEngine::new(&tokens, &[&sheet]);
        let mut tree = Tree::new();
        let root = tree.element("div");
        tree.classes(root, &["a", "b"]);
        tree.set_root(root);
        let styled = engine.compute(&tree, &Environment::default());
        assert_eq!(styled[root].style.width, Length::Px(20.0));
        assert_eq!(styled[root].style.height, Length::Px(5.0));
        assert!(styled[root].style.custom.contains_key("--x"));
    }

    #[test]
    fn var_failure_is_unset() {
        let (tokens, sheet) = parse_sheet(".a { color: #ff0000 } .b { color: var(--nope) }");
        let engine = StyleEngine::new(&tokens, &[&sheet]);
        let mut tree = Tree::new();
        let parent = tree.element("div");
        tree.set_style(parent, "color: #123456");
        let child = tree.element("div");
        tree.classes(child, &["a", "b"]);
        tree.append(parent, child);
        tree.set_root(parent);
        let styled = engine.compute(&tree, &Environment::default());
        // 无效于计算值时按 unset：color 可继承 → 取父值
        assert_eq!(styled[child].style.color, Color::rgb(0x12, 0x34, 0x56));
    }

    #[test]
    fn shorthand_resets_missing_longhands() {
        let (_, root, styled) = single(
            ".a { background-color: #ff0000; background-image: linear-gradient(#000000, #ffffff) } .b { background: #00ff00 }",
            "div",
            &["a", "b"],
        );
        let style = &styled[root].style;
        assert_eq!(
            style.background_color,
            ColorValue::Rgba(Color::rgb(0, 255, 0))
        );
        assert!(style.bg_images.is_empty());
    }

    #[test]
    fn global_keywords() {
        let (tokens, sheet) = parse_sheet(
            ".p { color: #123456; width: 50px } .c { color: inherit; width: initial } .d { color: unset; width: unset }",
        );
        let engine = StyleEngine::new(&tokens, &[&sheet]);
        let mut tree = Tree::new();
        let parent = tree.element("div");
        tree.class(parent, "p");
        let inherit = tree.element("div");
        tree.class(inherit, "c");
        let unset = tree.element("div");
        tree.class(unset, "d");
        tree.append(parent, inherit);
        tree.append(parent, unset);
        tree.set_root(parent);
        let styled = engine.compute(&tree, &Environment::default());
        assert_eq!(styled[inherit].style.color, Color::rgb(0x12, 0x34, 0x56));
        assert_eq!(styled[inherit].style.width, Length::Auto);
        assert_eq!(styled[unset].style.color, Color::rgb(0x12, 0x34, 0x56));
        assert_eq!(styled[unset].style.width, Length::Auto);
    }

    #[test]
    fn pseudo_elements_need_content() {
        let (_, root, styled) = single(
            ".a::before { content: \"\"; width: 3px } .b::after { width: 5px }",
            "div",
            &["a", "b"],
        );
        let before = styled[root].before.as_ref().expect("::before 应生成盒子");
        assert_eq!(before.content.as_deref(), Some(""));
        assert_eq!(before.width, Length::Px(3.0));
        assert!(styled[root].after.is_none());
    }

    #[test]
    fn media_queries() {
        let (tokens, sheet) = parse_sheet(
            ".a { color: #ff0000 } @media (max-width: 900px) { .a { color: #00ff00 } } @media (prefers-reduced-motion: reduce) { .a { color: #0000ff } } @media print { .a { color: #ffff00 } }",
        );
        let engine = StyleEngine::new(&tokens, &[&sheet]);
        let mut tree = Tree::new();
        let root = tree.element("div");
        tree.class(root, "a");
        tree.set_root(root);

        let wide = engine.compute(&tree, &Environment::default());
        assert_eq!(wide[root].style.color, Color::rgb(255, 0, 0));

        let narrow = engine.compute(
            &tree,
            &Environment {
                viewport_width: 800.0,
                ..Environment::default()
            },
        );
        assert_eq!(narrow[root].style.color, Color::rgb(0, 255, 0));

        let reduced = engine.compute(
            &tree,
            &Environment {
                prefers_reduced_motion: true,
                ..Environment::default()
            },
        );
        assert_eq!(reduced[root].style.color, Color::rgb(0, 0, 255));

        let print = engine.compute(
            &tree,
            &Environment {
                print: true,
                ..Environment::default()
            },
        );
        assert_eq!(print[root].style.color, Color::rgb(255, 255, 0));
    }

    #[test]
    fn text_nodes_inherit() {
        let (tokens, sheet) = parse_sheet(".a { color: #123456; font-size: 20px }");
        let engine = StyleEngine::new(&tokens, &[&sheet]);
        let mut tree = Tree::new();
        let root = tree.element("div");
        tree.class(root, "a");
        let text = tree.text("文本");
        tree.append(root, text);
        tree.set_root(root);
        let styled = engine.compute(&tree, &Environment::default());
        assert_eq!(styled[text].style.color, Color::rgb(0x12, 0x34, 0x56));
        assert_eq!(styled[text].style.font_size, 20.0);
        assert!(styled[text].before.is_none());
    }

    #[test]
    fn folio_card_matches_reference_tokens() {
        let engine = StyleEngine::folio();
        let mut tree = Tree::new();
        let html = tree.element("html");
        let body = tree.element("body");
        tree.class(body, "f-body");
        let card = tree.element("div");
        tree.classes(card, &["f-card", "f-card--accent"]);
        let main = tree.element("div");
        tree.class(main, "f-card__main");
        let title = tree.element("div");
        tree.class(title, "f-card__title");
        let name = tree.element("span");
        tree.class(name, "f-card__name");
        let name_text = tree.text("香港 01");
        let meta = tree.element("div");
        tree.class(meta, "f-card__meta");
        let badge = tree.element("span");
        tree.classes(badge, &["f-badge", "f-badge--success"]);
        let side = tree.element("div");
        tree.class(side, "f-card__side");
        let value = tree.element("div");
        tree.class(value, "f-value");
        let button = tree.element("button");
        tree.classes(button, &["f-btn", "f-btn--primary"]);

        tree.append(html, body);
        tree.append(body, card);
        tree.append(card, main);
        tree.append(main, title);
        tree.append(title, name);
        tree.append(name, name_text);
        tree.append(main, meta);
        tree.append(meta, badge);
        tree.append(card, side);
        tree.append(side, value);
        tree.append(card, button);
        tree.set_root(html);

        let styled = engine.compute(&tree, &Environment::default());

        let body_style = &styled[body].style;
        assert_eq!(body_style.font_size, 13.0);
        assert_eq!(body_style.line_height, LineHeight::Multiplier(1.55));
        assert_eq!(body_style.color, Color::rgb(0x16, 0x20, 0x2e));
        assert_eq!(body_style.overflow_y, Overflow::Hidden);

        let card_style = &styled[card].style;
        assert_eq!(card_style.display, Display::Flex);
        assert_eq!(card_style.border_radius.top_left, Length::Px(16.0));
        assert_eq!(card_style.border_width.top, 1.0);
        assert_eq!(card_style.padding.top, Length::Px(12.0));
        assert_eq!(card_style.padding.right, Length::Px(14.0));
        assert_eq!(card_style.padding.left, Length::Px(16.0));
        assert_eq!(card_style.box_shadow.len(), 2);
        assert_eq!(
            card_style.background_color,
            ColorValue::Rgba(Color::rgb(255, 255, 255))
        );
        assert!(
            matches!(
                &card_style.transition_property,
                crate::computed::TransitionProperty::List(names)
                    if names == &["box-shadow", "transform", "border-color"]
            ),
            "transition 应解析成类型化字段：{:?}",
            card_style.transition_property
        );
        assert_eq!(card_style.transition_duration.len(), 3);
        assert!((card_style.transition_duration[0] - 0.22).abs() < 1e-6);

        // 左侧强调条：伪元素 + 绝对定位 + 令牌渐变
        let accent = styled[card].before.as_ref().expect("强调条应生成盒子");
        assert_eq!(accent.content.as_deref(), Some(""));
        assert_eq!(accent.position, crate::computed::Position::Absolute);
        assert_eq!(accent.width, Length::Px(3.0));
        assert_eq!(accent.top, Length::Px(14.0));
        assert_eq!(accent.bg_images.len(), 1);

        let name_style = &styled[name].style;
        assert_eq!(name_style.font_size, 13.5);
        assert_eq!(name_style.font_weight, 650);
        assert_eq!(name_style.letter_spacing, 0.1);

        let badge_style = &styled[badge].style;
        assert_eq!(badge_style.display, Display::InlineFlex);
        assert_eq!(badge_style.height, Length::Px(20.0));
        assert_eq!(badge_style.font_weight, 700);

        let value_style = &styled[value].style;
        assert!(value_style.font_tabular);
        assert_eq!(value_style.font_weight, 650);

        let button_style = &styled[button].style;
        assert_eq!(button_style.display, Display::InlineFlex);
        assert_eq!(button_style.height, Length::Px(38.0));
        assert_eq!(button_style.bg_images.len(), 1, "主按钮应带品牌渐变");
        assert_eq!(button_style.box_shadow.len(), 1);
        // 悬停光泽伪元素
        assert!(styled[button].after.is_some());
        // 文本节点继承宿主样式
        assert_eq!(styled[name_text].style.font_size, 13.5);
    }

    #[test]
    fn theme_and_density_scope() {
        let engine = StyleEngine::folio();
        let mut tree = Tree::new();
        let html = tree.element("html");
        tree.set_attr(html, "data-folio-theme", "dark");
        tree.set_attr(html, "data-f-density", "compact");
        let body = tree.element("body");
        tree.class(body, "f-body");
        let card = tree.element("div");
        tree.class(card, "f-card");
        tree.append(html, body);
        tree.append(body, card);
        tree.set_root(html);

        let styled = engine.compute(&tree, &Environment::default());
        // 深色表面
        assert_eq!(
            styled[card].style.background_color,
            ColorValue::Rgba(Color::rgb(0x14, 0x1c, 0x28))
        );
        // compact 间距
        assert_eq!(styled[card].style.padding.top, Length::Px(8.0));
        assert_eq!(styled[body].style.font_size, 12.0);
    }
}
