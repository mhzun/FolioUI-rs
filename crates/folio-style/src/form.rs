//! 表单控件的阴影 DOM 语义。
//!
//! Chromium 给 `<input>` / `<textarea>` 生成内部阴影树，本引擎按同样的规则决定
//! 哪些内部盒需要生成：
//!
//! - `::placeholder`：宿主带 `placeholder` 属性且当前没有值时才渲染；
//! - `input[type=color]`：内部固定是 `::-webkit-color-swatch-wrapper` 包一个
//!   `::-webkit-color-swatch`，色块背景取 `value` 属性。

use crate::tree::{NodeId, Tree};

/// 是否为取色器（`input[type="color"]`）。
pub fn is_color_input(tree: &Tree, node: NodeId) -> bool {
    if node >= tree.len() || !tree.is_element(node) {
        return false;
    }
    tree.node(node).tag == "input"
        && tree
            .attr(node, "type")
            .is_some_and(|kind| kind.eq_ignore_ascii_case("color"))
}

/// 应当渲染的占位符文本；不渲染时返回 `None`。
///
/// `<input>` 的值来自 `value` 属性，`<textarea>` 的值来自它的文本内容，
/// 两者非空时都不显示占位符。
pub fn placeholder_text(tree: &Tree, node: NodeId) -> Option<&str> {
    if node >= tree.len() || !tree.is_element(node) {
        return None;
    }
    let tag = tree.node(node).tag.as_str();
    if !matches!(tag, "input" | "textarea") {
        return None;
    }
    let text = tree.attr(node, "placeholder")?;
    if text.is_empty() {
        return None;
    }
    let has_value = if tag == "textarea" {
        tree.children(node)
            .iter()
            .any(|&child| !tree.is_element(child) && !tree.node(child).text.trim().is_empty())
    } else {
        tree.attr(node, "value").is_some_and(|value| !value.is_empty())
    };
    (!has_value).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn color_input(tree: &mut Tree) -> NodeId {
        let node = tree.element("input");
        tree.set_attr(node, "type", "color");
        node
    }

    #[test]
    fn color_input_needs_type_color() {
        let mut tree = Tree::new();
        let node = color_input(&mut tree);
        assert!(is_color_input(&tree, node));

        tree.set_attr(node, "type", "COLOR");
        assert!(is_color_input(&tree, node));

        tree.set_attr(node, "type", "text");
        assert!(!is_color_input(&tree, node));

        let text = tree.element("input");
        assert!(!is_color_input(&tree, text));
        // 文本节点与越界 id 都不会 panic。
        let text_node = tree.text("x");
        assert!(!is_color_input(&tree, text_node));
        assert!(!is_color_input(&tree, tree.len() + 10));
    }

    #[test]
    fn placeholder_only_without_value() {
        let mut tree = Tree::new();
        let input = tree.element("input");
        tree.set_attr(input, "placeholder", "搜索…");
        assert_eq!(placeholder_text(&tree, input), Some("搜索…"));

        tree.set_attr(input, "value", "已有内容");
        assert_eq!(placeholder_text(&tree, input), None);

        tree.set_attr(input, "value", "");
        assert_eq!(placeholder_text(&tree, input), Some("搜索…"));

        let empty = tree.element("input");
        tree.set_attr(empty, "placeholder", "");
        assert_eq!(placeholder_text(&tree, empty), None);

        let textarea = tree.element("textarea");
        tree.set_attr(textarea, "placeholder", "支持纵向拉伸");
        assert_eq!(placeholder_text(&tree, textarea), Some("支持纵向拉伸"));
        let content = tree.text("已填写");
        tree.append(textarea, content);
        assert_eq!(placeholder_text(&tree, textarea), None);

        let div = tree.element("div");
        tree.set_attr(div, "placeholder", "不生效");
        assert_eq!(placeholder_text(&tree, div), None);
        assert_eq!(placeholder_text(&tree, tree.len() + 10), None);
    }
}
