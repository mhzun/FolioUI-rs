//! 节点树：元素 / 文本节点与交互状态。
//!
//! 树是只读样式计算的输入：节点在构建期填充，之后由样式引擎、布局与绘制共享。

use folio_css::{parse_declaration_list, Declaration};

pub type NodeId = usize;

/// 元素交互状态（伪类来源）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct State {
    pub hover: bool,
    pub active: bool,
    pub focus: bool,
    pub focus_visible: bool,
    pub disabled: bool,
    pub checked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Element,
    Text,
}

#[derive(Debug, Clone)]
pub struct Node {
    pub kind: NodeKind,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    /// 标签名（小写）；文本节点为空。
    pub tag: String,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<(String, String)>,
    /// 文本节点内容。
    pub text: String,
    /// `style` 属性。
    pub inline_style: Vec<Declaration>,
    pub state: State,
}

impl Node {
    fn element(tag: &str) -> Self {
        Self {
            kind: NodeKind::Element,
            parent: None,
            children: Vec::new(),
            tag: tag.to_ascii_lowercase(),
            id: None,
            classes: Vec::new(),
            attrs: Vec::new(),
            text: String::new(),
            inline_style: Vec::new(),
            state: State::default(),
        }
    }

    fn text_node(content: &str) -> Self {
        Self {
            kind: NodeKind::Text,
            text: content.to_string(),
            ..Self::element("")
        }
    }
}

/// 节点树（数组索引即 [`NodeId`]）。
#[derive(Debug, Default)]
pub struct Tree {
    nodes: Vec<Node>,
    root: Option<NodeId>,
}

impl Tree {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn element(&mut self, tag: &str) -> NodeId {
        self.nodes.push(Node::element(tag));
        self.nodes.len() - 1
    }

    pub fn text(&mut self, content: &str) -> NodeId {
        self.nodes.push(Node::text_node(content));
        self.nodes.len() - 1
    }

    /// 把 `child` 挂到 `parent` 末尾。
    pub fn append(&mut self, parent: NodeId, child: NodeId) {
        self.nodes[parent].children.push(child);
        self.nodes[child].parent = Some(parent);
    }

    /// 在 `parent` 的第 `index` 个位置插入子节点（越界时追加到末尾）。
    pub fn insert_at(&mut self, parent: NodeId, index: usize, child: NodeId) {
        let at = index.min(self.nodes[parent].children.len());
        self.nodes[parent].children.insert(at, child);
        self.nodes[child].parent = Some(parent);
    }

    /// 摘掉 `parent` 下的 `child`（节点本身保留，可重新挂载）。
    pub fn remove_child(&mut self, parent: NodeId, child: NodeId) -> bool {
        let children = &mut self.nodes[parent].children;
        let Some(at) = children.iter().position(|&c| c == child) else {
            return false;
        };
        children.remove(at);
        self.nodes[child].parent = None;
        true
    }

    /// 清空 `parent` 的所有子节点（节点本身保留，可重新挂载）。
    pub fn clear_children(&mut self, parent: NodeId) {
        let children = std::mem::take(&mut self.nodes[parent].children);
        for child in children {
            self.nodes[child].parent = None;
        }
    }

    pub fn set_root(&mut self, node: NodeId) {
        self.root = Some(node);
    }

    pub fn root(&self) -> Option<NodeId> {
        self.root
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }

    pub fn node_mut(&mut self, id: NodeId) -> &mut Node {
        &mut self.nodes[id]
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].parent
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.nodes[id].children
    }

    pub fn is_element(&self, id: NodeId) -> bool {
        self.nodes[id].kind == NodeKind::Element
    }

    pub fn attr(&self, id: NodeId, name: &str) -> Option<&str> {
        self.nodes[id]
            .attrs
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub fn has_class(&self, id: NodeId, class: &str) -> bool {
        self.nodes[id].classes.iter().any(|c| c == class)
    }

    /// 前一个**元素**兄弟（CSS 兄弟组合子只看元素）。
    pub fn prev_element_sibling(&self, id: NodeId) -> Option<NodeId> {
        let parent = self.nodes[id].parent?;
        let siblings = &self.nodes[parent].children;
        let index = siblings.iter().position(|&c| c == id)?;
        siblings[..index]
            .iter()
            .rev()
            .copied()
            .find(|&c| self.is_element(c))
    }

    /// 元素子节点迭代。
    pub fn element_children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.nodes[id]
            .children
            .iter()
            .copied()
            .filter(|&c| self.is_element(c))
    }

    pub fn class(&mut self, id: NodeId, class: &str) -> &mut Self {
        if !self.has_class(id, class) {
            self.nodes[id].classes.push(class.to_string());
        }
        self
    }

    pub fn classes(&mut self, id: NodeId, classes: &[&str]) -> &mut Self {
        for class in classes {
            self.class(id, class);
        }
        self
    }

    pub fn set_attr(&mut self, id: NodeId, name: &str, value: &str) -> &mut Self {
        let node = &mut self.nodes[id];
        if let Some(slot) = node
            .attrs
            .iter_mut()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
        {
            slot.1 = value.to_string();
        } else {
            node.attrs.push((name.to_string(), value.to_string()));
        }
        self
    }

    /// 设置 `style` 属性（解析失败的部分被忽略，与浏览器一致）。
    pub fn set_style(&mut self, id: NodeId, css: &str) -> &mut Self {
        let (declarations, _errors) = parse_declaration_list(css);
        self.nodes[id].inline_style = declarations;
        self
    }

    /// 移除一个属性；返回是否真的移除了。
    pub fn remove_attr(&mut self, id: NodeId, name: &str) -> bool {
        let attrs = &mut self.nodes[id].attrs;
        let Some(index) = attrs
            .iter()
            .position(|(key, _)| key.eq_ignore_ascii_case(name))
        else {
            return false;
        };
        attrs.remove(index);
        true
    }

    /// 移除一个 class；返回是否真的移除了。
    pub fn remove_class(&mut self, id: NodeId, class: &str) -> bool {
        let classes = &mut self.nodes[id].classes;
        let Some(index) = classes.iter().position(|c| c == class) else {
            return false;
        };
        classes.remove(index);
        true
    }

    /// 写一条内联声明（同名覆盖，保留原来的位置）。
    ///
    /// 自定义属性（`--f-brand` 等）也走这里：内联自定义属性会参与 `var()` 解析并被后代继承。
    pub fn set_inline_property(&mut self, id: NodeId, name: &str, value: &str) -> bool {
        let (declarations, _errors) = parse_declaration_list(&format!("{name}: {value};"));
        let Some(declaration) = declarations
            .into_iter()
            .find(|declaration| declaration.property.eq_ignore_ascii_case(name))
        else {
            return false;
        };
        let inline = &mut self.nodes[id].inline_style;
        match inline
            .iter()
            .position(|existing| existing.property.eq_ignore_ascii_case(name))
        {
            Some(index) => inline[index] = declaration,
            None => inline.push(declaration),
        }
        true
    }

    /// 移除一条内联声明；返回是否真的移除了。
    pub fn remove_inline_property(&mut self, id: NodeId, name: &str) -> bool {
        let inline = &mut self.nodes[id].inline_style;
        let Some(index) = inline
            .iter()
            .position(|existing| existing.property.eq_ignore_ascii_case(name))
        else {
            return false;
        };
        inline.remove(index);
        true
    }

    /// 先序遍历（父先于子）。
    pub fn walk(&self, mut visit: impl FnMut(NodeId)) {
        let Some(root) = self.root else {
            return;
        };
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            visit(id);
            for &child in self.nodes[id].children.iter().rev() {
                stack.push(child);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_and_walks() {
        let mut tree = Tree::new();
        let root = tree.element("div");
        tree.classes(root, &["f-card"]);
        let head = tree.element("div");
        tree.class(head, "f-card__head");
        let title = tree.text("标题");
        let badge = tree.element("span");
        tree.class(badge, "f-badge");
        tree.append(root, head);
        tree.append(head, title);
        tree.append(root, badge);
        tree.set_root(root);

        assert_eq!(tree.len(), 4);
        assert_eq!(tree.parent(title), Some(head));
        assert_eq!(tree.prev_element_sibling(badge), Some(head));
        assert!(tree.has_class(root, "f-card"));
        assert_eq!(tree.node(title).text, "标题");

        let mut order = Vec::new();
        tree.walk(|id| order.push(id));
        assert_eq!(order, vec![root, head, title, badge]);
    }

    #[test]
    fn sibling_and_attr_helpers() {
        let mut tree = Tree::new();
        let root = tree.element("ul");
        let a = tree.element("li");
        let b = tree.element("li");
        tree.append(root, a);
        tree.append(root, b);
        tree.set_attr(b, "data-pane", "left");
        tree.set_style(b, "color: red; width: 12px");
        tree.set_root(root);

        assert_eq!(tree.prev_element_sibling(b), Some(a));
        assert_eq!(tree.attr(b, "DATA-PANE"), Some("left"));
        assert_eq!(tree.node(b).inline_style.len(), 2);
        assert_eq!(tree.element_children(root).count(), 2);
    }

    #[test]
    fn insert_remove_and_clear_children() {
        let mut tree = Tree::new();
        let root = tree.element("ul");
        let a = tree.element("li");
        let b = tree.element("li");
        let c = tree.element("li");
        tree.append(root, a);
        tree.append(root, c);
        tree.insert_at(root, 1, b);
        tree.set_root(root);
        assert_eq!(tree.children(root), &[a, b, c]);
        assert_eq!(tree.parent(b), Some(root));

        // 越界插入追加到末尾
        let d = tree.element("li");
        tree.insert_at(root, 99, d);
        assert_eq!(tree.children(root), &[a, b, c, d]);

        assert!(tree.remove_child(root, b));
        assert!(!tree.remove_child(root, b));
        assert_eq!(tree.children(root), &[a, c, d]);
        assert_eq!(tree.parent(b), None);

        tree.clear_children(root);
        assert!(tree.children(root).is_empty());
        assert_eq!(tree.parent(a), None);
        // 摘下来的节点可以重新挂载
        tree.append(root, b);
        assert_eq!(tree.children(root), &[b]);
    }

    #[test]
    fn removes_attrs_classes_and_inline_properties() {
        let mut tree = Tree::new();
        let root = tree.element("div");
        tree.set_root(root);
        tree.classes(root, &["f-app", "f-theme-switching"]);
        tree.set_attr(root, "data-folio-theme", "dark");
        tree.set_attr(root, "hidden", "");

        assert!(tree.remove_class(root, "f-theme-switching"));
        assert!(!tree.remove_class(root, "f-theme-switching"));
        assert!(tree.has_class(root, "f-app"));

        assert!(tree.remove_attr(root, "hidden"));
        assert!(!tree.remove_attr(root, "hidden"));
        assert_eq!(tree.attr(root, "data-folio-theme"), Some("dark"));

        // 内联自定义属性：同名覆盖并保持原位置
        assert!(tree.set_inline_property(root, "--f-brand", "#e5730f"));
        assert!(tree.set_inline_property(root, "--f-brand-soft", "rgba(229, 115, 15, 0.12)"));
        assert!(tree.set_inline_property(root, "--f-brand", "#3b82f6"));
        let inline = &tree.node(root).inline_style;
        assert_eq!(inline.len(), 2, "同名覆盖，不追加");
        assert_eq!(inline[0].property, "--f-brand");
        assert!(tree.remove_inline_property(root, "--f-brand-soft"));
        assert!(!tree.remove_inline_property(root, "--f-brand-soft"));
        assert_eq!(tree.node(root).inline_style.len(), 1);
        // 空值是合法声明（自定义属性允许空值），仍然写进树里
        assert!(tree.set_inline_property(root, "--f-empty", ""));
        let empty = tree
            .node(root)
            .inline_style
            .iter()
            .find(|declaration| declaration.property == "--f-empty")
            .expect("空值声明");
        assert!(empty.value.is_empty());
        // 解析不出该属性名的声明时返回 false，不写脏数据
        assert!(!tree.set_inline_property(root, ";", "x"));
    }
}
