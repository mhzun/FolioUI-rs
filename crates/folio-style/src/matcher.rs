//! 选择器匹配。

use crate::tree::{NodeId, Tree};
use folio_css::{AttrOp, AttributeSelector, Combinator, Compound, PseudoClass, PseudoElement, Selector};

/// 元素是否匹配选择器。
///
/// `pseudo` 指定伪元素：匹配元素本身时传 `None`，匹配 `::before` / `::after` 时传对应伪元素。
pub fn matches(
    tree: &Tree,
    node: NodeId,
    selector: &Selector,
    pseudo: Option<&PseudoElement>,
) -> bool {
    if !tree.is_element(node) {
        return false;
    }
    if selector.pseudo_element.as_ref() != pseudo {
        return false;
    }
    let Some(last) = selector.parts.len().checked_sub(1) else {
        return false;
    };
    if !matches_compound(tree, node, &selector.parts[last]) {
        return false;
    }
    matches_from(tree, node, selector, last)
}

fn matches_from(tree: &Tree, node: NodeId, selector: &Selector, index: usize) -> bool {
    if index == 0 {
        return true;
    }
    let combinator = selector.combinators[index - 1];
    let compound = &selector.parts[index - 1];
    let step = |candidate: NodeId| {
        matches_compound(tree, candidate, compound)
            && matches_from(tree, candidate, selector, index - 1)
    };
    match combinator {
        Combinator::Descendant => {
            let mut current = tree.parent(node);
            while let Some(ancestor) = current {
                if step(ancestor) {
                    return true;
                }
                current = tree.parent(ancestor);
            }
            false
        }
        Combinator::Child => tree.parent(node).is_some_and(step),
        Combinator::NextSibling => tree.prev_element_sibling(node).is_some_and(step),
        Combinator::SubsequentSibling => {
            let mut current = tree.prev_element_sibling(node);
            while let Some(sibling) = current {
                if step(sibling) {
                    return true;
                }
                current = tree.prev_element_sibling(sibling);
            }
            false
        }
    }
}

/// 复合选择器（无组合子）是否匹配元素。
pub fn matches_compound(tree: &Tree, node: NodeId, compound: &Compound) -> bool {
    if !tree.is_element(node) {
        return false;
    }
    let data = tree.node(node);
    if let Some(tag) = &compound.tag {
        if tag != "*" && !tag.eq_ignore_ascii_case(&data.tag) {
            return false;
        }
    }
    if let Some(id) = &compound.id {
        if data.id.as_deref() != Some(id.as_str()) {
            return false;
        }
    }
    for class in &compound.classes {
        if !data.classes.iter().any(|c| c == class) {
            return false;
        }
    }
    for attr in &compound.attributes {
        if !matches_attribute(tree, node, attr) {
            return false;
        }
    }
    compound
        .pseudos
        .iter()
        .all(|pseudo| matches_pseudo(tree, node, pseudo))
}

fn matches_attribute(tree: &Tree, node: NodeId, attr: &AttributeSelector) -> bool {
    let Some(value) = tree.attr(node, &attr.name) else {
        return false;
    };
    let (Some(op), Some(expected)) = (attr.op, attr.value.as_deref()) else {
        // `[hidden]` 这类只看属性是否存在
        return attr.op.is_none();
    };
    if attr.case_insensitive {
        return compare_attr(op, &value.to_ascii_lowercase(), &expected.to_ascii_lowercase());
    }
    compare_attr(op, value, expected)
}

fn compare_attr(op: AttrOp, value: &str, expected: &str) -> bool {
    match op {
        AttrOp::Equal => value == expected,
        AttrOp::Includes => value.split_whitespace().any(|word| word == expected),
        AttrOp::DashMatch => {
            value == expected
                || (value.len() > expected.len()
                    && value.starts_with(expected)
                    && value.as_bytes()[expected.len()] == b'-')
        }
        AttrOp::Prefix => !expected.is_empty() && value.starts_with(expected),
        AttrOp::Suffix => !expected.is_empty() && value.ends_with(expected),
        AttrOp::Substring => !expected.is_empty() && value.contains(expected),
    }
}

