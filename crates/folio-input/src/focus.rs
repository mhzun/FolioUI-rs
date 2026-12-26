//! 焦点：可聚焦判定、Tab 顺序、focus-visible。
//!
//! 规则与浏览器一致：
//!
//! - `tabindex` 属性存在即可聚焦（负值只能脚本聚焦，不进 Tab 序列）；
//! - `a[href]`、`button`、`input`、`select`、`textarea`、`summary`、`[contenteditable]` 天然可聚焦；
//! - `disabled` 或 `display: none` 不可聚焦；
//! - Tab 顺序：正 `tabindex` 按值升序在前（同值按文档顺序），其余按文档顺序。

use folio_style::computed::Display;
use folio_style::{NodeId, StyledNode, Tree};

/// 元素的 `tabindex`（没有该属性时为 `None`）。
pub fn tab_index(tree: &Tree, node: NodeId) -> Option<i32> {
    tree.attr(node, "tabindex")?.trim().parse().ok()
}

/// 是否可聚焦。
pub fn is_focusable(tree: &Tree, styled: &[StyledNode], node: NodeId) -> bool {
    if !tree.is_element(node) {
        return false;
    }
    if tree.attr(node, "disabled").is_some() || tree.node(node).state.disabled {
        return false;
    }
    if styled
        .get(node)
        .is_some_and(|entry| entry.style.display == Display::None)
    {
        return false;
    }
    if tab_index(tree, node).is_some() {
        return true;
    }
    let tag = tree.node(node).tag.to_ascii_lowercase();
    match tag.as_str() {
        "a" | "area" => tree.attr(node, "href").is_some(),
        "button" | "input" | "select" | "textarea" | "summary" => true,
        _ => tree
            .attr(node, "contenteditable")
            .is_some_and(|value| value != "false"),
    }
}

/// 是否在 Tab 序列里。
pub fn is_tabbable(tree: &Tree, styled: &[StyledNode], node: NodeId) -> bool {
    is_focusable(tree, styled, node) && tab_index(tree, node).is_none_or(|value| value >= 0)
}

/// Tab 顺序（正 `tabindex` 在前，其余按文档顺序）。
pub fn tab_order(tree: &Tree, styled: &[StyledNode]) -> Vec<NodeId> {
    let mut positive: Vec<(i32, usize, NodeId)> = Vec::new();
    let mut normal: Vec<NodeId> = Vec::new();
    let mut order = 0usize;
    tree.walk(|id| {
        order += 1;
        if !is_tabbable(tree, styled, id) {
            return;
        }
        match tab_index(tree, id) {
            Some(value) if value > 0 => positive.push((value, order, id)),
            _ => normal.push(id),
        }
    });
    positive.sort_by_key(|(value, order, _)| (*value, *order));
    positive
        .into_iter()
        .map(|(_, _, id)| id)
        .chain(normal)
        .collect()
}

/// 下一个（`backwards = false`）或上一个焦点。
///
/// `current` 为 `None` 时从头（或从尾）开始；到头 / 到尾后回绕。
pub fn next_focus(
    tree: &Tree,
    styled: &[StyledNode],
    current: Option<NodeId>,
    backwards: bool,
) -> Option<NodeId> {
    let order = tab_order(tree, styled);
    if order.is_empty() {
        return None;
    }
    let position = current.and_then(|id| order.iter().position(|candidate| *candidate == id));
    let next = match (position, backwards) {
        (None, false) => 0,
        (None, true) => order.len() - 1,
        (Some(index), false) => (index + 1) % order.len(),
        (Some(index), true) => (index + order.len() - 1) % order.len(),
    };
    Some(order[next])
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_style::computed::ComputedStyle;

    fn styled_node(display: Display) -> StyledNode {
        StyledNode {
            style: ComputedStyle {
                display,
                ..ComputedStyle::default()
            },
            before: None,
            after: None,
            placeholder: None,
            swatch_wrapper: None,
            swatch: None,
        }
    }

    fn scene() -> (Tree, Vec<StyledNode>) {
        let mut tree = Tree::new();
        let root = tree.element("div");
        let link = tree.element("a");
        tree.set_attr(link, "href", "#");
        let button = tree.element("button");
        let disabled = tree.element("button");
        tree.set_attr(disabled, "disabled", "");
        let input = tree.element("input");
        tree.set_attr(input, "tabindex", "2");
        let hidden = tree.element("button");
        let span = tree.element("span");
        tree.append(root, link);
        tree.append(root, button);
        tree.append(root, disabled);
        tree.append(root, input);
        tree.append(root, hidden);
        tree.append(root, span);
        tree.set_root(root);

        let styled = vec![
            styled_node(Display::Block),
            styled_node(Display::Inline),
            styled_node(Display::InlineBlock),
            styled_node(Display::InlineBlock),
            styled_node(Display::InlineBlock),
            styled_node(Display::None),
            styled_node(Display::Inline),
        ];
        (tree, styled)
    }

    #[test]
    fn focusable_and_tabbable() {
        let (tree, styled) = scene();
        assert!(is_focusable(&tree, &styled, 1), "a[href] 可聚焦");
        assert!(is_focusable(&tree, &styled, 2), "button 可聚焦");
        assert!(!is_focusable(&tree, &styled, 3), "disabled 不可聚焦");
        assert!(is_focusable(&tree, &styled, 4), "tabindex 可聚焦");
        assert!(!is_focusable(&tree, &styled, 5), "display:none 不可聚焦");
        assert!(!is_focusable(&tree, &styled, 6), "span 不可聚焦");
        // 负 tabindex 可聚焦但不在 Tab 序列
        let mut tree = tree;
        tree.set_attr(2, "tabindex", "-1");
        assert!(is_focusable(&tree, &styled, 2));
        assert!(!is_tabbable(&tree, &styled, 2));
    }

    #[test]
    fn tab_order_puts_positive_tabindex_first() {
        let (tree, styled) = scene();
        // 文档顺序：1(a) 2(button) 4(input, tabindex=2)
        assert_eq!(tab_order(&tree, &styled), vec![4, 1, 2]);
    }

    #[test]
    fn next_focus_wraps_in_both_directions() {
        let (tree, styled) = scene();
        assert_eq!(next_focus(&tree, &styled, None, false), Some(4));
        assert_eq!(next_focus(&tree, &styled, None, true), Some(2));
        assert_eq!(next_focus(&tree, &styled, Some(4), false), Some(1));
        assert_eq!(next_focus(&tree, &styled, Some(1), false), Some(2));
        assert_eq!(next_focus(&tree, &styled, Some(2), false), Some(4), "末尾回绕");
        assert_eq!(next_focus(&tree, &styled, Some(4), true), Some(2), "开头回绕");
        // 不在序列里的节点：从头开始
        assert_eq!(next_focus(&tree, &styled, Some(6), false), Some(4));
    }

    #[test]
    fn empty_tree_has_no_focus() {
        let tree = Tree::new();
        assert_eq!(next_focus(&tree, &[], None, false), None);
    }
}
