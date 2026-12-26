//! 无障碍树：从（源树、计算样式、布局、滚动、焦点）构建 UIA 片段。
//!
//! 这一层是纯数据，不碰 COM，可以直接单测；COM 侧见 [`crate::provider`]。

use std::collections::HashMap;

use folio_input::{is_focusable, ScrollState};
use folio_layout::{sticky_offsets, LayoutId, LayoutTree};
use folio_style::computed::Overflow;
use folio_style::{NodeId, StyledNode, Tree};

use crate::role::{role_of, Role};

/// 三态勾选（对应 `ToggleState`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Checked {
    Off,
    On,
    Indeterminate,
}

/// 范围值（`input[type=range]` / `progress` / `meter`）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RangeInfo {
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub read_only: bool,
}

/// 滚动容器的几何与当前位置。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollInfo {
    pub offset_x: f32,
    pub offset_y: f32,
    pub max_x: f32,
    pub max_y: f32,
    pub view_width: f32,
    pub view_height: f32,
}

/// 节点支持的 UIA 模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Patterns {
    pub invoke: bool,
    pub value: bool,
    pub toggle: bool,
    pub range_value: bool,
    pub expand_collapse: bool,
    pub scroll: bool,
    pub selection_item: bool,
}

/// 一个无障碍节点。
#[derive(Debug, Clone, PartialEq)]
pub struct A11yNode {
    /// 源 DOM 节点 id。
    pub source: NodeId,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub role: Role,
    pub name: String,
    pub help: String,
    pub automation_id: String,
    pub class_name: String,
    /// 视口坐标下的 border box：`[x, y, width, height]`（已叠加祖先滚动与 sticky 偏移）。
    pub rect: [f32; 4],
    pub enabled: bool,
    pub offscreen: bool,
    pub focusable: bool,
    pub focused: bool,
    pub checked: Option<Checked>,
    pub selected: bool,
    pub expanded: Option<bool>,
    pub value: Option<String>,
    pub read_only: bool,
    pub range: Option<RangeInfo>,
    pub scroll: Option<ScrollInfo>,
    pub patterns: Patterns,
}

/// 整棵无障碍树。
#[derive(Debug, Clone, Default)]
pub struct A11yTree {
    pub nodes: Vec<A11yNode>,
    pub root: Option<usize>,
    /// 源 `NodeId` → 无障碍节点下标。
    pub index: Vec<Option<usize>>,
}

/// 构建无障碍树所需的输入。
pub struct A11yInput<'a> {
    pub tree: &'a Tree,
    pub styled: &'a [StyledNode],
    pub layout: &'a LayoutTree,
    pub scrolls: &'a ScrollState,
    pub focus: Option<NodeId>,
    /// 视口尺寸，用于判定是否离屏。
    pub viewport: (f32, f32),
}

/// `GetRuntimeId` 的前缀（`UiaAppendRuntimeId`）。
pub const APPEND_RUNTIME_ID: i32 = 3;

impl A11yTree {
    /// 源节点对应的无障碍节点。
    pub fn node_of_source(&self, source: NodeId) -> Option<&A11yNode> {
        self.index.get(source).copied().flatten().map(|index| &self.nodes[index])
    }

    /// 当前持有焦点的节点下标。
    pub fn focused_index(&self) -> Option<usize> {
        self.nodes.iter().position(|node| node.focused)
    }

    /// 当前持有焦点的源节点 id。
    pub fn focused_source(&self) -> Option<NodeId> {
        self.focused_index().map(|index| self.nodes[index].source)
    }

    /// 视口坐标下的稳定 runtime id。
    pub fn runtime_id(&self, index: usize) -> [i32; 2] {
        let source = self.nodes.get(index).map_or(0, |node| node.source);
        [APPEND_RUNTIME_ID, source as i32]
    }

    /// 命中点所在的最深节点（后绘制的子节点优先）。
    pub fn deepest_at(&self, x: f32, y: f32) -> Option<usize> {
        let mut current = self.root?;
        if !self.contains(current, x, y) {
            return None;
        }
        for _ in 0..self.nodes.len() {
            let next = self.nodes[current]
                .children
                .iter()
                .rev()
                .copied()
                .find(|&child| self.contains(child, x, y));
            match next {
                Some(child) => current = child,
                None => break,
            }
        }
        Some(current)
    }

    fn contains(&self, index: usize, x: f32, y: f32) -> bool {
        let Some(node) = self.nodes.get(index) else {
            return false;
        };
        let [left, top, width, height] = node.rect;
        width > 0.0
            && height > 0.0
            && x >= left
            && x < left + width
            && y >= top
            && y < top + height
    }
}

