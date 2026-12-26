//! 会话：把输入事件变成状态变化（hover / active / focus / 滚动 / 编辑 / 控件激活）。
//!
//! 调用方每帧：
//!
//! 1. 样式重算（树或状态变了才重算）；
//! 2. 布局；
//! 3. 把事件交给 [`Session::apply`]，按返回的 [`Effects`] 决定要不要重算样式 / 重新布局 / 重绘。
//!
//! `apply` 只改节点状态与属性，**不做**样式与布局计算。

use folio_layout::scrollbar::{horizontal_scrollbar, vertical_scrollbar};
use folio_layout::LayoutTree;
use folio_style::{NodeId, StyledNode, Tree};

use crate::editing::TextEditing;
use crate::event::{InputEvent, Key, Modifiers, PointerButton};
use crate::focus::{is_focusable, next_focus};
use crate::hit::{find_in_chain, hit_test};
use crate::scroll::ScrollState;
use crate::scrollbar::scrollbar_at;

/// 一次事件处理后的副作用。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Effects {
    /// 需要重算样式（hover / active / focus / checked / 类名 / 属性变了）。
    pub restyle: bool,
    /// 需要重新布局（文本内容变了）。
    pub relayout: bool,
    /// 需要重绘（滚动、选区、光标）。
    pub repaint: bool,
    /// 要写进系统剪贴板的文本（复制 / 剪切）。
    pub clipboard: Option<String>,
    /// 被激活的控件（`button` / `a[href]`），由调用方决定做什么。
    pub activated: Option<NodeId>,
    /// 被激活的取色器（`input[type=color]`）：宿主弹系统取色对话框并把结果写回 `value`。
    pub color_picker: Option<NodeId>,
}

impl Effects {
    fn nothing() -> Self {
        Self::default()
    }

    fn restyle() -> Self {
        Self {
            restyle: true,
            ..Self::default()
        }
    }
}

/// 输入会话。
#[derive(Debug, Default)]
pub struct Session {
    scrolls: ScrollState,
    focus: Option<NodeId>,
    hover: Option<NodeId>,
    active: Option<NodeId>,
    pressed: Option<NodeId>,
    /// 最近一次交互是否来自键盘（决定 `:focus-visible`）。
    keyboard_modality: bool,
    editing: Option<(NodeId, TextEditing)>,
    /// 正在拖动的滚动条。
    drag: Option<ScrollDrag>,
    /// 指针悬停的滚动容器（绘制层据此换拇指的悬停色）。
    hover_scrollbar: Option<NodeId>,
}

/// 滚动条拖动状态。
#[derive(Debug, Clone, Copy)]
struct ScrollDrag {
    node: NodeId,
    vertical: bool,
    /// 按下点相对拇指起点的偏移。
    grab: f32,
}

impl Session {
    pub fn new() -> Self {
        Self::default()
    }

    /// 各滚动容器的偏移（绘制与命中测试要用）。
    pub fn scrolls(&self) -> &ScrollState {
        &self.scrolls
    }

    /// 可变滚动状态（调用方做平滑滚动时用）。
    pub fn scrolls_mut(&mut self) -> &mut ScrollState {
        &mut self.scrolls
    }

    pub fn focus(&self) -> Option<NodeId> {
        self.focus
    }

    pub fn hover(&self) -> Option<NodeId> {
        self.hover
    }

    /// 正在编辑的元素。
    pub fn editing_node(&self) -> Option<NodeId> {
        self.editing.as_ref().map(|(node, _)| *node)
    }

    /// 正在编辑的元素的状态。
    pub fn editing(&self) -> Option<&TextEditing> {
        self.editing.as_ref().map(|(_, editing)| editing)
    }

    pub fn is_keyboard_modality(&self) -> bool {
        self.keyboard_modality
    }

    /// 指针悬停的滚动容器（绘制层据此换拇指的悬停色）。
    pub fn hover_scrollbar(&self) -> Option<NodeId> {
        self.hover_scrollbar
    }

    /// 处理一个输入事件。
    pub fn apply(
        &mut self,
        tree: &mut Tree,
        styled: &[StyledNode],
        layout: &LayoutTree,
        event: InputEvent,
    ) -> Effects {
        match event {
            InputEvent::PointerMove { x, y } => self.on_pointer_move(tree, styled, layout, x, y),
            InputEvent::PointerDown {
                x,
                y,
                button,
                modifiers: _,
            } => self.on_pointer_down(tree, styled, layout, x, y, button),
            InputEvent::PointerUp { x, y, button } => self.on_pointer_up(tree, styled, layout, x, y, button),
            InputEvent::PointerLeave => {
                self.set_hover(tree, None);
                Effects::restyle()
            }
            InputEvent::Wheel { x, y, dx, dy } => self.on_wheel(styled, layout, x, y, dx, dy),
            InputEvent::KeyDown {
                key,
                modifiers,
                repeat: _,
            } => self.on_key_down(tree, styled, key, modifiers),
            InputEvent::KeyUp { .. } => Effects::nothing(),
            InputEvent::Text(text) => self.on_text(tree, &text),
            InputEvent::CompositionStart => self.on_composition_start(tree),
            InputEvent::CompositionUpdate { text, cursor } => {
                self.on_composition_update(tree, &text, cursor)
            }
            InputEvent::CompositionEnd { text } => self.on_composition_end(tree, &text),
            InputEvent::Copy => self.on_copy(),
            InputEvent::Cut => self.on_cut(tree),
            InputEvent::Paste(text) => self.on_paste(tree, &text),
            InputEvent::FocusIn | InputEvent::FocusOut => Effects::nothing(),
        }
    }

    /// 脚本化设置焦点（冒烟测试 / 外部驱动用）。
    pub fn set_focus(&mut self, tree: &mut Tree, node: Option<NodeId>) -> Effects {
        if self.focus == node {
            return Effects::nothing();
        }
        if let Some(old) = self.focus {
            let state = &mut tree.node_mut(old).state;
            state.focus = false;
            state.focus_visible = false;
        }
        if self.editing.as_ref().map(|(editing, _)| *editing) != node {
            self.editing = None;
        }
        self.focus = node;
        if let Some(new) = node {
            let state = &mut tree.node_mut(new).state;
            state.focus = true;
            state.focus_visible = self.keyboard_modality;
            if is_editable(tree, new) {
                let text = editable_text(tree, new);
                self.editing = Some((new, TextEditing::new(text)));
            }
        }
        Effects::restyle()
    }

    fn on_pointer_move(
        &mut self,
        tree: &mut Tree,
        styled: &[StyledNode],
        layout: &LayoutTree,
        x: f32,
        y: f32,
    ) -> Effects {
        if self.drag.is_some() {
            return self.drag_to(layout, x, y);
        }
        let mut effects = Effects::default();
        let bar = scrollbar_at(styled, layout, &self.scrolls, x, y).map(|(node, _, _)| node);
        if bar != self.hover_scrollbar {
            self.hover_scrollbar = bar;
            effects.repaint = true;
        }
        let hit = hit_test(styled, layout, &self.scrolls, x, y);
        if hit != self.hover {
            self.set_hover(tree, hit);
            effects.restyle = true;
        }
        effects
    }

