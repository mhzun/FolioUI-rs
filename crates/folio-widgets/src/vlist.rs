//! 虚拟列表：等价 `Folio.list`（`reference/folio.js`）的语义，但只挂载可见项。
//!
//! # 与原版的对应关系
//!
//! | 原版 | 这里 |
//! |---|---|
//! | `options.key` / `options.fingerprint` | [`ListAdapter::key`] / [`ListAdapter::fingerprint`] |
//! | `options.create` / `options.render` | [`ListAdapter::create`] / [`ListAdapter::render`] |
//! | `buildFirst`：`data-fkey` + `--i`（上限 12）+ `f-card--enter` | 首建时同样处理 |
//! | `patch`：顺序不变只重渲染 | 顺序不变只 `render` |
//! | `reorder`：记 firstRects → 换序 → 恢复 scrollTop → FLIP | [`VirtualList::update`] 记 first rects，[`VirtualList::finish_flip`] 起 FLIP |
//! | `nextContent === contentKey && nodes.size === items.length` 提前返回 | 顺序与内容都没变时返回 [`Update::Unchanged`] |
//!
//! 虚拟化额外保证：
//!
//! - 只挂载可见窗口 + overscan，其余项由上下两个占位元素撑出正确的滚动高度；
//! - 滚出窗口的节点进回收池复用，滚动 10 万条时树节点数恒定；
//! - FLIP 只作用于"更新前后都挂载"的项（与原版一致），`|dx| < 1 && |dy| < 1` 时不动；
//! - 数据变化后可用 [`VirtualList::anchor_scroll_top`] 把滚动位置修正到锚点项的新位置。

use std::collections::HashMap;

use folio_anim::{Animator, AnimProp, AnimValue, ScriptedTransition, Slot};
use folio_css::parse_declaration_list;
use folio_style::{NodeId, StyledNode, Tree};
use folio_values::{parse_easing, Easing, Length, Transform, TransformFn};

/// 列表项适配器：key / fingerprint / create / render。
pub trait ListAdapter<T> {
    /// 稳定 key（原版 `options.key`）。
    fn key(&self, item: &T, index: usize) -> String;
    /// 内容指纹（原版 `options.fingerprint`）。
    fn fingerprint(&self, item: &T) -> String;
    /// 新建一项的 DOM 子树，返回根节点（**不挂父节点**）。
    fn create(&self, tree: &mut Tree, item: &T, index: usize) -> NodeId;
    /// 把内容写进已有节点。
    ///
    /// 新建与复用共用同一个入口（原版 `options.render`），因此必须能覆盖节点上已有的内容。
    fn render(&self, tree: &mut Tree, node: NodeId, item: &T, index: usize);
}

/// 列表配置。
#[derive(Debug, Clone, Copy)]
pub struct ListOptions {
    /// 单项高度（虚拟化前提：等高）。
    pub item_height: f32,
    /// 项间距；非零时同时写进容器的 `gap`（原版 `options.gap`）。
    pub gap: f32,
    /// 上下额外挂载的项数。
    pub overscan: usize,
    /// 首建 `--i` 错峰上限（原版 12）。
    pub stagger_cap: usize,
}

impl Default for ListOptions {
    fn default() -> Self {
        Self {
            item_height: 72.0,
            gap: 12.0,
            overscan: 4,
            stagger_cap: 12,
        }
    }
}

/// [`VirtualList::update`] 的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Update {
    /// 顺序与内容都没变（对应原版的提前返回）。
    Unchanged,
    /// 首次构建。
    FirstBuild,
    /// 顺序不变，只重渲染内容（原版 `patch`）。
    Patched,
    /// 挂载窗口 / 顺序变了（原版 `reorder`）。
    Reordered,
}

/// 虚拟列表。
pub struct VirtualList {
    container: NodeId,
    options: ListOptions,
    easing: Easing,
    /// 当前挂载：key →（节点，全局下标）。
    mounted: HashMap<String, (NodeId, usize)>,
    /// 当前挂载顺序（key）。
    order: Vec<String>,
    /// 回收池（已摘下的节点，可复用）。
    pool: Vec<NodeId>,
    top_spacer: Option<NodeId>,
    bottom_spacer: Option<NodeId>,
    order_key: String,
    content_key: String,
    scroll_top: f32,
    viewport_height: f32,
    total: usize,
    gap_applied: bool,
    /// 锚点：更新前视口顶部那一项的 key 与它相对视口顶的偏移。
    anchor: Option<(String, f32)>,
    /// FLIP：更新前各项的全局下标。
    first_index: HashMap<String, usize>,
    /// 待 FLIP 的 key（更新前后都挂载的项）。
    pending_flip: Vec<String>,
}