/// 构建无障碍树。
pub fn build(input: &A11yInput<'_>) -> A11yTree {
    let A11yInput {
        tree,
        styled,
        layout,
        scrolls,
        ..
    } = *input;
    let sticky = sticky_offsets(layout, styled, &|node: usize| scrolls.offset_of(node));
    let mut out = A11yTree {
        nodes: Vec::new(),
        root: None,
        index: vec![None; tree.len()],
    };
    let Some(root) = tree.root() else {
        return out;
    };

    let mut stack: Vec<(NodeId, Option<usize>, bool)> = vec![(root, None, false)];
    while let Some((id, parent, inherited_hidden)) = stack.pop() {
        // `aria-hidden` 对自身和整棵子树生效。
        let hidden = inherited_hidden || is_aria_hidden(tree, id);
        let mut next_parent = parent;
        if !hidden {
            if let Some(role) = role_of(tree, id).filter(|_| exposed(tree, styled, layout, id)) {
                let index = out.nodes.len();
                out.nodes.push(node_of(input, &sticky, id, role, parent));
                out.index[id] = Some(index);
                if out.root.is_none() && parent.is_none() {
                    out.root = Some(index);
                }
                if let Some(parent) = parent {
                    out.nodes[parent].children.push(index);
                }
                next_parent = Some(index);
            }
        }
        for &child in tree.children(id).iter().rev() {
            stack.push((child, next_parent, hidden));
        }
    }
    out
}

fn is_aria_hidden(tree: &Tree, id: NodeId) -> bool {
    tree.attr(id, "aria-hidden")
        .is_some_and(|value| value.eq_ignore_ascii_case("true"))
}

/// 节点是否进入无障碍树：有布局盒且可见（`aria-hidden` 由遍历时按子树处理）。
fn exposed(tree: &Tree, styled: &[StyledNode], layout: &LayoutTree, id: NodeId) -> bool {
    if !tree.is_element(id) {
        return false;
    }
    if layout.index.get(id).copied().flatten().is_none() {
        return false;
    }
    !styled
        .get(id)
        .is_some_and(|entry| entry.style.visibility.hides_paint())
}

fn node_of(
    input: &A11yInput<'_>,
    sticky: &HashMap<LayoutId, (f32, f32)>,
    id: NodeId,
    role: Role,
    parent: Option<usize>,
) -> A11yNode {
    let A11yInput {
        tree,
        styled,
        layout,
        scrolls,
        focus,
        viewport,
    } = *input;
    let layout_id = layout.index.get(id).copied().flatten();
    let rect = layout_id.map_or([0.0; 4], |id| rect_of(layout, scrolls, sticky, id));
    let disabled = is_disabled(tree, id);
    let expanded = tree.attr(id, "aria-expanded").and_then(parse_bool);
    let scroll = layout_id.and_then(|layout_id| scroll_of(styled, layout, scrolls, layout_id, id));
    let range = range_of(tree, id, role, disabled);
    let patterns = patterns_of(role, expanded, scroll.is_some());
    let offscreen = rect[2] <= 0.0
        || rect[3] <= 0.0
        || rect[0] + rect[2] <= 0.0
        || rect[1] + rect[3] <= 0.0
        || rect[0] >= viewport.0
        || rect[1] >= viewport.1;

    A11yNode {
        source: id,
        parent,
        children: Vec::new(),
        role,
        name: accessible_name(tree, id, role),
        help: help_of(tree, id),
        automation_id: automation_id(tree, id),
        class_name: tree.node(id).classes.join(" "),
        rect,
        enabled: !disabled,
        offscreen,
        focusable: is_focusable(tree, styled, id),
        focused: focus == Some(id),
        checked: checked_state(tree, id, role),
        selected: is_selected(tree, id, role),
        expanded,
        value: value_of(tree, id, role),
        read_only: disabled
            || tree.attr(id, "readonly").is_some()
            || aria_bool(tree, id, "aria-readonly").unwrap_or(false),
        range,
        scroll,
        patterns,
    }
}

/// 视口坐标下的 border box：布局坐标减去祖先滚动偏移，再加上 sticky 偏移。
fn rect_of(
    layout: &LayoutTree,
    scrolls: &ScrollState,
    sticky: &HashMap<LayoutId, (f32, f32)>,
    id: LayoutId,
) -> [f32; 4] {
    let Some(node) = layout.nodes.get(id) else {
        return [0.0; 4];
    };
    let (mut x, mut y) = (node.x, node.y);
    let mut current = node.parent;
    while let Some(ancestor) = current {
        let Some(box_) = layout.nodes.get(ancestor) else {
            break;
        };
        let (offset_x, offset_y) = scrolls.offset_of(box_.source);
        x -= offset_x;
        y -= offset_y;
        current = box_.parent;
    }
    if let Some((offset_x, offset_y)) = sticky.get(&id) {
        x += offset_x;
        y += offset_y;
    }
    [x, y, node.width, node.height]
}