    /// 拖动滚动条：把拇指起点对齐到「指针 − 抓取偏移」，再换算成滚动偏移。
    fn drag_to(&mut self, layout: &LayoutTree, x: f32, y: f32) -> Effects {
        let Some(drag) = self.drag else {
            return Effects::default();
        };
        let Some(Some(id)) = layout.index.get(drag.node).copied() else {
            return Effects::default();
        };
        let node = &layout.nodes[id];
        let (offset_x, offset_y) = self.scrolls.offset_of(drag.node);
        let geom = if drag.vertical {
            vertical_scrollbar(node, offset_y)
        } else {
            horizontal_scrollbar(node, offset_x)
        };
        let Some(geom) = geom else {
            return Effects::default();
        };
        let (pointer, track_start, track_len, thumb_len) = if drag.vertical {
            (y, geom.track[1], geom.track[3], geom.thumb[3])
        } else {
            (x, geom.track[0], geom.track[2], geom.thumb[2])
        };
        let travel = (track_len - thumb_len).max(0.0);
        let (max_x, max_y) = ScrollState::max_offset(layout, drag.node);
        let max = if drag.vertical { max_y } else { max_x };
        let offset = if travel > 0.0 {
            ((pointer - drag.grab - track_start) / travel).clamp(0.0, 1.0) * max
        } else {
            0.0
        };
        if drag.vertical {
            self.scrolls.scroll_to(layout, drag.node, offset_x, offset);
        } else {
            self.scrolls.scroll_to(layout, drag.node, offset, offset_y);
        }
        Effects {
            repaint: true,
            ..Effects::default()
        }
    }

    fn on_pointer_down(
        &mut self,
        tree: &mut Tree,
        styled: &[StyledNode],
        layout: &LayoutTree,
        x: f32,
        y: f32,
        button: PointerButton,
    ) -> Effects {
        self.keyboard_modality = false;
        // 滚动条盖在内容之上：命中轨道就按下拇指拖动，点轨道空白处翻一页。
        if let Some((node, geom, vertical)) = scrollbar_at(styled, layout, &self.scrolls, x, y) {
            let pointer = if vertical { y } else { x };
            let (thumb_start, thumb_len) = if vertical {
                (geom.thumb[1], geom.thumb[3])
            } else {
                (geom.thumb[0], geom.thumb[2])
            };
            if pointer >= thumb_start && pointer <= thumb_start + thumb_len {
                self.drag = Some(ScrollDrag {
                    node,
                    vertical,
                    grab: pointer - thumb_start,
                });
            } else {
                let page = layout
                    .index
                    .get(node)
                    .copied()
                    .flatten()
                    .map_or(0.0, |id| {
                        let box_ = &layout.nodes[id];
                        if vertical {
                            box_.content_height
                        } else {
                            box_.content_width
                        }
                    });
                let delta = if pointer < thumb_start { -page } else { page };
                let (dx, dy) = if vertical { (0.0, delta) } else { (delta, 0.0) };
                self.scrolls.scroll_by(layout, node, dx, dy);
            }
            return Effects {
                repaint: true,
                ..Effects::default()
            };
        }
        let hit = hit_test(styled, layout, &self.scrolls, x, y);
        self.pressed = hit;
        self.set_active(tree, hit);
        let mut effects = Effects::restyle();
        if button == PointerButton::Primary {
            if let Some(node) = hit {
                // 浏览器把焦点给命中链上最近的可聚焦元素
                let target = find_in_chain(tree, node, |id| is_focusable(tree, styled, id));
                let focus_effects = self.set_focus(tree, target);
                effects = merge(effects, focus_effects);
                if let Some(focus) = self.focus {
                    tree.node_mut(focus).state.focus_visible = false;
                }
            }
        }
        effects
    }

    fn on_pointer_up(
        &mut self,
        tree: &mut Tree,
        styled: &[StyledNode],
        layout: &LayoutTree,
        x: f32,
        y: f32,
        button: PointerButton,
    ) -> Effects {
        if self.drag.take().is_some() {
            return Effects {
                repaint: true,
                ..Effects::default()
            };
        }
        let hit = hit_test(styled, layout, &self.scrolls, x, y);
        let pressed = self.pressed.take();
        self.set_active(tree, None);
        let mut effects = Effects::restyle();
        if button != PointerButton::Primary || hit.is_none() || hit != pressed {
            return effects;
        }
        let node = hit.expect("上面已判断非空");
        // 命中控件本身直接激活；否则按 `<label>` 的关联控件转发（点文字也能勾选）。
        let direct = find_in_chain(tree, node, |id| is_control(tree, id));
        let control = match direct {
            Some(control) => Some(control),
            None => find_in_chain(tree, node, |id| {
                tree.is_element(id) && tree.node(id).tag == "label"
            })
            .and_then(|label| label_control(tree, label)),
        };
        if let Some(control) = control {
            if direct.is_none() && is_focusable(tree, styled, control) {
                effects = merge(effects, self.set_focus(tree, Some(control)));
            }
            let activation = activate_control(tree, control);
            effects = merge(effects, activation);
        }
        effects
    }

    fn on_wheel(
        &mut self,
        styled: &[StyledNode],
        layout: &LayoutTree,
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
    ) -> Effects {
        let Some(hit) = hit_test(styled, layout, &self.scrolls, x, y) else {
            return Effects::nothing();
        };
        let Some(scrollable) = ScrollState::find_scrollable(styled, layout, hit) else {
            return Effects::nothing();
        };
        let (moved_x, moved_y) = self.scrolls.scroll_by(layout, scrollable, dx, dy);
        if moved_x == 0.0 && moved_y == 0.0 {
            return Effects::nothing();
        }
        Effects {
            repaint: true,
            ..Effects::default()
        }
    }

    fn on_key_down(
        &mut self,
        tree: &mut Tree,
        styled: &[StyledNode],
        key: Key,
        modifiers: Modifiers,
    ) -> Effects {
        self.keyboard_modality = true;
        let mut effects = Effects::restyle();
        if let Some(focus) = self.focus {
            tree.node_mut(focus).state.focus_visible = true;
        }

        if key == Key::Tab {
            let next = next_focus(tree, styled, self.focus, modifiers.shift);
            return merge(effects, self.set_focus(tree, next));
        }

        let Some(focus) = self.focus else {
            return effects;
        };

        // 选项卡：左右方向键只移动焦点（等价 `initTabs` 的 keydown）
        if is_tab(tree, focus) && matches!(key, Key::ArrowLeft | Key::ArrowRight) {
            if let Some(next) = sibling_tab(tree, focus, key == Key::ArrowLeft) {
                effects = merge(effects, self.set_focus(tree, Some(next)));
            }
            return effects;
        }

        // 文本编辑
        if self.editing_node() == Some(focus) {
            let edit = self.edit_key(tree, key, modifiers);
            return merge(effects, edit);
        }

        // Enter / 空格激活控件
        if matches!(key, Key::Enter | Key::Char(' ')) {
            let activation = activate_control(tree, focus);
            effects = merge(effects, activation);
        }
        effects
    }