impl VirtualList {
    /// 绑定到容器节点。
    pub fn new(container: NodeId, options: ListOptions) -> Self {
        Self {
            container,
            options,
            easing: parse_easing("cubic-bezier(.22, 1, .36, 1)").unwrap_or(Easing::EASE),
            mounted: HashMap::new(),
            order: Vec::new(),
            pool: Vec::new(),
            top_spacer: None,
            bottom_spacer: None,
            order_key: String::new(),
            content_key: String::new(),
            scroll_top: 0.0,
            viewport_height: 0.0,
            total: 0,
            gap_applied: false,
            anchor: None,
            first_index: HashMap::new(),
            pending_flip: Vec::new(),
        }
    }

    /// 当前滚动位置与视口高度（像素）。
    pub fn set_viewport(&mut self, scroll_top: f32, viewport_height: f32) {
        self.scroll_top = scroll_top.max(0.0);
        self.viewport_height = viewport_height.max(0.0);
    }

    /// 当前挂载的项数。
    pub fn mounted_len(&self) -> usize {
        self.mounted.len()
    }

    /// 数据总量。
    pub fn total(&self) -> usize {
        self.total
    }

    /// 回收池里的节点数（诊断用）。
    pub fn pool_len(&self) -> usize {
        self.pool.len()
    }

