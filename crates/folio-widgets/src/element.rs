//! 链式 Builder：攒「标签 + class + 属性 + 子节点」，再落到 [`Tree`] 上。
//!
//! 这里不做任何样式计算或布局，只负责产出节点树。

use folio_style::{NodeId, State, Tree};

/// 一个待落树的元素。
///
/// 用 [`Element::new`] 起步，链式追加 id / class / 属性 / `style` / 文本 / 子元素，
/// 最后用 [`Element::build`]（挂到已有父节点下）或 [`mount`]（作为根）落到 [`Tree`]。
#[derive(Debug, Clone)]
pub struct Element {
    tag: String,
    id: Option<String>,
    classes: Vec<String>,
    attrs: Vec<(String, String)>,
    style: Option<String>,
    state: State,
    children: Vec<Child>,
}

/// 子节点：元素或文本。
#[derive(Debug, Clone)]
enum Child {
    Element(Element),
    Text(String),
}

impl Element {
    /// 新建一个元素。标签名在落树时由 [`Tree::element`] 统一转小写。
    pub fn new(tag: &str) -> Self {
        Self {
            tag: tag.to_string(),
            id: None,
            classes: Vec::new(),
            attrs: Vec::new(),
            style: None,
            state: State::default(),
            children: Vec::new(),
        }
    }

    /// 设 `id`（后设覆盖先设）。
    pub fn id(mut self, id: &str) -> Self {
        self.id = Some(id.to_string());
        self
    }

    /// 追加一个 class。落树时按 [`Tree::class`] 的语义去重。
    pub fn class(mut self, class: &str) -> Self {
        self.classes.push(class.to_string());
        self
    }

    /// 追加多个 class。落树时按 [`Tree::classes`] 的语义去重。
    pub fn classes(mut self, classes: &[&str]) -> Self {
        self.classes
            .extend(classes.iter().map(|class| (*class).to_string()));
        self
    }

    /// 设属性。同名属性后设覆盖先设（与 [`Tree::set_attr`] 一致），位置保留首次出现处。
    pub fn attr(mut self, name: &str, value: &str) -> Self {
        self.attrs.push((name.to_string(), value.to_string()));
        self
    }

    /// 设 `style` 属性（后设覆盖先设）。解析失败的部分被忽略，与浏览器一致。
    pub fn style(mut self, css: &str) -> Self {
        self.style = Some(css.to_string());
        self
    }

    /// 追加一个文本子节点（不是设 `textContent`）：调用两次得到两个文本节点。
    pub fn text(mut self, content: &str) -> Self {
        self.children.push(Child::Text(content.to_string()));
        self
    }

    /// 追加一个子元素（保持文档顺序）。
    pub fn child(mut self, child: Element) -> Self {
        self.children.push(Child::Element(child));
        self
    }

    /// 追加多个子元素（保持迭代顺序）。
    pub fn children(mut self, children: impl IntoIterator<Item = Element>) -> Self {
        self.children
            .extend(children.into_iter().map(Child::Element));
        self
    }

    /// 条件成立时才应用 `f`，例如 `when(selected, |e| e.class("is-selected"))`。
    pub fn when(self, cond: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if cond {
            f(self)
        } else {
            self
        }
    }

    /// 设 `disabled`：同时写 `disabled` 属性与 `state.disabled`（对应 CSS `:disabled`）。
    pub fn disabled(mut self, yes: bool) -> Self {
        self.state.disabled = yes;
        self.set_bool_attr("disabled", yes);
        self
    }

    /// 设 `checked`：同时写 `checked` 属性与 `state.checked`（对应 CSS `:checked`）。
    pub fn checked(mut self, yes: bool) -> Self {
        self.state.checked = yes;
        self.set_bool_attr("checked", yes);
        self
    }

    /// 落到 `tree` 里并挂到 `parent` 末尾，返回自己的 [`NodeId`]。
    ///
    /// 子节点按文档顺序递归落树。
    pub fn build(self, tree: &mut Tree, parent: NodeId) -> NodeId {
        let node = self.emit(tree);
        tree.append(parent, node);
        node
    }

    /// 落到 `tree` 里但**不挂父节点**（虚拟列表等"先建后挂"的场景）。
    pub fn build_detached(self, tree: &mut Tree) -> NodeId {
        self.emit(tree)
    }

    /// 布尔属性：为真写空串值（与 HTML 序列化一致），为假移除。
    fn set_bool_attr(&mut self, name: &str, yes: bool) {
        if yes {
            self.attrs.push((name.to_string(), String::new()));
        } else {
            self.attrs
                .retain(|(key, _)| !key.eq_ignore_ascii_case(name));
        }
    }

    /// 建自己的节点并递归建子节点，不挂父节点。
    fn emit(self, tree: &mut Tree) -> NodeId {
        let Self {
            tag,
            id,
            classes,
            attrs,
            style,
            state,
            children,
        } = self;
        let node = tree.element(&tag);
        if let Some(id) = id {
            tree.node_mut(node).id = Some(id);
        }
        let class_refs: Vec<&str> = classes.iter().map(String::as_str).collect();
        tree.classes(node, &class_refs);
        for (name, value) in &attrs {
            tree.set_attr(node, name, value);
        }
        if let Some(css) = &style {
            tree.set_style(node, css);
        }
        tree.node_mut(node).state = state;
        for child in children {
            let child = match child {
                Child::Element(element) => element.emit(tree),
                Child::Text(content) => tree.text(&content),
            };
            tree.append(node, child);
        }
        node
    }
}

/// 把 `root` 建成 `tree` 的根节点，返回它的 [`NodeId`]。
pub fn mount(tree: &mut Tree, root: Element) -> NodeId {
    let node = root.emit(tree);
    tree.set_root(node);
    node
}