    fn edit_key(&mut self, tree: &mut Tree, key: Key, modifiers: Modifiers) -> Effects {
        let Some((node, editing)) = self.editing.as_mut() else {
            return Effects::nothing();
        };
        let node = *node;
        let mut effects = Effects {
            repaint: true,
            ..Effects::default()
        };
        let mut changed = false;
        match key {
            Key::Char(character) => {
                if modifiers.primary() {
                    match character {
                        'a' | 'A' => editing.select_all(),
                        'c' | 'C' => effects.clipboard = editing.copy(),
                        'x' | 'X' => {
                            effects.clipboard = editing.cut();
                            changed = true;
                        }
                        _ => {}
                    }
                } else if !modifiers.alt {
                    editing.insert(&character.to_string());
                    changed = true;
                }
            }
            Key::Backspace => {
                editing.delete_backward();
                changed = true;
            }
            Key::Delete => {
                editing.delete_forward();
                changed = true;
            }
            Key::ArrowLeft => editing.move_left(modifiers.shift),
            Key::ArrowRight => editing.move_right(modifiers.shift),
            Key::Home => editing.move_home(modifiers.shift),
            Key::End => editing.move_end(modifiers.shift),
            _ => {}
        }
        if changed {
            let text = editing.text().to_string();
            set_editable_text(tree, node, &text);
            effects.relayout = true;
            effects.restyle = true;
        }
        effects
    }

    fn on_text(&mut self, tree: &mut Tree, text: &str) -> Effects {
        self.keyboard_modality = true;
        let Some((node, editing)) = self.editing.as_mut() else {
            return Effects::nothing();
        };
        let node = *node;
        editing.insert(text);
        let text = editing.text().to_string();
        set_editable_text(tree, node, &text);
        Effects {
            restyle: true,
            relayout: true,
            repaint: true,
            ..Effects::default()
        }
    }

    fn on_composition_start(&mut self, tree: &mut Tree) -> Effects {
        let Some((_, editing)) = self.editing.as_mut() else {
            return Effects::nothing();
        };
        editing.composition_start();
        let _ = tree;
        Effects {
            repaint: true,
            ..Effects::default()
        }
    }

    fn on_composition_update(&mut self, tree: &mut Tree, text: &str, cursor: usize) -> Effects {
        let Some((node, editing)) = self.editing.as_mut() else {
            return Effects::nothing();
        };
        let node = *node;
        editing.composition_update(text, cursor);
        let displayed = editing.displayed_text().into_owned();
        set_editable_text(tree, node, &displayed);
        Effects {
            relayout: true,
            repaint: true,
            ..Effects::default()
        }
    }

    fn on_composition_end(&mut self, tree: &mut Tree, text: &str) -> Effects {
        let Some((node, editing)) = self.editing.as_mut() else {
            return Effects::nothing();
        };
        let node = *node;
        editing.composition_end(text);
        let text = editing.text().to_string();
        set_editable_text(tree, node, &text);
        Effects {
            restyle: true,
            relayout: true,
            repaint: true,
            ..Effects::default()
        }
    }

    fn on_copy(&self) -> Effects {
        Effects {
            clipboard: self.editing.as_ref().and_then(|(_, editing)| editing.copy()),
            ..Effects::default()
        }
    }

    fn on_cut(&mut self, tree: &mut Tree) -> Effects {
        let Some((node, editing)) = self.editing.as_mut() else {
            return Effects::nothing();
        };
        let node = *node;
        let clipboard = editing.cut();
        let text = editing.text().to_string();
        set_editable_text(tree, node, &text);
        Effects {
            clipboard,
            restyle: true,
            relayout: true,
            repaint: true,
            ..Effects::default()
        }
    }

    fn on_paste(&mut self, tree: &mut Tree, text: &str) -> Effects {
        self.on_text(tree, text)
    }

    fn set_hover(&mut self, tree: &mut Tree, node: Option<NodeId>) {
        if let Some(old) = self.hover {
            for id in chain(tree, old) {
                tree.node_mut(id).state.hover = false;
            }
        }
        self.hover = node;
        if let Some(new) = node {
            for id in chain(tree, new) {
                tree.node_mut(id).state.hover = true;
            }
        }
    }

    fn set_active(&mut self, tree: &mut Tree, node: Option<NodeId>) {
        if let Some(old) = self.active {
            for id in chain(tree, old) {
                tree.node_mut(id).state.active = false;
            }
        }
        self.active = node;
        if let Some(new) = node {
            for id in chain(tree, new) {
                tree.node_mut(id).state.active = true;
            }
        }
    }
}

fn merge(base: Effects, other: Effects) -> Effects {
    Effects {
        restyle: base.restyle || other.restyle,
        relayout: base.relayout || other.relayout,
        repaint: base.repaint || other.repaint,
        clipboard: other.clipboard.or(base.clipboard),
        activated: other.activated.or(base.activated),
        color_picker: other.color_picker.or(base.color_picker),
    }
}

fn chain(tree: &Tree, node: NodeId) -> Vec<NodeId> {
    let mut chain = vec![node];
    let mut current = tree.parent(node);
    while let Some(id) = current {
        chain.push(id);
        current = tree.parent(id);
    }
    chain
}

fn set_attr(tree: &mut Tree, node: NodeId, name: &str, value: &str) {
    let attrs = &mut tree.node_mut(node).attrs;
    attrs.retain(|(key, _)| !key.eq_ignore_ascii_case(name));
    attrs.push((name.to_string(), value.to_string()));
}

fn remove_attr(tree: &mut Tree, node: NodeId, name: &str) {
    tree.node_mut(node)
        .attrs
        .retain(|(key, _)| !key.eq_ignore_ascii_case(name));
}

fn set_class(tree: &mut Tree, node: NodeId, class: &str, on: bool) {
    let classes = &mut tree.node_mut(node).classes;
    let exists = classes.iter().any(|candidate| candidate == class);
    if on && !exists {
        classes.push(class.to_string());
    } else if !on && exists {
        classes.retain(|candidate| candidate != class);
    }
}

/// 元素是否带某个 class。
fn has_class(tree: &Tree, node: NodeId, class: &str) -> bool {
    tree.is_element(node) && tree.has_class(node, class)
}

/// 元素下所有带指定 class 的后代（不含自身，按文档顺序）。
fn descendants_with_class(tree: &Tree, root: NodeId, class: &str) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack: Vec<NodeId> = tree.children(root).iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        if has_class(tree, id, class) {
            out.push(id);
        }
        for &child in tree.children(id).iter().rev() {
            stack.push(child);
        }
    }
    out
}

/// 元素下所有指定标签的后代（不含自身，按文档顺序）。
fn descendants_with_tag(tree: &Tree, root: NodeId, tag: &str) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack: Vec<NodeId> = tree.children(root).iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        if tree.is_element(id) && tree.node(id).tag == tag {
            out.push(id);
        }
        for &child in tree.children(id).iter().rev() {
            stack.push(child);
        }
    }
    out
}

/// 最近的带 `class` 的祖先（含自身）。
fn ancestor_with_class(tree: &Tree, node: NodeId, class: &str) -> Option<NodeId> {
    let mut current = Some(node);
    while let Some(id) = current {
        if has_class(tree, id, class) {
            return Some(id);
        }
        current = tree.parent(id);
    }
    None
}

/// 选项卡按钮：`.f-tabs__tab`（等价 `initTabs` 的 `tabs.querySelectorAll('.f-tabs__tab')`）。
fn is_tab(tree: &Tree, node: NodeId) -> bool {
    has_class(tree, node, "f-tabs__tab")
}