    /// 内容总高度（不含容器内边距）。
    pub fn content_height(&self) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        self.total as f32 * self.step() - self.options.gap
    }

    fn step(&self) -> f32 {
        (self.options.item_height + self.options.gap).max(1.0)
    }

    /// 可见窗口（含 overscan）：`[first, last)`。
    fn window(&self, total: usize) -> (usize, usize) {
        if total == 0 {
            return (0, 0);
        }
        let step = self.step();
        let first_visible = (self.scroll_top / step).floor().max(0.0) as usize;
        let visible = (self.viewport_height / step).ceil() as usize + 1;
        let first = first_visible.saturating_sub(self.options.overscan);
        let last = (first_visible + visible + self.options.overscan).min(total);
        (first, last.max(first))
    }

    /// 更新数据（等价 `Folio.list.update`），只挂载可见窗口。
    pub fn update<T, A: ListAdapter<T>>(
        &mut self,
        tree: &mut Tree,
        adapter: &A,
        items: &[T],
    ) -> Update {
        if !self.gap_applied && self.options.gap > 0.0 {
            set_declaration(
                tree,
                self.container,
                "gap",
                &format!("{}px", self.options.gap),
            );
            self.gap_applied = true;
        }
        self.total = items.len();
        self.record_anchor();

        let (first, last) = self.window(items.len());
        let mut next_order = String::new();
        let mut next_content = String::new();
        for (index, item) in items.iter().enumerate().take(last).skip(first) {
            let key = adapter.key(item, index);
            if index > first {
                next_order.push('\u{1}');
                next_content.push('\u{1}');
            }
            next_content.push_str(&key);
            next_content.push('\u{2}');
            next_content.push_str(&adapter.fingerprint(item));
            next_order.push_str(&key);
        }

        let window_len = last - first;
        if next_content == self.content_key && self.mounted.len() == window_len {
            return Update::Unchanged;
        }
        let first_build = self.mounted.is_empty();
        let reordered = next_order != self.order_key;

        if !reordered {
            // 原版 patch：顺序不变只重渲染
            for (index, item) in items.iter().enumerate().take(last).skip(first) {
                let key = adapter.key(item, index);
                if let Some(&(node, _)) = self.mounted.get(&key) {
                    adapter.render(tree, node, item, index);
                    self.mounted.insert(key, (node, index));
                }
            }
            self.content_key = next_content;
            return if first_build {
                Update::FirstBuild
            } else {
                Update::Patched
            };
        }

        // 原版 reorder：先记 firstRects（这里是全局下标：虚拟列表的位移 = 下标差 × 步长）
        self.first_index.clear();
        self.pending_flip.clear();
        if !first_build {
            for key in &self.order {
                let Some(&(_, index)) = self.mounted.get(key) else {
                    continue;
                };
                self.first_index.insert(key.clone(), index);
                self.pending_flip.push(key.clone());
            }
        }

        // 离开窗口的项进回收池
        let mut window_keys: Vec<String> = Vec::with_capacity(window_len);
        for (index, item) in items.iter().enumerate().take(last).skip(first) {
            window_keys.push(adapter.key(item, index));
        }
        let leaving: Vec<String> = self
            .order
            .iter()
            .filter(|key| !window_keys.iter().any(|candidate| candidate == *key))
            .cloned()
            .collect();
        for key in &leaving {
            if let Some((node, _)) = self.mounted.remove(key) {
                tree.remove_child(self.container, node);
                self.pool.push(node);
            }
        }

        // 窗口内的项：已挂载的只重渲染，新进入的复用或新建
        let mut next: Vec<(String, NodeId)> = Vec::with_capacity(window_len);
        for (offset, index) in (first..last).enumerate() {
            let item = &items[index];
            let key = window_keys[offset].clone();
            let node = match self.mounted.get(&key) {
                Some(&(node, _)) => {
                    adapter.render(tree, node, item, index);
                    // 仍挂载的项：全局下标可能变了（前面插入 / 删除了数据）
                    self.mounted.insert(key.clone(), (node, index));
                    node
                }
                None => {
                    let node = match self.pool.pop() {
                        Some(node) => node,
                        None => adapter.create(tree, item, index),
                    };
                    tree.set_attr(node, "data-fkey", &key);
                    if first_build {
                        // 原版 buildFirst：`--i` 错峰 + 入场动画
                        set_declaration(
                            tree,
                            node,
                            "--i",
                            &index.min(self.options.stagger_cap).to_string(),
                        );
                        tree.class(node, "f-card--enter");
                    } else {
                        // 原版 reorder：新建项不带入场动画，也不留复用节点上的 `--i`
                        remove_declaration(tree, node, "--i");
                        tree.node_mut(node)
                            .classes
                            .retain(|class| class != "f-card--enter");
                    }
                    adapter.render(tree, node, item, index);
                    self.mounted.insert(key.clone(), (node, index));
                    node
                }
            };
            next.push((key, node));
        }

        // 重新挂载：容器子节点 = [上占位] + 窗口项 + [下占位]
        tree.clear_children(self.container);
        if first > 0 {
            let spacer = self.ensure_spacer(tree, true);
            let height = first as f32 * self.step() - self.options.gap;
            set_height(tree, spacer, height);
            tree.append(self.container, spacer);
        }
        for (_, node) in &next {
            tree.append(self.container, *node);
        }
        if last < items.len() {
            let spacer = self.ensure_spacer(tree, false);
            let height = (items.len() - last) as f32 * self.step() - self.options.gap;
            set_height(tree, spacer, height);
            tree.append(self.container, spacer);
        }

        self.order = next.into_iter().map(|(key, _)| key).collect();
        self.order_key = next_order;
        self.content_key = next_content;
        if first_build {
            Update::FirstBuild
        } else {
            Update::Reordered
        }
    }

    /// 对"更新前后都挂载且位置变了"的项起 FLIP（420ms，`cubic-bezier(.22,1,.36,1)`）。
    ///
    /// 位移按全局下标差 × 步长算（虚拟列表等高，滚动导致的窗口平移不算位移）。
    /// 与原版一样，`|dx| < 1 && |dy| < 1` 时不动。
    ///
    /// 锚点修正（[`VirtualList::anchor_scroll_top`]）与 FLIP 二选一：
    /// 用了锚点，项在屏幕上的位置本来就不变，不必再起动画。
    ///
    /// 返回起了多少段动画。
    pub fn finish_flip(
        &mut self,
        styled: &[StyledNode],
        animator: &mut Animator<'_>,
        now: f64,
    ) -> usize {
        let mut started = 0;
        for key in std::mem::take(&mut self.pending_flip) {
            let Some(&(node, index)) = self.mounted.get(&key) else {
                continue;
            };
            let Some(&first_index) = self.first_index.get(&key) else {
                continue;
            };
            let dx = 0.0f32;
            let dy = (first_index as f32 - index as f32) * self.step();
            if dx.abs() < 1.0 && dy.abs() < 1.0 {
                continue;
            }
            let restore = styled
                .get(node)
                .map(|entry| AnimProp::Transform.read(&entry.style));
            animator.start_transition(
                node,
                Slot::Element,
                ScriptedTransition {
                    prop: AnimProp::Transform,
                    from: AnimValue::Transform(translate(dx, dy)),
                    to: AnimValue::Transform(translate(0.0, 0.0)),
                    restore,
                    duration_ms: 420.0,
                    easing: self.easing,
                },
                now,
            );
            started += 1;
        }
        self.first_index.clear();
        started
    }

    /// 数据变化后，把滚动位置修正到锚点项的新位置。
    ///
    /// 锚点在 [`VirtualList::update`] 开头记录（更新前视口顶部那一项）。
    pub fn anchor_scroll_top<T, A: ListAdapter<T>>(
        &self,
        items: &[T],
        adapter: &A,
    ) -> Option<f32> {
        let (key, offset) = self.anchor.as_ref()?;
        let index = items
            .iter()
            .enumerate()
            .find(|(index, item)| adapter.key(item, *index) == *key)
            .map(|(index, _)| index)?;
        Some((index as f32 * self.step() - offset).max(0.0))
    }

    /// 记录锚点：更新前视口顶部那一项。
    fn record_anchor(&mut self) {
        self.anchor = None;
        if self.mounted.is_empty() {
            return;
        }
        let step = self.step();
        let first_visible = (self.scroll_top / step).floor().max(0.0) as usize;
        let mut best: Option<(&String, usize)> = None;
        for key in &self.order {
            let Some(&(_, index)) = self.mounted.get(key) else {
                continue;
            };
            if index < first_visible {
                continue;
            }
            if best.is_none_or(|(_, best_index)| index < best_index) {
                best = Some((key, index));
            }
        }
        if let Some((key, index)) = best {
            self.anchor = Some((key.clone(), self.scroll_top - index as f32 * step));
        }
    }

    fn ensure_spacer(&mut self, tree: &mut Tree, top: bool) -> NodeId {
        let slot = if top {
            &mut self.top_spacer
        } else {
            &mut self.bottom_spacer
        };
        match *slot {
            Some(node) => node,
            None => {
                let node = tree.element("div");
                tree.class(node, "f-vlist__spacer");
                tree.set_attr(node, "aria-hidden", "true");
                *slot = Some(node);
                node
            }
        }
    }

    /// 清空列表（等价原版 `reset()`）。
    pub fn reset(&mut self, tree: &mut Tree) {
        tree.clear_children(self.container);
        self.mounted.clear();
        self.order.clear();
        self.pool.clear();
        self.order_key.clear();
        self.content_key.clear();
        self.first_index.clear();
        self.pending_flip.clear();
        self.anchor = None;
        self.total = 0;
    }
}