fn matches_pseudo(tree: &Tree, node: NodeId, pseudo: &PseudoClass) -> bool {
    let state = tree.node(node).state;
    match pseudo {
        PseudoClass::Hover => state.hover,
        PseudoClass::Active => state.active,
        PseudoClass::Focus => state.focus,
        PseudoClass::FocusVisible => state.focus_visible,
        PseudoClass::FocusWithin => state.focus || subtree_has_focus(tree, node),
        PseudoClass::Disabled => state.disabled,
        PseudoClass::Checked => state.checked,
        PseudoClass::Root => tree.parent(node).is_none(),
        PseudoClass::LastChild => is_edge_element_child(tree, node, false),
        PseudoClass::FirstChild => is_edge_element_child(tree, node, true),
        PseudoClass::Not(args) => !args.iter().any(|c| matches_compound(tree, node, c)),
        PseudoClass::Where(args) | PseudoClass::Is(args) => {
            args.iter().any(|c| matches_compound(tree, node, c))
        }
        PseudoClass::Other(_) => false,
    }
}

fn subtree_has_focus(tree: &Tree, node: NodeId) -> bool {
    let mut stack: Vec<NodeId> = tree.children(node).to_vec();
    while let Some(id) = stack.pop() {
        if tree.is_element(id) && tree.node(id).state.focus {
            return true;
        }
        stack.extend_from_slice(tree.children(id));
    }
    false
}

fn is_edge_element_child(tree: &Tree, node: NodeId, first: bool) -> bool {
    let Some(parent) = tree.parent(node) else {
        return false;
    };
    let mut elements = tree.element_children(parent);
    if first {
        elements.next() == Some(node)
    } else {
        elements.last() == Some(node)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::Tree;
    use folio_css::parse_stylesheet;

    fn tree() -> (Tree, NodeId, NodeId, NodeId) {
        let mut tree = Tree::new();
        let root = tree.element("div");
        tree.classes(root, &["f-workspace"]);
        tree.set_attr(root, "data-pane", "left");
        let card = tree.element("div");
        tree.classes(card, &["f-card", "f-card--accent"]);
        let button = tree.element("button");
        tree.classes(button, &["f-btn", "f-btn--primary"]);
        tree.append(root, card);
        tree.append(card, button);
        tree.set_root(root);
        (tree, root, card, button)
    }

    fn selector(css: &str) -> Selector {
        let (sheet, _) = parse_stylesheet(&format!("{css} {{ color: red }}"));
        sheet.rules[0].selectors[0].clone()
    }

    #[test]
    fn matches_compound_and_combinators() {
        let (tree, root, card, button) = tree();
        assert!(matches(&tree, card, &selector(".f-card"), None));
        assert!(matches(&tree, card, &selector("div.f-card.f-card--accent"), None));
        assert!(matches(&tree, button, &selector(".f-card .f-btn"), None));
        assert!(matches(&tree, button, &selector(".f-card > .f-btn"), None));
        assert!(!matches(&tree, button, &selector(".f-workspace > .f-btn"), None));
        assert!(matches(&tree, card, &selector("[data-pane=\"left\"] .f-card"), None));
        assert!(matches(&tree, root, &selector(":root"), None));
        assert!(!matches(&tree, card, &selector(":root"), None));
    }

    #[test]
    fn pseudo_elements_and_states() {
        let (mut tree, _root, card, button) = tree();
        assert!(!matches(&tree, card, &selector(".f-card::before"), None));
        assert!(matches(
            &tree,
            card,
            &selector(".f-card::before"),
            Some(&PseudoElement::Before)
        ));
        assert!(!matches(&tree, card, &selector(".f-card::before"), Some(&PseudoElement::After)));

        assert!(!matches(&tree, button, &selector(".f-btn:hover"), None));
        tree.node_mut(button).state.hover = true;
        assert!(matches(&tree, button, &selector(".f-btn:hover"), None));
        tree.node_mut(button).state.hover = false;
        tree.node_mut(button).state.focus = true;
        assert!(matches(&tree, card, &selector(".f-card:focus-within"), None));
    }

    #[test]
    fn structural_and_functional_pseudos() {
        let (tree, root, card, button) = tree();
        assert!(matches(&tree, button, &selector(".f-card > :last-child"), None));
        // card 是 root 的唯一子元素 → 是 :last-child
        assert!(matches(&tree, card, &selector(".f-workspace > :last-child"), None));
        assert!(!matches(&tree, card, &selector(".f-workspace > :not(:last-child)"), None));
        assert!(matches(
            &tree,
            button,
            &selector(":where(a, button, input, select, textarea, summary, [tabindex])"),
            None
        ));
        assert!(matches(&tree, root, &selector("[data-pane]"), None));
        assert!(!matches(&tree, card, &selector("[data-pane]"), None));
    }
}