/// 文档里第一个 `data-tab-panel` 等于 `key` 的元素（等价 `doc.querySelector`）。
fn panel_for(tree: &Tree, key: &str) -> Option<NodeId> {
    let mut found = None;
    tree.walk(|id| {
        if found.is_none() && tree.is_element(id) && tree.attr(id, "data-tab-panel") == Some(key) {
            found = Some(id);
        }
    });
    found
}

/// 同组里的上一个 / 下一个选项卡（方向键只移动焦点，不激活）。
fn sibling_tab(tree: &Tree, tab: NodeId, backwards: bool) -> Option<NodeId> {
    let root = ancestor_with_class(tree, tab, "f-tabs")?;
    let tabs = descendants_with_class(tree, root, "f-tabs__tab");
    let index = tabs.iter().position(|id| *id == tab)?;
    let next = if backwards {
        (index + tabs.len() - 1) % tabs.len()
    } else {
        (index + 1) % tabs.len()
    };
    Some(tabs[next])
}

/// 分段控件里的按钮：`.f-segmented` 下的 `button`。
fn is_segmented_item(tree: &Tree, node: NodeId) -> bool {
    tree.is_element(node)
        && tree.node(node).tag == "button"
        && ancestor_with_class(tree, node, "f-segmented").is_some()
}

/// 分段控件单选：把 `is-active` 移到 `item` 上。
fn activate_segmented(tree: &mut Tree, item: NodeId) -> bool {
    let Some(root) = ancestor_with_class(tree, item, "f-segmented") else {
        return false;
    };
    let items = descendants_with_tag(tree, root, "button");
    if !items.contains(&item) {
        return false;
    }
    for id in items {
        set_class(tree, id, "is-active", id == item);
    }
    true
}

/// 可标记元素（HTML 的 labelable element）。
fn is_labelable(tree: &Tree, node: NodeId) -> bool {
    tree.is_element(node)
        && matches!(
            tree.node(node).tag.as_str(),
            "button" | "input" | "meter" | "output" | "progress" | "select" | "textarea"
        )
}

/// `<label>` 关联的控件：优先 `for` 指向的 `id`，否则树里第一个可标记后代。
fn label_control(tree: &Tree, label: NodeId) -> Option<NodeId> {
    if let Some(id) = tree.attr(label, "for") {
        let mut found = None;
        tree.walk(|candidate| {
            if found.is_none()
                && tree.is_element(candidate)
                && tree.node(candidate).id.as_deref() == Some(id)
            {
                found = Some(candidate);
            }
        });
        if found.is_some() {
            return found;
        }
    }
    let mut stack: Vec<NodeId> = tree.children(label).iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        if !tree.is_element(id) {
            continue;
        }
        if is_labelable(tree, id) {
            return Some(id);
        }
        for &child in tree.children(id).iter().rev() {
            stack.push(child);
        }
    }
    None
}

fn is_control(tree: &Tree, node: NodeId) -> bool {
    if !tree.is_element(node) {
        return false;
    }
    let tag = tree.node(node).tag.as_str();
    match tag {
        "button" | "select" | "summary" => true,
        "a" | "area" => tree.attr(node, "href").is_some(),
        "input" => true,
        _ => is_tab(tree, node) || is_collapse_head(tree, node),
    }
}

/// 激活控件：选项卡切换、分段单选、折叠分区、复选框 / 单选框勾选、按钮上报。
fn activate_control(tree: &mut Tree, node: NodeId) -> Effects {
    if is_tab(tree, node) && activate_tab(tree, node) {
        return Effects::restyle();
    }
    if is_segmented_item(tree, node) && activate_segmented(tree, node) {
        return Effects {
            restyle: true,
            activated: Some(node),
            ..Effects::default()
        };
    }
    if is_collapse_head(tree, node) && toggle_collapse(tree, node) {
        return Effects {
            restyle: true,
            relayout: true,
            repaint: true,
            ..Effects::default()
        };
    }
    let tag = tree.node(node).tag.clone();
    if tag == "input" {
        let kind = tree.attr(node, "type").unwrap_or("text").to_ascii_lowercase();
        match kind.as_str() {
            "checkbox" => {
                let checked = tree.attr(node, "checked").is_some();
                if checked {
                    remove_attr(tree, node, "checked");
                } else {
                    set_attr(tree, node, "checked", "");
                }
                tree.node_mut(node).state.checked = !checked;
                return Effects::restyle();
            }
            "color" => {
                // 取色器不自己改值：宿主弹系统对话框，再把结果写回 `value`。
                return Effects {
                    color_picker: Some(node),
                    ..Effects::default()
                };
            }
            "radio" => {
                let name = tree.attr(node, "name").map(str::to_string);
                if let Some(name) = name {
                    let mut radios = Vec::new();
                    tree.walk(|id| {
                        if id != node
                            && tree.node(id).tag == "input"
                            && tree.attr(id, "type").is_some_and(|kind| kind.eq_ignore_ascii_case("radio"))
                            && tree.attr(id, "name") == Some(name.as_str())
                        {
                            radios.push(id);
                        }
                    });
                    for id in radios {
                        remove_attr(tree, id, "checked");
                        tree.node_mut(id).state.checked = false;
                    }
                }
                set_attr(tree, node, "checked", "");
                tree.node_mut(node).state.checked = true;
                return Effects::restyle();
            }
            _ => {}
        }
    }
    Effects {
        activated: Some(node),
        ..Effects::default()
    }
}

/// 等价 `initTabs` 的 `activate(btn)`：
/// 每个按钮都写 `is-active` / `aria-selected` / `role="tab"`，
/// 并按 `data-tab` 找到的面板设置 `hidden`。
fn activate_tab(tree: &mut Tree, tab: NodeId) -> bool {
    let Some(root) = ancestor_with_class(tree, tab, "f-tabs") else {
        return false;
    };
    let tabs = descendants_with_class(tree, root, "f-tabs__tab");
    if !tabs.contains(&tab) {
        return false;
    }
    let entries: Vec<(NodeId, Option<NodeId>)> = tabs
        .iter()
        .map(|&id| {
            let panel = tree
                .attr(id, "data-tab")
                .and_then(|key| panel_for(tree, key));
            (id, panel)
        })
        .collect();
    for (id, panel) in entries {
        let on = id == tab;
        set_class(tree, id, "is-active", on);
        set_attr(tree, id, "aria-selected", if on { "true" } else { "false" });
        set_attr(tree, id, "role", "tab");
        if let Some(panel) = panel {
            if on {
                remove_attr(tree, panel, "hidden");
            } else {
                set_attr(tree, panel, "hidden", "");
            }
        }
    }
    true
}

/// 等价 `Folio.initTabs`：给每个 `.f-tabs` 接线并做一次初始激活。
///
/// 容器写 `role="tablist"` 与 `data-f-tabs="1"`（已接线过的容器跳过），
/// 初始选项卡取第一个带 `is-active` 的按钮，没有则取第一个按钮。返回新接线的容器数。
pub fn init_tabs(tree: &mut Tree) -> usize {
    let mut roots = Vec::new();
    tree.walk(|id| {
        if has_class(tree, id, "f-tabs") && tree.attr(id, "data-f-tabs").is_none() {
            roots.push(id);
        }
    });
    for &root in &roots {
        set_attr(tree, root, "role", "tablist");
        set_attr(tree, root, "data-f-tabs", "1");
        let tabs = descendants_with_class(tree, root, "f-tabs__tab");
        let initial = tabs
            .iter()
            .copied()
            .find(|&id| tree.has_class(id, "is-active"))
            .or_else(|| tabs.first().copied());
        if let Some(initial) = initial {
            activate_tab(tree, initial);
        }
    }
    roots.len()
}