fn translate(x: f32, y: f32) -> Transform {
    Transform {
        ops: vec![TransformFn::Translate(Length::Px(x), Length::Px(y))],
    }
}

/// 写一条 `style` 声明（同名覆盖，其余保留）。
fn set_declaration(tree: &mut Tree, node: NodeId, name: &str, value: &str) {
    let (declarations, _) = parse_declaration_list(&format!("{name}: {value}"));
    let inline = &mut tree.node_mut(node).inline_style;
    inline.retain(|declaration| !declaration.property.eq_ignore_ascii_case(name));
    inline.extend(declarations);
}

fn remove_declaration(tree: &mut Tree, node: NodeId, name: &str) {
    tree.node_mut(node)
        .inline_style
        .retain(|declaration| !declaration.property.eq_ignore_ascii_case(name));
}

fn set_height(tree: &mut Tree, node: NodeId, height: f32) {
    set_declaration(tree, node, "height", &format!("{height:.2}px"));
    set_declaration(tree, node, "flex", "none");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone)]
    struct Item {
        id: String,
        title: String,
    }

    fn item(index: usize) -> Item {
        Item {
            id: format!("id-{index}"),
            title: format!("第 {index} 条"),
        }
    }

    /// 简单适配器：一项 = `div.f-card` + 文本。
    struct Adapter;

    impl ListAdapter<Item> for Adapter {
        fn key(&self, item: &Item, _index: usize) -> String {
            item.id.clone()
        }

        fn fingerprint(&self, item: &Item) -> String {
            format!("{}|{}", item.id, item.title)
        }

        fn create(&self, tree: &mut Tree, item: &Item, _index: usize) -> NodeId {
            let node = tree.element("div");
            tree.class(node, "f-card");
            let text = tree.text(&item.title);
            tree.append(node, text);
            node
        }

        fn render(&self, tree: &mut Tree, node: NodeId, item: &Item, _index: usize) {
            let children = tree.children(node).to_vec();
            if let Some(&text) = children.first() {
                tree.node_mut(text).text = item.title.clone();
            }
        }
    }

    fn scene(count: usize) -> (Tree, NodeId, Vec<Item>) {
        let mut tree = Tree::new();
        let container = tree.element("div");
        tree.class(container, "f-list");
        tree.set_root(container);
        let items = (0..count).map(item).collect();
        (tree, container, items)
    }

    #[test]
    fn first_build_mounts_window_only() {
        let (mut tree, container, items) = scene(100_000);
        let mut list = VirtualList::new(
            container,
            ListOptions {
                item_height: 50.0,
                gap: 10.0,
                overscan: 2,
                stagger_cap: 12,
            },
        );
        list.set_viewport(0.0, 300.0);
        assert_eq!(
            list.update(&mut tree, &Adapter, &items),
            Update::FirstBuild
        );
        // 视口 300px / 步长 60px ≈ 6 项 + overscan 2
        assert!(list.mounted_len() <= 12, "{}", list.mounted_len());
        assert_eq!(list.total(), 100_000);
        // 首建：`--i` 错峰 + 入场动画 + data-fkey
        let first = tree.children(container)[0];
        assert_eq!(tree.attr(first, "data-fkey"), Some("id-0"));
        assert!(tree.has_class(first, "f-card--enter"));
        assert!(tree
            .node(first)
            .inline_style
            .iter()
            .any(|declaration| declaration.property == "--i"));
        // 上占位不存在（first == 0），下占位撑出剩余高度
        assert!(list.content_height() > 100_000.0 * 50.0);
    }

    #[test]
    fn unchanged_content_is_a_no_op() {
        let (mut tree, container, items) = scene(50);
        let mut list = VirtualList::new(container, ListOptions::default());
        list.set_viewport(0.0, 400.0);
        assert_eq!(
            list.update(&mut tree, &Adapter, &items),
            Update::FirstBuild
        );
        assert_eq!(
            list.update(&mut tree, &Adapter, &items),
            Update::Unchanged
        );
        // 改内容 → patch
        let mut changed = items.clone();
        changed[0].title = "改过了".to_string();
        assert_eq!(
            list.update(&mut tree, &Adapter, &changed),
            Update::Patched
        );
    }

    #[test]
    fn scrolling_reuses_nodes_and_keeps_tree_bounded() {
        let (mut tree, container, items) = scene(100_000);
        let mut list = VirtualList::new(
            container,
            ListOptions {
                item_height: 50.0,
                gap: 10.0,
                overscan: 2,
                stagger_cap: 12,
            },
        );
        list.set_viewport(0.0, 600.0);
        list.update(&mut tree, &Adapter, &items);
        let baseline = tree.len();
        for step in 1..200 {
            list.set_viewport(step as f32 * 600.0, 600.0);
            list.update(&mut tree, &Adapter, &items);
        }
        // 滚了 12 万像素：节点数不应线性增长
        assert!(
            tree.len() < baseline * 4,
            "节点数 {} 相对首帧 {} 增长过多",
            tree.len(),
            baseline
        );
        // 池 + 挂载数不超过窗口规模（节点确实在复用）
        assert!(
            list.pool_len() + list.mounted_len() <= 32,
            "池 {} + 挂载 {} 超出窗口规模",
            list.pool_len(),
            list.mounted_len()
        );
    }

    #[test]
    fn flip_only_for_items_whose_index_changed() {
        let (mut tree, container, items) = scene(200);
        let mut list = VirtualList::new(
            container,
            ListOptions {
                item_height: 50.0,
                gap: 10.0,
                overscan: 2,
                stagger_cap: 12,
            },
        );
        list.set_viewport(0.0, 400.0);
        list.update(&mut tree, &Adapter, &items);

        // 纯滚动：下标没变，不该起 FLIP
        list.set_viewport(120.0, 400.0);
        list.update(&mut tree, &Adapter, &items);
        let styled: Vec<StyledNode> = Vec::new();
        let mut animator = Animator::new(folio_tokens::keyframes(), folio_tokens::tokens());
        assert_eq!(list.finish_flip(&styled, &mut animator, 0.0), 0);

        // 前面插入 1 项：仍挂载的项下标 +1 → 起 FLIP
        let mut next = items.clone();
        next.insert(0, item(1000));
        list.update(&mut tree, &Adapter, &next);
        let started = list.finish_flip(&styled, &mut animator, 0.0);
        assert!(started > 0, "下标变化应起 FLIP");
    }

    #[test]
    fn anchor_keeps_scroll_position_after_insert() {
        let (mut tree, container, items) = scene(200);
        let mut list = VirtualList::new(
            container,
            ListOptions {
                item_height: 50.0,
                gap: 10.0,
                overscan: 2,
                stagger_cap: 12,
            },
        );
        list.set_viewport(600.0, 400.0);
        list.update(&mut tree, &Adapter, &items);

        // 在前面插入 10 项
        let mut next = items.clone();
        for index in 0..10 {
            next.insert(0, item(1000 + index));
        }
        list.update(&mut tree, &Adapter, &next);
        let corrected = list
            .anchor_scroll_top(&next, &Adapter)
            .expect("应有锚点");
        // 锚点项下移了 10 步
        assert!(
            (corrected - (600.0 + 10.0 * 60.0)).abs() < 1.0,
            "{corrected}"
        );
    }
}