/// 折叠空白：首尾去空白，内部连续空白压成一个空格。
fn collapse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pending_space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            pending_space = !out.is_empty();
            continue;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        out.push(ch);
    }
    out
}

fn collect_text(tree: &Tree, node: NodeId, out: &mut String) {
    for &child in tree.children(node) {
        if tree.is_element(child) {
            collect_text(tree, child, out);
        } else {
            out.push_str(&tree.node(child).text);
            out.push(' ');
        }
    }
}

fn text_content(tree: &Tree, node: NodeId) -> String {
    let mut out = String::new();
    collect_text(tree, node, &mut out);
    collapse(&out)
}

fn find_by_id(tree: &Tree, id: &str) -> Option<NodeId> {
    let mut found = None;
    tree.walk(|candidate| {
        if found.is_none()
            && tree.is_element(candidate)
            && (tree.node(candidate).id.as_deref() == Some(id)
                || tree.attr(candidate, "id") == Some(id))
        {
            found = Some(candidate);
        }
    });
    found
}

fn automation_id(tree: &Tree, node: NodeId) -> String {
    tree.node(node)
        .id
        .clone()
        .or_else(|| tree.attr(node, "id").map(str::to_string))
        .unwrap_or_default()
}

fn is_descendant(tree: &Tree, node: NodeId, ancestor: NodeId) -> bool {
    let mut current = tree.parent(node);
    while let Some(id) = current {
        if id == ancestor {
            return true;
        }
        current = tree.parent(id);
    }
    false
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn aria_bool(tree: &Tree, node: NodeId, name: &str) -> Option<bool> {
    tree.attr(node, name).and_then(parse_bool)
}

fn is_disabled(tree: &Tree, node: NodeId) -> bool {
    tree.attr(node, "disabled").is_some()
        || tree.node(node).state.disabled
        || aria_bool(tree, node, "aria-disabled").unwrap_or(false)
}

fn is_labelable(tree: &Tree, node: NodeId) -> bool {
    matches!(
        tree.node(node).tag.as_str(),
        "input" | "textarea" | "select" | "meter" | "progress" | "output"
    )
}

/// `<label for>` 或祖先 `<label>` 的文本。
fn label_text(tree: &Tree, node: NodeId) -> Option<String> {
    let id = automation_id(tree, node);
    if !id.is_empty() {
        let mut found = None;
        tree.walk(|candidate| {
            if found.is_some() {
                return;
            }
            if tree.is_element(candidate)
                && tree.node(candidate).tag == "label"
                && tree.attr(candidate, "for") == Some(id.as_str())
            {
                let text = text_content(tree, candidate);
                if !text.is_empty() {
                    found = Some(text);
                }
            }
        });
        if found.is_some() {
            return found;
        }
    }
    let mut current = tree.parent(node);
    while let Some(ancestor) = current {
        if tree.is_element(ancestor) && tree.node(ancestor).tag == "label" {
            let text = text_content(tree, ancestor);
            if !text.is_empty() {
                return Some(text);
            }
        }
        current = tree.parent(ancestor);
    }
    None
}

/// 无障碍名称：`aria-label` → `aria-labelledby` → `<label>` → 内容 → `title`/`alt`/`placeholder` → `value`。
fn accessible_name(tree: &Tree, node: NodeId, role: Role) -> String {
    let attribute = |name: &str| -> Option<String> {
        tree.attr(node, name)
            .map(collapse)
            .filter(|value| !value.is_empty())
    };

    if let Some(label) = attribute("aria-label") {
        return label;
    }
    if let Some(ids) = tree.attr(node, "aria-labelledby") {
        let parts: Vec<String> = ids
            .split_whitespace()
            .filter_map(|id| find_by_id(tree, id))
            .map(|target| text_content(tree, target))
            .filter(|text| !text.is_empty())
            .collect();
        if !parts.is_empty() {
            return parts.join(" ");
        }
    }
    if is_labelable(tree, node) {
        if let Some(text) = label_text(tree, node) {
            return text;
        }
    }
    if role.name_from_content() {
        let text = text_content(tree, node);
        if !text.is_empty() {
            return text;
        }
    }
    for name in ["title", "alt", "placeholder"] {
        if let Some(value) = attribute(name) {
            return value;
        }
    }
    if tree.node(node).tag == "input"
        && tree
            .attr(node, "type")
            .is_some_and(|kind| matches!(kind.to_ascii_lowercase().as_str(), "button" | "submit" | "reset"))
    {
        if let Some(value) = attribute("value") {
            return value;
        }
    }
    String::new()
}

fn help_of(tree: &Tree, node: NodeId) -> String {
    for name in ["aria-description", "title"] {
        if let Some(value) = tree.attr(node, name).map(collapse) {
            if !value.is_empty() {
                return value;
            }
        }
    }
    String::new()
}

fn checked_state(tree: &Tree, node: NodeId, role: Role) -> Option<Checked> {
    if !matches!(role, Role::CheckBox | Role::RadioButton) {
        return None;
    }
    if let Some(value) = tree.attr(node, "aria-checked") {
        return Some(match value.trim().to_ascii_lowercase().as_str() {
            "true" => Checked::On,
            "mixed" => Checked::Indeterminate,
            _ => Checked::Off,
        });
    }
    let on = tree.attr(node, "checked").is_some() || tree.node(node).state.checked;
    Some(if on { Checked::On } else { Checked::Off })
}

fn is_selected(tree: &Tree, node: NodeId, role: Role) -> bool {
    aria_bool(tree, node, "aria-selected") == Some(true)
        || tree.attr(node, "selected").is_some()
        || (role == Role::TabItem && tree.has_class(node, "is-active"))
}

/// `select` 的当前值：选中项的文本，没有就取第一项。
fn selected_option_label(tree: &Tree, node: NodeId) -> Option<String> {
    let mut chosen: Option<NodeId> = None;
    let mut first: Option<NodeId> = None;
    tree.walk(|candidate| {
        if chosen.is_some()
            || !tree.is_element(candidate)
            || tree.node(candidate).tag != "option"
            || !is_descendant(tree, candidate, node)
        {
            return;
        }
        if first.is_none() {
            first = Some(candidate);
        }
        if tree.attr(candidate, "selected").is_some() {
            chosen = Some(candidate);
        }
    });
    let text = text_content(tree, chosen.or(first)?);
    (!text.is_empty()).then_some(text)
}

fn value_of(tree: &Tree, node: NodeId, role: Role) -> Option<String> {
    match role {
        Role::Edit => Some(match tree.node(node).tag.as_str() {
            "input" => tree.attr(node, "value").unwrap_or("").to_string(),
            _ => text_content(tree, node),
        }),
        Role::ComboBox => selected_option_label(tree, node),
        Role::Slider => tree.attr(node, "value").map(str::to_string),
        _ => None,
    }
}

fn range_of(tree: &Tree, node: NodeId, role: Role, read_only: bool) -> Option<RangeInfo> {
    if !matches!(role, Role::Slider | Role::ProgressBar) {
        return None;
    }
    let number = |name: &str| {
        tree.attr(node, name)
            .and_then(|value| value.trim().parse::<f64>().ok())
    };
    Some(RangeInfo {
        value: number("value")
            .or_else(|| number("aria-valuenow"))
            .unwrap_or(0.0),
        min: number("min").or_else(|| number("aria-valuemin")).unwrap_or(0.0),
        max: number("max").or_else(|| number("aria-valuemax")).unwrap_or(100.0),
        step: number("step").unwrap_or(1.0),
        read_only,
    })
}

fn scroll_of(
    styled: &[StyledNode],
    layout: &LayoutTree,
    scrolls: &ScrollState,
    id: LayoutId,
    source: NodeId,
) -> Option<ScrollInfo> {
    let box_ = layout.nodes.get(id)?;
    let style = styled.get(source).map(|entry| &entry.style)?;
    let (max_x, max_y) = box_.scroll_range();
    let scrolls_x = matches!(style.overflow_x, Overflow::Scroll | Overflow::Auto) && max_x > 0.0;
    let scrolls_y = matches!(style.overflow_y, Overflow::Scroll | Overflow::Auto) && max_y > 0.0;
    if !scrolls_x && !scrolls_y {
        return None;
    }
    let (view_width, view_height) = box_.client_size();
    let (offset_x, offset_y) = scrolls.offset_of(source);
    Some(ScrollInfo {
        offset_x,
        offset_y,
        max_x,
        max_y,
        view_width,
        view_height,
    })
}

fn patterns_of(role: Role, expanded: Option<bool>, scrollable: bool) -> Patterns {
    let mut patterns = Patterns::default();
    match role {
        Role::Button | Role::Hyperlink | Role::MenuItem => patterns.invoke = true,
        Role::CheckBox => patterns.toggle = true,
        Role::RadioButton | Role::TabItem | Role::ListItem => patterns.selection_item = true,
        Role::Edit | Role::ComboBox => patterns.value = true,
        Role::Slider | Role::ProgressBar => patterns.range_value = true,
        _ => {}
    }
    if expanded.is_some() {
        patterns.expand_collapse = true;
    }
    if scrollable {
        patterns.scroll = true;
    }
    patterns
}