/// 折叠分区的头部：已接线（`data-f-collapse="1"`）的 `.f-section__head`。
///
/// 只有 [`init_collapse`] 接线过的头部才是控件——等价原版 `bindCollapse` 里
/// 「未绑定时点击无效」的语义。
fn is_collapse_head(tree: &Tree, node: NodeId) -> bool {
    has_class(tree, node, "f-section__head") && tree.attr(node, "data-f-collapse") == Some("1")
}

/// 等价 `bindCollapse` 的 `toggle`：切 `.f-section` 的 `is-collapsed` 并同步 `aria-expanded`。
fn toggle_collapse(tree: &mut Tree, head: NodeId) -> bool {
    let Some(section) = ancestor_with_class(tree, head, "f-section") else {
        return false;
    };
    let collapsed = !has_class(tree, section, "is-collapsed");
    set_class(tree, section, "is-collapsed", collapsed);
    set_attr(
        tree,
        head,
        "aria-expanded",
        if collapsed { "false" } else { "true" },
    );
    true
}

/// 等价 `Folio.initCollapse`：给每个 `.f-section` 的头部接线，返回新接线的分区数。
///
/// 逐条照抄 `bindCollapse`：取分区里第一个 `.f-section__head`；带 `is-non-collapsible`
/// 或已接线的跳过；其余写 `data-f-collapse="1"` / `role="button"` / `tabindex="0"`，
/// 并按当前 `is-collapsed` 同步 `aria-expanded`。
pub fn init_collapse(tree: &mut Tree) -> usize {
    let mut sections = Vec::new();
    tree.walk(|id| {
        if has_class(tree, id, "f-section") {
            sections.push(id);
        }
    });
    let mut bound = 0;
    for section in sections {
        let Some(head) = descendants_with_class(tree, section, "f-section__head")
            .into_iter()
            .next()
        else {
            continue;
        };
        if has_class(tree, head, "is-non-collapsible") {
            continue;
        }
        if tree.attr(head, "data-f-collapse") == Some("1") {
            continue;
        }
        set_attr(tree, head, "data-f-collapse", "1");
        set_attr(tree, head, "role", "button");
        set_attr(tree, head, "tabindex", "0");
        let collapsed = has_class(tree, section, "is-collapsed");
        set_attr(
            tree,
            head,
            "aria-expanded",
            if collapsed { "false" } else { "true" },
        );
        bound += 1;
    }
    bound
}

/// 是否可编辑（`input` 的文本类、`textarea`、`contenteditable`）。
pub fn is_editable(tree: &Tree, node: NodeId) -> bool {
    if !tree.is_element(node) {
        return false;
    }
    match tree.node(node).tag.as_str() {
        "textarea" => true,
        "input" => !matches!(
            tree.attr(node, "type")
                .unwrap_or("text")
                .to_ascii_lowercase()
                .as_str(),
            "checkbox" | "radio" | "button" | "submit" | "reset" | "color" | "range" | "file"
        ),
        _ => tree
            .attr(node, "contenteditable")
            .is_some_and(|value| value != "false"),
    }
}

/// 可编辑元素的文本内容。
pub fn editable_text(tree: &Tree, node: NodeId) -> String {
    if tree.node(node).tag == "input" {
        return tree.attr(node, "value").unwrap_or("").to_string();
    }
    let mut out = String::new();
    collect_text(tree, node, &mut out);
    out
}

fn collect_text(tree: &Tree, node: NodeId, out: &mut String) {
    for &child in tree.children(node) {
        if tree.is_element(child) {
            collect_text(tree, child, out);
        } else {
            out.push_str(&tree.node(child).text);
        }
    }
}

/// 把文本写回可编辑元素。
pub fn set_editable_text(tree: &mut Tree, node: NodeId, text: &str) {
    if tree.node(node).tag == "input" {
        set_attr(tree, node, "value", text);
        return;
    }
    let mut texts = Vec::new();
    collect_text_nodes(tree, node, &mut texts);
    match texts.split_first() {
        Some((first, rest)) => {
            tree.node_mut(*first).text = text.to_string();
            for id in rest {
                tree.node_mut(*id).text.clear();
            }
        }
        None => {
            let child = tree.text(text);
            tree.append(node, child);
        }
    }
}

