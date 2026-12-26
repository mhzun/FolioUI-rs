//! folio-html：开发期 HTML 子集解析器。
//!
//! 把 `reference/` 下的原版 demo 页解析成 [`folio_style::Tree`]，供像素 / 几何回归使用。
//! 目标不是完整实现 HTML5，而是**树形状与 Chromium 一致**：子节点顺序、隐式闭合标签、
//! html / head / body 三件套都要对。空白折叠与行内格式化属于布局层，文本节点内容原样保留，
//! 只做输入流预处理（去掉开头 BOM、CRLF / CR 统一成 LF）。
//!
//! 覆盖范围：
//! - 空元素、原始文本 / RCDATA 元素、三种属性引号写法，`>` 出现在引号内不算标签结束；
//! - 注释 / DOCTYPE / 处理指令 / CDATA 跳过，具名实体子集与全部数字实体解码；
//! - `p` / `li` / `dt` / `dd` / `option` / `optgroup` 与表格的隐式闭合；
//! - 未知或不匹配的结束标签直接忽略（不报错、不改结构）。
//!
//! 明确不实现：foster parenting、格式化元素重建、采纳代理算法、隐式 `tbody`、
//! `<template>` / `<noscript>` 的特殊处理。

mod builder;
mod entities;
mod tokenizer;

pub use builder::parse;

#[cfg(test)]
mod tests {
    use super::*;
    use folio_style::{Node, NodeId, Tree};

    /// 内嵌的原版 demo 页快照（只读事实源）。
    const DEMO: &str = include_str!("../../../reference/demo-index.html");
    /// 内嵌的原版布局检查页快照（只读事实源）。
    const LAYOUT_CHECK: &str = include_str!("../../../reference/layout-check.html");

    /// 元素子节点的标签名序列。
    fn tags(tree: &Tree, id: NodeId) -> Vec<String> {
        tree.element_children(id)
            .map(|child| tree.node(child).tag.clone())
            .collect()
    }

    /// 先序找第一个满足条件的元素。
    fn find(tree: &Tree, pred: impl Fn(&Node) -> bool) -> NodeId {
        let mut found = None;
        tree.walk(|id| {
            if found.is_none() && tree.is_element(id) && pred(tree.node(id)) {
                found = Some(id);
            }
        });
        found.unwrap_or_else(|| panic!("找不到满足条件的元素"))
    }

    /// 按 `id` 属性找元素。
    fn find_id(tree: &Tree, id: &str) -> NodeId {
        find(tree, |node| node.id.as_deref() == Some(id))
    }

    /// 元素节点总数。
    fn element_count(tree: &Tree) -> usize {
        let mut count = 0;
        tree.walk(|id| {
            if tree.is_element(id) {
                count += 1;
            }
        });
        count
    }

    #[test]
    fn demo_index_shape_matches_chromium() {
        let tree = parse(DEMO);
        let root = tree.root().expect("必须有根");
        assert_eq!(tree.node(root).tag, "html");
        assert_eq!(tags(&tree, root), vec!["head", "body"]);

        let body = tree.element_children(root).nth(1).expect("body");
        let app = tree.element_children(body).next().expect("body 的第一个元素子节点");
        assert_eq!(tree.node(app).tag, "div");
        assert_eq!(tree.node(app).classes, vec!["demo-app"]);

        let app_children: Vec<NodeId> = tree.element_children(app).collect();
        assert_eq!(tags(&tree, app), vec!["header", "div"]);
        assert_eq!(tree.node(app_children[0]).classes, vec!["demo-top"]);
        assert_eq!(tree.node(app_children[1]).classes, vec!["demo-body"]);

        // nav#nav：标题 p 之后是 6 个 <a>，再往后又是标题 p
        let nav = find_id(&tree, "nav");
        assert_eq!(tree.node(nav).tag, "nav");
        let nav_children: Vec<NodeId> = tree.element_children(nav).collect();
        let title = nav_children[0];
        assert_eq!(tree.node(title).tag, "p");
        assert_eq!(tree.node(title).classes, vec!["demo-nav-title"]);
        assert_eq!(tree.node(tree.children(title)[0]).text, "骨架");
        let after: Vec<&str> = nav_children[1..7]
            .iter()
            .map(|&id| tree.node(id).tag.as_str())
            .collect();
        assert_eq!(after, vec!["a"; 6]);
        assert_eq!(tree.node(nav_children[7]).tag, "p");

        // section#shell：p.demo-desc 的下一个元素兄弟是 div.demo-shell（不是子节点）
        let section = find_id(&tree, "shell");
        assert_eq!(tree.node(section).tag, "section");
        let shell = find(&tree, |node| node.classes.iter().any(|c| c == "demo-shell"));
        assert_eq!(tree.parent(shell), Some(section));
        let desc = tree
            .prev_element_sibling(shell)
            .expect("demo-shell 之前应有 demo-desc");
        assert_eq!(tree.node(desc).tag, "p");
        assert_eq!(tree.node(desc).classes, vec!["demo-desc"]);
        assert!(tree.element_children(desc).next().is_none());

        // class 属性被拆成多个类
        let swatches = find_id(&tree, "swatches");
        let first = tree.element_children(swatches).next().expect("swatch");
        assert_eq!(tree.node(first).classes, vec!["demo-swatch", "is-active"]);
        let accent = find(&tree, |node| node.tag == "article" && node.classes.len() == 3);
        assert_eq!(
            tree.node(accent).classes,
            vec!["f-card", "f-card--accent", "f-card--hover"]
        );

        let elements = element_count(&tree);
        println!("demo-index.html 元素节点数：{elements}");
        assert_eq!(elements, 763);
    }

    #[test]
    fn layout_check_parses() {
        let tree = parse(LAYOUT_CHECK);
        let root = tree.root().expect("必须有根");
        assert_eq!(tree.node(root).tag, "html");
        assert_eq!(tags(&tree, root), vec!["head", "body"]);

        let elements = element_count(&tree);
        println!("layout-check.html 元素节点数：{elements}");
        assert_eq!(elements, 103);
    }
}