fn collect_text_nodes(tree: &Tree, node: NodeId, out: &mut Vec<NodeId>) {
    for &child in tree.children(node) {
        if tree.is_element(child) {
            collect_text_nodes(tree, child, out);
        } else {
            out.push(child);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_layout::{LayoutKind, LayoutNode, LayoutTree};
    use folio_style::computed::ComputedStyle;

    fn styled_node() -> StyledNode {
        StyledNode {
            style: ComputedStyle::default(),
            before: None,
            after: None,
            placeholder: None,
            swatch_wrapper: None,
            swatch: None,
        }
    }

    fn layout_node(source: NodeId, x: f32, y: f32, w: f32, h: f32) -> LayoutNode {
        LayoutNode {
            kind: LayoutKind::Element,
            source,
            parent: None,
            children: Vec::new(),
            x,
            y,
            width: w,
            height: h,
            content_x: x,
            content_y: y,
            content_width: w,
            content_height: h,
            padding: [0.0; 4],
            border: [0.0; 4],
            scroll_width: w,
            scroll_height: h,
            text: None,
            text_x: x,
            text_y: y,
            baseline: None,
        }
    }

    /// 一个可点击的按钮 + 一个输入框。
    fn scene() -> (Tree, Vec<StyledNode>, LayoutTree) {
        let mut tree = Tree::new();
        let root = tree.element("div");
        let button = tree.element("button");
        tree.class(button, "f-btn");
        let label = tree.text("保存");
        tree.append(button, label);
        let input = tree.element("input");
        tree.set_attr(input, "value", "初始");
        tree.append(root, button);
        tree.append(root, input);
        tree.set_root(root);

        let styled = vec![styled_node(), styled_node(), styled_node(), styled_node()];
        let mut nodes = vec![
            layout_node(0, 0.0, 0.0, 400.0, 200.0),
            layout_node(1, 0.0, 0.0, 100.0, 40.0),
            layout_node(2, 0.0, 0.0, 100.0, 40.0),
            layout_node(3, 0.0, 50.0, 200.0, 40.0),
        ];
        nodes[0].children = vec![1, 3];
        nodes[1].children = vec![2];
        nodes[1].parent = Some(0);
        nodes[2].parent = Some(1);
        nodes[2].kind = LayoutKind::Text;
        nodes[3].parent = Some(0);
        let layout = LayoutTree {
            nodes,
            root: Some(0),
            index: vec![Some(0), Some(1), Some(2), Some(3)],
        };
        (tree, styled, layout)
    }

    #[test]
    fn color_input_reports_picker_instead_of_activation() {
        let mut tree = Tree::new();
        let root = tree.element("div");
        let picker = tree.element("input");
        tree.set_attr(picker, "type", "color");
        tree.set_attr(picker, "value", "#dc6a12");
        tree.append(root, picker);
        tree.set_root(root);

        let styled = vec![styled_node(), styled_node()];
        let mut nodes = vec![
            layout_node(0, 0.0, 0.0, 400.0, 200.0),
            layout_node(1, 0.0, 0.0, 40.0, 24.0),
        ];
        nodes[0].children = vec![1];
        nodes[1].parent = Some(0);
        let layout = LayoutTree {
            nodes,
            root: Some(0),
            index: vec![Some(0), Some(1)],
        };

        let mut session = Session::new();
        session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::PointerDown {
                x: 5.0,
                y: 5.0,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        );
        let effects = session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::PointerUp {
                x: 5.0,
                y: 5.0,
                button: PointerButton::Primary,
            },
        );
        assert_eq!(effects.color_picker, Some(1));
        assert_eq!(effects.activated, None, "取色器不走通用激活");
        assert_eq!(tree.attr(1, "value"), Some("#dc6a12"), "宿主写回前不动 value");

        // 宿主弹完对话框后写回。
        assert!(crate::colorpicker::apply_color(
            &mut tree,
            1,
            crate::colorpicker::Rgb::new(59, 130, 246)
        ));
        assert_eq!(tree.attr(1, "value"), Some("#3b82f6"));
    }

    #[test]
    fn hover_and_active_follow_the_hit_chain() {
        let (mut tree, styled, layout) = scene();
        let mut session = Session::new();
        let effects = session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::PointerMove { x: 10.0, y: 10.0 },
        );
        assert!(effects.restyle);
        assert_eq!(session.hover(), Some(1));
        assert!(tree.node(1).state.hover);
        assert!(tree.node(0).state.hover, "祖先同样处于 hover");
        assert!(!tree.node(3).state.hover);

        session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::PointerMove { x: 10.0, y: 60.0 },
        );
        assert_eq!(session.hover(), Some(3));
        assert!(!tree.node(1).state.hover);
        assert!(tree.node(3).state.hover);

        session.apply(&mut tree, &styled, &layout, InputEvent::PointerLeave);
        assert_eq!(session.hover(), None);
        assert!(!tree.node(3).state.hover);
    }

    #[test]
    fn pointer_down_focuses_and_up_activates() {
        let (mut tree, styled, layout) = scene();
        let mut session = Session::new();
        session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::PointerDown {
                x: 10.0,
                y: 10.0,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        );
        assert_eq!(session.focus(), Some(1));
        assert!(tree.node(1).state.focus);
        assert!(!tree.node(1).state.focus_visible, "指针点击不显示焦点环");
        assert!(tree.node(1).state.active);

        let effects = session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::PointerUp {
                x: 10.0,
                y: 10.0,
                button: PointerButton::Primary,
            },
        );
        assert_eq!(effects.activated, Some(1));
        assert!(!tree.node(1).state.active);
    }

    #[test]
    fn tab_walks_focus_and_shows_focus_ring() {
        let (mut tree, styled, layout) = scene();
        let mut session = Session::new();
        let effects = session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::KeyDown {
                key: Key::Tab,
                modifiers: Modifiers::NONE,
                repeat: false,
            },
        );
        assert!(effects.restyle);
        assert_eq!(session.focus(), Some(1));
        assert!(tree.node(1).state.focus_visible, "键盘操作显示焦点环");

        session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::KeyDown {
                key: Key::Tab,
                modifiers: Modifiers::NONE,
                repeat: false,
            },
        );
        assert_eq!(session.focus(), Some(3));
        assert!(!tree.node(1).state.focus);

        // Shift+Tab 回到上一个
        session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::KeyDown {
                key: Key::Tab,
                modifiers: Modifiers::shift(),
                repeat: false,
            },
        );
        assert_eq!(session.focus(), Some(1));
    }

    #[test]
    fn typing_and_ime_update_the_input_value() {
        let (mut tree, styled, layout) = scene();
        let mut session = Session::new();
        session.set_focus(&mut tree, Some(3));
        assert_eq!(session.editing().map(|editing| editing.text()), Some("初始"));

        let effects = session.apply(&mut tree, &styled, &layout, InputEvent::Text("A".into()));
        assert!(effects.relayout);
        assert_eq!(tree.attr(3, "value"), Some("初始A"));

        // IME 组合
        session.apply(&mut tree, &styled, &layout, InputEvent::CompositionStart);
        session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::CompositionUpdate {
                text: "ni".into(),
                cursor: 2,
            },
        );
        assert_eq!(tree.attr(3, "value"), Some("初始Ani"));
        session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::CompositionEnd { text: "你".into() },
        );
        assert_eq!(tree.attr(3, "value"), Some("初始A你"));
        assert_eq!(session.editing().map(|editing| editing.text()), Some("初始A你"));
    }

    #[test]
    fn copy_cut_and_paste() {
        let (mut tree, styled, layout) = scene();
        let mut session = Session::new();
        session.set_focus(&mut tree, Some(3));
        session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::KeyDown {
                key: Key::Char('a'),
                modifiers: Modifiers::ctrl(),
                repeat: false,
            },
        );
        let effects = session.apply(&mut tree, &styled, &layout, InputEvent::Copy);
        assert_eq!(effects.clipboard.as_deref(), Some("初始"));

        let effects = session.apply(&mut tree, &styled, &layout, InputEvent::Cut);
        assert_eq!(effects.clipboard.as_deref(), Some("初始"));
        assert_eq!(tree.attr(3, "value"), Some(""));

        session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::Paste("粘贴".into()),
        );
        assert_eq!(tree.attr(3, "value"), Some("粘贴"));
    }

    #[test]
    fn checkbox_toggles_on_click() {
        let mut tree = Tree::new();
        let root = tree.element("div");
        let checkbox = tree.element("input");
        tree.set_attr(checkbox, "type", "checkbox");
        tree.append(root, checkbox);
        tree.set_root(root);
        let styled = vec![styled_node(), styled_node()];
        let mut nodes = vec![
            layout_node(0, 0.0, 0.0, 100.0, 100.0),
            layout_node(1, 0.0, 0.0, 20.0, 20.0),
        ];
        nodes[0].children = vec![1];
        nodes[1].parent = Some(0);
        let layout = LayoutTree {
            nodes,
            root: Some(0),
            index: vec![Some(0), Some(1)],
        };

        let mut session = Session::new();
        session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::PointerDown {
                x: 5.0,
                y: 5.0,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        );
        session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::PointerUp {
                x: 5.0,
                y: 5.0,
                button: PointerButton::Primary,
            },
        );
        assert!(tree.attr(1, "checked").is_some());
        assert!(tree.node(1).state.checked);
    }

    /// 一次完整的左键点击（按下 + 抬起），返回抬起那次的副作用。
    fn click(
        session: &mut Session,
        tree: &mut Tree,
        styled: &[StyledNode],
        layout: &LayoutTree,
        x: f32,
        y: f32,
    ) -> Effects {
        session.apply(
            tree,
            styled,
            layout,
            InputEvent::PointerDown {
                x,
                y,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        );
        session.apply(
            tree,
            styled,
            layout,
            InputEvent::PointerUp {
                x,
                y,
                button: PointerButton::Primary,
            },
        )
    }

    #[test]
    fn tabs_follow_init_tabs_semantics() {
        // <div class="f-tabs"><button class="f-tabs__tab is-active" data-tab="t1">…</button>…</div>
        // <div data-tab-panel="t1">…</div>
        let mut tree = Tree::new();
        let root = tree.element("div");
        let tabs = tree.element("div");
        tree.class(tabs, "f-tabs");
        let tab_a = tree.element("button");
        tree.class(tab_a, "f-tabs__tab");
        tree.class(tab_a, "is-active");
        tree.set_attr(tab_a, "data-tab", "t1");
        let tab_b = tree.element("button");
        tree.class(tab_b, "f-tabs__tab");
        tree.set_attr(tab_b, "data-tab", "t2");
        let panel_a = tree.element("div");
        tree.set_attr(panel_a, "data-tab-panel", "t1");
        let panel_b = tree.element("div");
        tree.set_attr(panel_b, "data-tab-panel", "t2");
        tree.set_attr(panel_b, "hidden", "");
        tree.append(tabs, tab_a);
        tree.append(tabs, tab_b);
        tree.append(root, tabs);
        tree.append(root, panel_a);
        tree.append(root, panel_b);
        tree.set_root(root);

        assert_eq!(init_tabs(&mut tree), 1);
        assert_eq!(tree.attr(tabs, "role"), Some("tablist"));
        assert_eq!(tree.attr(tabs, "data-f-tabs"), Some("1"));
        assert_eq!(tree.attr(tab_a, "role"), Some("tab"));
        assert_eq!(tree.attr(tab_b, "role"), Some("tab"));
        assert_eq!(tree.attr(tab_a, "aria-selected"), Some("true"));
        assert_eq!(tree.attr(tab_b, "aria-selected"), Some("false"));
        assert!(tree.attr(panel_a, "hidden").is_none());
        assert!(tree.attr(panel_b, "hidden").is_some());
        // 已接线过的容器不会重复接线
        assert_eq!(init_tabs(&mut tree), 0);

        let styled = vec![styled_node(); 6];
        let mut nodes = vec![
            layout_node(0, 0.0, 0.0, 400.0, 200.0),
            layout_node(1, 0.0, 0.0, 400.0, 30.0),
            layout_node(2, 0.0, 0.0, 80.0, 30.0),
            layout_node(3, 100.0, 0.0, 80.0, 30.0),
            layout_node(4, 0.0, 50.0, 400.0, 100.0),
            layout_node(5, 0.0, 50.0, 400.0, 100.0),
        ];
        nodes[0].children = vec![1, 4, 5];
        nodes[1].children = vec![2, 3];
        for node in nodes.iter_mut().take(6).skip(1) {
            node.parent = Some(0);
        }
        nodes[2].parent = Some(1);
        nodes[3].parent = Some(1);
        let layout = LayoutTree {
            nodes,
            root: Some(0),
            index: vec![Some(0), Some(1), Some(2), Some(3), Some(4), Some(5)],
        };

        let mut session = Session::new();
        // 点击第二个选项卡 → 激活
        click(&mut session, &mut tree, &styled, &layout, 110.0, 10.0);
        assert!(tree.has_class(tab_b, "is-active"));
        assert!(!tree.has_class(tab_a, "is-active"));
        assert_eq!(tree.attr(tab_b, "aria-selected"), Some("true"));
        assert_eq!(tree.attr(tab_a, "aria-selected"), Some("false"));
        assert!(tree.attr(panel_a, "hidden").is_some());
        assert!(tree.attr(panel_b, "hidden").is_none());

        // 方向键只移动焦点，不激活（与 `initTabs` 的 keydown 一致）
        session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::KeyDown {
                key: Key::ArrowLeft,
                modifiers: Modifiers::NONE,
                repeat: false,
            },
        );
        assert_eq!(session.focus(), Some(tab_a));
        assert!(tree.has_class(tab_b, "is-active"), "方向键不改变激活项");
    }

    #[test]
    fn segmented_selects_a_single_item() {
        let mut tree = Tree::new();
        let root = tree.element("div");
        let segmented = tree.element("div");
        tree.class(segmented, "f-segmented");
        let first = tree.element("button");
        tree.set_attr(first, "type", "button");
        tree.class(first, "is-active");
        let second = tree.element("button");
        tree.set_attr(second, "type", "button");
        tree.append(segmented, first);
        tree.append(segmented, second);
        tree.append(root, segmented);
        tree.set_root(root);

        let styled = vec![styled_node(); 4];
        let mut nodes = vec![
            layout_node(0, 0.0, 0.0, 300.0, 100.0),
            layout_node(1, 0.0, 0.0, 200.0, 30.0),
            layout_node(2, 0.0, 0.0, 100.0, 30.0),
            layout_node(3, 100.0, 0.0, 100.0, 30.0),
        ];
        nodes[0].children = vec![1];
        nodes[1].children = vec![2, 3];
        nodes[1].parent = Some(0);
        nodes[2].parent = Some(1);
        nodes[3].parent = Some(1);
        let layout = LayoutTree {
            nodes,
            root: Some(0),
            index: vec![Some(0), Some(1), Some(2), Some(3)],
        };

        let mut session = Session::new();
        let effects = click(&mut session, &mut tree, &styled, &layout, 110.0, 10.0);
        assert!(effects.restyle);
        assert_eq!(effects.activated, Some(second));
        assert!(tree.has_class(second, "is-active"));
        assert!(!tree.has_class(first, "is-active"));
    }

    #[test]
    fn clicking_a_label_toggles_its_control() {
        // <label class="f-checkbox"><input type="checkbox"><span class="f-checkbox__label">启用</span></label>
        let mut tree = Tree::new();
        let root = tree.element("div");
        let label = tree.element("label");
        tree.class(label, "f-checkbox");
        let input = tree.element("input");
        tree.set_attr(input, "type", "checkbox");
        let text = tree.element("span");
        tree.class(text, "f-checkbox__label");
        let content = tree.text("启用");
        tree.append(text, content);
        tree.append(label, input);
        tree.append(label, text);
        tree.append(root, label);
        tree.set_root(root);

        let styled = vec![styled_node(); 5];
        let mut nodes = vec![
            layout_node(0, 0.0, 0.0, 200.0, 40.0),
            layout_node(1, 0.0, 0.0, 200.0, 40.0),
            layout_node(2, 0.0, 0.0, 20.0, 20.0),
            layout_node(3, 30.0, 0.0, 60.0, 20.0),
            layout_node(4, 30.0, 0.0, 60.0, 20.0),
        ];
        nodes[4].kind = LayoutKind::Text;
        nodes[0].children = vec![1];
        nodes[1].children = vec![2, 3];
        nodes[3].children = vec![4];
        nodes[1].parent = Some(0);
        nodes[2].parent = Some(1);
        nodes[3].parent = Some(1);
        nodes[4].parent = Some(3);
        let layout = LayoutTree {
            nodes,
            root: Some(0),
            index: vec![Some(0), Some(1), Some(2), Some(3), Some(4)],
        };

        let mut session = Session::new();
        // 点文字：按 label 关联的控件转发
        click(&mut session, &mut tree, &styled, &layout, 40.0, 10.0);
        assert!(tree.attr(input, "checked").is_some());
        assert!(tree.node(input).state.checked);
        assert_eq!(session.focus(), Some(input), "label 把焦点给关联控件");

        // 直接点控件本身：只切换一次
        click(&mut session, &mut tree, &styled, &layout, 10.0, 10.0);
        assert!(tree.attr(input, "checked").is_none());
        assert!(!tree.node(input).state.checked);
    }

    #[test]
    fn collapse_head_toggles_on_click_and_keyboard() {
        // <div class="f-section"><div class="f-section__head"><span>标题</span></div><div class="f-section__body"></div></div>
        let mut tree = Tree::new();
        let root = tree.element("div");
        let section = tree.element("div");
        tree.class(section, "f-section");
        let head = tree.element("div");
        tree.class(head, "f-section__head");
        let title = tree.element("span");
        tree.append(head, title);
        let body = tree.element("div");
        tree.class(body, "f-section__body");
        tree.append(section, head);
        tree.append(section, body);
        tree.append(root, section);
        tree.set_root(root);

        assert_eq!(init_collapse(&mut tree), 1);
        assert_eq!(tree.attr(head, "data-f-collapse"), Some("1"));
        assert_eq!(tree.attr(head, "role"), Some("button"));
        assert_eq!(tree.attr(head, "tabindex"), Some("0"));
        assert_eq!(tree.attr(head, "aria-expanded"), Some("true"));
        assert_eq!(init_collapse(&mut tree), 0, "已接线的分区不重复接线");

        let styled = vec![styled_node(); 5];
        let mut nodes = vec![
            layout_node(0, 0.0, 0.0, 400.0, 200.0),
            layout_node(1, 0.0, 0.0, 400.0, 200.0),
            layout_node(2, 0.0, 0.0, 400.0, 40.0),
            layout_node(3, 10.0, 10.0, 100.0, 20.0),
            layout_node(4, 0.0, 40.0, 400.0, 160.0),
        ];
        nodes[0].children = vec![1];
        nodes[1].children = vec![2, 4];
        nodes[2].children = vec![3];
        nodes[1].parent = Some(0);
        nodes[2].parent = Some(1);
        nodes[3].parent = Some(2);
        nodes[4].parent = Some(1);
        let layout = LayoutTree {
            nodes,
            root: Some(0),
            index: vec![Some(0), Some(1), Some(2), Some(3), Some(4)],
        };

        let mut session = Session::new();
        // 点标题文字：命中链上最近的可激活元素是头部
        let effects = click(&mut session, &mut tree, &styled, &layout, 20.0, 15.0);
        assert!(effects.restyle && effects.relayout && effects.repaint);
        assert!(tree.has_class(section, "is-collapsed"));
        assert_eq!(tree.attr(head, "aria-expanded"), Some("false"));
        assert_eq!(session.focus(), Some(head), "tabindex=0 的头部可聚焦");

        // 键盘 Enter 切回来
        session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::KeyDown {
                key: Key::Enter,
                modifiers: Modifiers::NONE,
                repeat: false,
            },
        );
        assert!(!tree.has_class(section, "is-collapsed"));
        assert_eq!(tree.attr(head, "aria-expanded"), Some("true"));
    }

    #[test]
    fn non_collapsible_section_is_skipped() {
        let mut tree = Tree::new();
        let root = tree.element("div");
        let section = tree.element("div");
        tree.class(section, "f-section");
        let head = tree.element("div");
        tree.class(head, "f-section__head");
        tree.class(head, "is-non-collapsible");
        tree.append(section, head);
        tree.append(root, section);
        tree.set_root(root);

        assert_eq!(init_collapse(&mut tree), 0);
        assert!(tree.attr(head, "data-f-collapse").is_none());
    }

    #[test]
    fn wheel_scrolls_the_nearest_scrollable_ancestor() {
        let mut tree = Tree::new();
        let root = tree.element("div");
        let list = tree.element("div");
        let item = tree.element("div");
        tree.append(root, list);
        tree.append(list, item);
        tree.set_root(root);

        let mut styled = vec![styled_node(), styled_node(), styled_node()];
        styled[1].style.overflow_y = folio_style::computed::Overflow::Auto;
        let mut nodes = vec![
            layout_node(0, 0.0, 0.0, 400.0, 300.0),
            layout_node(1, 0.0, 0.0, 400.0, 300.0),
            layout_node(2, 0.0, 0.0, 400.0, 900.0),
        ];
        nodes[0].children = vec![1];
        nodes[1].children = vec![2];
        nodes[1].parent = Some(0);
        nodes[2].parent = Some(1);
        nodes[1].scroll_height = 900.0;
        let layout = LayoutTree {
            nodes,
            root: Some(0),
            index: vec![Some(0), Some(1), Some(2)],
        };

        let mut session = Session::new();
        let effects = session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::Wheel {
                x: 10.0,
                y: 10.0,
                dx: 0.0,
                dy: 120.0,
            },
        );
        assert!(effects.repaint);
        assert_eq!(session.scrolls().offset_of(1), (0.0, 120.0));
        // 滚到头之后不再移动
        let effects = session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::Wheel {
                x: 10.0,
                y: 10.0,
                dx: 0.0,
                dy: 10_000.0,
            },
        );
        assert_eq!(session.scrolls().offset_of(1), (0.0, 600.0));
        assert!(effects.repaint);
    }

    #[test]
    fn scrollbar_drag_and_track_paging() {
        let mut tree = Tree::new();
        let root = tree.element("div");
        let list = tree.element("div");
        tree.append(root, list);
        tree.set_root(root);

        let mut styled = vec![styled_node(), styled_node()];
        styled[1].style.overflow_y = folio_style::computed::Overflow::Auto;
        let mut nodes = vec![
            layout_node(0, 0.0, 0.0, 200.0, 100.0),
            layout_node(1, 0.0, 0.0, 200.0, 100.0),
        ];
        nodes[0].children = vec![1];
        nodes[1].parent = Some(0);
        // 内容高 400：拇指长度 = 100 × 100 / 400 = 25，可拖动行程 75，最大偏移 300
        nodes[1].scroll_height = 400.0;
        let layout = LayoutTree {
            nodes,
            root: Some(0),
            index: vec![Some(0), Some(1)],
        };

        let mut session = Session::new();
        // 轨道在容器右内侧：x 192..200
        session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::PointerMove { x: 195.0, y: 10.0 },
        );
        assert_eq!(session.hover_scrollbar(), Some(1));

        // 按住拇指（y 0..25）拖到底
        session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::PointerDown {
                x: 195.0,
                y: 10.0,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        );
        session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::PointerMove { x: 195.0, y: 85.0 },
        );
        assert_eq!(session.scrolls().offset_of(1), (0.0, 300.0));
        session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::PointerUp {
                x: 195.0,
                y: 85.0,
                button: PointerButton::Primary,
            },
        );

        // 点拇指上方的轨道：向上翻一页（可视高度 100）
        session.apply(
            &mut tree,
            &styled,
            &layout,
            InputEvent::PointerDown {
                x: 195.0,
                y: 5.0,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        );
        assert_eq!(session.scrolls().offset_of(1), (0.0, 200.0));
    }
}
