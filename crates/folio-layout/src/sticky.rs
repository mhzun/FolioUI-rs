//! `position: sticky` 的吸顶 / 吸边偏移。
//!
//! 布局结果里的坐标是 `scroll = 0` 时的静态位置，`sticky` 的偏移**不在布局里算**
//! （taffy 对 `Position::Sticky` 不套用 inset，盒子的流内位置与 `static` 一致），
//! 而是在绘制与命中时按当前滚动量现算，这样滚动过程中不需要重排。
//!
//! ## 规则（CSS Positioned Layout Level 3 §3.4）
//!
//! - **粘性视口**：最近的滚动容器祖先（`overflow` 非 `visible` / `clip`）的 padding box，
//!   按它自己的滚动量平移到布局坐标；没有滚动容器祖先时用根盒子当视口。
//! - **包含块**：最近的非表格内部祖先（跳过 `table-row` / 行组 / `caption` / 列）的内容盒，
//!   粘性盒子的**外边距盒**必须留在其中。
//! - **偏移**：某个方向的 inset 非 `auto` 时，只有当对应边框边落在粘性视口之外才向内推；
//!   两侧都设且盒子比视口高时后算的 `bottom` / `right` 生效。
//! - **不动的情形**：未滚动、盒子本来就在视口内时偏移恒为 0（浏览器基线能对上的前提）。
//! - **嵌套**：祖先 sticky 盒子的偏移会带进视口与包含块的位置里，内层 sticky 跟着一起走。
//!
//! ## 已知简化
//!
//! - 规范里「外边距大于它到视口边的距离时用该距离代替外边距」这条没有实现；
//! - inset / 外边距的 `vw` / `vh` / `rem` 基准用根盒子尺寸与本节点字号近似。

use std::collections::HashMap;

use folio_style::computed::{ComputedStyle, Overflow, Position};
use folio_style::{NodeId, StyledNode};
use folio_values::{Length, LengthCtx};

use crate::{style_of, LayoutId, LayoutKind, LayoutNode, LayoutTree};

/// 矩形 `(x, y, width, height)`，布局坐标（不含滚动偏移）。
type Rect4 = (f32, f32, f32, f32);

/// 遍历上限：防止 `children` 成环时死循环。
const MAX_NODES: usize = 1_000_000;

/// 整棵布局树的 sticky 偏移（只记录**非零**项）。
///
/// `scroll_of` 返回每个源节点的滚动偏移。偏移按先序遍历计算：祖先的偏移会带进后代
/// 的视口与包含块位置里，因此嵌套的 sticky 盒子会跟着外层一起移动。
pub fn sticky_offsets(
    layout: &LayoutTree,
    styled: &[StyledNode],
    scroll_of: &dyn Fn(NodeId) -> (f32, f32),
) -> HashMap<LayoutId, (f32, f32)> {
    let mut shifts = HashMap::new();
    let Some(root) = layout.root else {
        return shifts;
    };
    // 绝大多数文档没有 sticky：先扫一遍样式，没有就直接返回（不分配遍历栈）。
    if !has_sticky(styled) {
        return shifts;
    }
    let mut stack = vec![(root, (0.0f32, 0.0f32))];
    let mut visited = 0usize;
    while let Some((id, inherited)) = stack.pop() {
        visited += 1;
        if visited > MAX_NODES {
            break;
        }
        let Some(node) = layout.nodes.get(id) else {
            continue;
        };
        let own = own_shift(layout, styled, scroll_of, id, inherited, &shifts);
        if own.0 != 0.0 || own.1 != 0.0 {
            shifts.insert(id, own);
        }
        let next = (inherited.0 + own.0, inherited.1 + own.1);
        for &child in node.children.iter().rev() {
            stack.push((child, next));
        }
    }
    shifts
}

/// 单个盒子的 sticky 偏移（不含祖先的偏移）。
///
/// `inherited` 是祖先 sticky 累积的偏移；`shifts` 里已经算好的祖先偏移用来平移
/// 视口与包含块。
fn own_shift(
    layout: &LayoutTree,
    styled: &[StyledNode],
    scroll_of: &dyn Fn(NodeId) -> (f32, f32),
    id: LayoutId,
    inherited: (f32, f32),
    shifts: &HashMap<LayoutId, (f32, f32)>,
) -> (f32, f32) {
    let Some(node) = layout.nodes.get(id) else {
        return (0.0, 0.0);
    };
    let style = style_of(node, styled);
    if style.position != Position::Sticky {
        return (0.0, 0.0);
    }
    let Some(viewport) = scrollport(layout, styled, scroll_of, node, shifts) else {
        return (0.0, 0.0);
    };
    let block = containing_block(layout, styled, node, shifts);
    let (base_w, base_h) = block.map_or((viewport.2, viewport.3), |rect| (rect.2, rect.3));
    let font = font_size(style);
    let (root_w, root_h) = root_size(layout);
    let ctx = |base: f32| LengthCtx::new(Some(base), font, font, root_w, root_h);

    let top = resolve(&style.top, &ctx(base_h));
    let bottom = resolve(&style.bottom, &ctx(base_h));
    let left = resolve(&style.left, &ctx(base_w));
    let right = resolve(&style.right, &ctx(base_w));
    let margin_top = resolve(&style.margin.top, &ctx(base_w)).unwrap_or(0.0);
    let margin_bottom = resolve(&style.margin.bottom, &ctx(base_w)).unwrap_or(0.0);
    let margin_left = resolve(&style.margin.left, &ctx(base_w)).unwrap_or(0.0);
    let margin_right = resolve(&style.margin.right, &ctx(base_w)).unwrap_or(0.0);

    // 盒子（已含祖先 sticky 偏移）在布局坐标里的位置。
    let x = node.x + inherited.0;
    let y = node.y + inherited.1;
    let (width, height) = (node.width, node.height);
    if !(x.is_finite() && y.is_finite() && width.is_finite() && height.is_finite()) {
        return (0.0, 0.0);
    }

    // inset：只有边框边落在视口之外才向内推。
    let mut dx = 0.0f32;
    if let Some(inset) = left {
        dx = dx.max(viewport.0 + inset - x);
    }
    if let Some(inset) = right {
        dx = dx.min(viewport.0 + viewport.2 - inset - (x + width));
    }
    let mut dy = 0.0f32;
    if let Some(inset) = top {
        dy = dy.max(viewport.1 + inset - y);
    }
    if let Some(inset) = bottom {
        dy = dy.min(viewport.1 + viewport.3 - inset - (y + height));
    }

    // 包含块：外边距盒必须留在里面。
    if let Some((cx, cy, cw, ch)) = block {
        let (min_x, max_x) = (cx - (x - margin_left), cx + cw - (x + width + margin_right));
        let (min_y, max_y) = (cy - (y - margin_top), cy + ch - (y + height + margin_bottom));
        dx = clamp_into(dx, min_x, max_x);
        dy = clamp_into(dy, min_y, max_y);
    }

    (finite(dx), finite(dy))
}

/// 粘性视口：最近的滚动容器祖先的 padding box（按它自己的滚动量与 sticky 偏移平移）。
fn scrollport(
    layout: &LayoutTree,
    styled: &[StyledNode],
    scroll_of: &dyn Fn(NodeId) -> (f32, f32),
    node: &LayoutNode,
    shifts: &HashMap<LayoutId, (f32, f32)>,
) -> Option<Rect4> {
    let mut current = node.parent;
    while let Some(id) = current {
        let ancestor = layout.nodes.get(id)?;
        if ancestor.kind == LayoutKind::Element && is_scroll_container(style_of(ancestor, styled)) {
            let (x, y, width, height) = padding_box(ancestor);
            let (scroll_x, scroll_y) = scroll_of(ancestor.source);
            let (shift_x, shift_y) = ancestor_shift(layout, shifts, id);
            return Some((
                x + scroll_x + shift_x,
                y + scroll_y + shift_y,
                width,
                height,
            ));
        }
        current = ancestor.parent;
    }
    // 没有滚动容器祖先：用根盒子当视口。
    let root_id = layout.root?;
    let root = layout.nodes.get(root_id)?;
    let (x, y, width, height) = padding_box(root);
    let (scroll_x, scroll_y) = if root.kind == LayoutKind::Element {
        scroll_of(root.source)
    } else {
        (0.0, 0.0)
    };
    let (shift_x, shift_y) = ancestor_shift(layout, shifts, root_id);
    Some((
        x + scroll_x + shift_x,
        y + scroll_y + shift_y,
        width,
        height,
    ))
}

/// 包含块：最近的非表格内部祖先的内容盒（带上它自己这条链上的 sticky 偏移）。
fn containing_block(
    layout: &LayoutTree,
    styled: &[StyledNode],
    node: &LayoutNode,
    shifts: &HashMap<LayoutId, (f32, f32)>,
) -> Option<Rect4> {
    let mut current = node.parent;
    while let Some(id) = current {
        let ancestor = layout.nodes.get(id)?;
        if !style_of(ancestor, styled).display.is_table_internal() {
            let (shift_x, shift_y) = ancestor_shift(layout, shifts, id);
            return Some((
                ancestor.content_x + shift_x,
                ancestor.content_y + shift_y,
                ancestor.content_width,
                ancestor.content_height,
            ));
        }
        current = ancestor.parent;
    }
    None
}

/// `from`（含自身）到根这条链上已算出的 sticky 偏移之和。
fn ancestor_shift(
    layout: &LayoutTree,
    shifts: &HashMap<LayoutId, (f32, f32)>,
    from: LayoutId,
) -> (f32, f32) {
    let mut total = (0.0f32, 0.0f32);
    let mut current = Some(from);
    while let Some(id) = current {
        if let Some(shift) = shifts.get(&id) {
            total.0 += shift.0;
            total.1 += shift.1;
        }
        current = layout.nodes.get(id).and_then(|node| node.parent);
    }
    total
}

/// padding box：内容盒加上四边内边距。
fn padding_box(node: &LayoutNode) -> Rect4 {
    (
        node.content_x - node.padding[3],
        node.content_y - node.padding[0],
        node.content_width + node.padding[3] + node.padding[1],
        node.content_height + node.padding[0] + node.padding[2],
    )
}

/// `overflow` 是否让它成为滚动容器（`clip` 不是）。
fn is_scroll_container(style: &ComputedStyle) -> bool {
    scrolls(style.overflow_x) || scrolls(style.overflow_y)
}

fn scrolls(overflow: Overflow) -> bool {
    matches!(overflow, Overflow::Hidden | Overflow::Scroll | Overflow::Auto)
}

/// 样式里是否出现过 `position: sticky`（含伪元素）。
fn has_sticky(styled: &[StyledNode]) -> bool {
    styled.iter().any(|entry| {
        [
            Some(&entry.style),
            entry.before.as_deref(),
            entry.after.as_deref(),
            entry.placeholder.as_deref(),
            entry.swatch_wrapper.as_deref(),
            entry.swatch.as_deref(),
        ]
        .into_iter()
        .flatten()
        .any(|style| style.position == Position::Sticky)
    })
}

fn resolve(len: &Length, ctx: &LengthCtx) -> Option<f32> {
    len.resolve(ctx).filter(|value| value.is_finite())
}

fn font_size(style: &ComputedStyle) -> f32 {
    if style.font_size.is_finite() && style.font_size > 0.0 {
        style.font_size
    } else {
        16.0
    }
}

fn root_size(layout: &LayoutTree) -> (f32, f32) {
    layout
        .root
        .and_then(|id| layout.nodes.get(id))
        .map_or((0.0, 0.0), |node| {
            (finite(node.width).max(0.0), finite(node.height).max(0.0))
        })
}

/// 把偏移钳进 `[min, max]`；包含块比盒子还小时无法满足，按静态位置不动。
fn clamp_into(value: f32, min: f32, max: f32) -> f32 {
    if min <= max {
        value.clamp(min, max)
    } else {
        0.0
    }
}

fn finite(value: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_style::computed::Display;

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

    fn node(source: NodeId, x: f32, y: f32, width: f32, height: f32) -> LayoutNode {
        LayoutNode {
            kind: LayoutKind::Element,
            source,
            parent: None,
            children: Vec::new(),
            x,
            y,
            width,
            height,
            content_x: x,
            content_y: y,
            content_width: width,
            content_height: height,
            padding: [0.0; 4],
            border: [0.0; 4],
            scroll_width: width,
            scroll_height: height,
            text: None,
            text_x: x,
            text_y: y,
            baseline: None,
        }
    }

    fn layout(nodes: Vec<LayoutNode>, root: LayoutId) -> LayoutTree {
        LayoutTree {
            nodes,
            root: Some(root),
            index: Vec::new(),
        }
    }

    /// 滚动容器（0: 100×100，内容高 400）> 包裹层（1: 100×400）
    /// > 粘性头（2: 0..30）+ 内容（3: 30..400）。
    fn scroll_case() -> (LayoutTree, Vec<StyledNode>) {
        let mut nodes = vec![
            node(0, 0.0, 0.0, 100.0, 100.0),
            node(1, 0.0, 0.0, 100.0, 400.0),
            node(2, 0.0, 0.0, 100.0, 30.0),
            node(3, 0.0, 30.0, 100.0, 370.0),
        ];
        nodes[0].children = vec![1];
        nodes[0].scroll_height = 400.0;
        nodes[1].children = vec![2, 3];
        nodes[1].parent = Some(0);
        nodes[2].parent = Some(1);
        nodes[3].parent = Some(1);
        let mut styled = vec![
            styled_node(),
            styled_node(),
            styled_node(),
            styled_node(),
        ];
        styled[0].style.overflow_y = Overflow::Auto;
        styled[2].style.position = Position::Sticky;
        styled[2].style.top = Length::Px(0.0);
        (layout(nodes, 0), styled)
    }

    fn scroll_y(y: f32) -> impl Fn(NodeId) -> (f32, f32) {
        move |source: NodeId| if source == 0 { (0.0, y) } else { (0.0, 0.0) }
    }

    #[test]
    fn no_sticky_nodes_yields_empty_map() {
        let (layout, mut styled) = scroll_case();
        styled[2].style.position = Position::Static;
        assert!(sticky_offsets(&layout, &styled, &|_| (0.0, 0.0)).is_empty());
    }

    #[test]
    fn offset_is_zero_at_rest_and_pins_after_scroll() {
        let (layout, styled) = scroll_case();
        // 未滚动：头本来就在视口顶部 → 不动
        assert!(sticky_offsets(&layout, &styled, &|_| (0.0, 0.0)).is_empty());
        // 滚动 80px：视口顶边在布局坐标 y=80，头（0..30）被推到 80
        let offsets = sticky_offsets(&layout, &styled, &scroll_y(80.0));
        assert_eq!(offsets.get(&2).copied(), Some((0.0, 80.0)));
    }

    #[test]
    fn inset_keeps_the_box_inside_the_viewport() {
        let (layout, mut styled) = scroll_case();
        styled[2].style.top = Length::Px(10.0);
        let offsets = sticky_offsets(&layout, &styled, &scroll_y(80.0));
        // top: 10px → 头停在视口顶边下 10px
        assert_eq!(offsets.get(&2).copied(), Some((0.0, 90.0)));
    }

    #[test]
    fn offset_stops_at_the_containing_block() {
        // 包裹层只有 200 高：滚到 300 时头不能越过它的底边。
        let (mut layout, styled) = scroll_case();
        layout.nodes[1].height = 200.0;
        layout.nodes[1].content_height = 200.0;
        let offsets = sticky_offsets(&layout, &styled, &scroll_y(300.0));
        // 包含块底边 200，头高 30 → 最多下移 170
        assert_eq!(offsets.get(&2).copied(), Some((0.0, 170.0)));
    }

    #[test]
    fn table_internal_ancestors_are_skipped_for_the_containing_block() {
        // table(0) > thead(1) > tr(2) > th(3, sticky)；滚动容器是 table 自己。
        let mut nodes = vec![
            node(0, 0.0, 0.0, 100.0, 100.0),
            node(1, 0.0, 0.0, 100.0, 30.0),
            node(2, 0.0, 0.0, 100.0, 30.0),
            node(3, 0.0, 0.0, 100.0, 30.0),
            node(4, 0.0, 30.0, 100.0, 300.0),
        ];
        nodes[0].children = vec![1, 4];
        nodes[0].scroll_height = 330.0;
        nodes[1].children = vec![2];
        nodes[1].parent = Some(0);
        nodes[2].children = vec![3];
        nodes[2].parent = Some(1);
        nodes[3].parent = Some(2);
        nodes[4].parent = Some(0);
        let mut styled = vec![
            styled_node(),
            styled_node(),
            styled_node(),
            styled_node(),
            styled_node(),
        ];
        styled[0].style.display = Display::Table;
        styled[0].style.overflow_y = Overflow::Auto;
        styled[1].style.display = Display::TableHeaderGroup;
        styled[2].style.display = Display::TableRow;
        styled[3].style.display = Display::TableCell;
        styled[3].style.position = Position::Sticky;
        styled[3].style.top = Length::Px(0.0);

        let offsets = sticky_offsets(&layout(nodes, 0), &styled, &scroll_y(60.0));
        // 包含块是 table（100 高）而不是 tr（30 高）：th 高 30 → 最多下移 70
        assert_eq!(offsets.get(&3).copied(), Some((0.0, 60.0)));
    }

    #[test]
    fn nested_sticky_follows_the_ancestor_shift() {
        // 外层 sticky(1) 吸顶后，内层 sticky(2) 的视口与包含块跟着一起移动。
        let mut nodes = vec![
            node(0, 0.0, 0.0, 100.0, 100.0),
            node(1, 0.0, 0.0, 100.0, 50.0),
            node(2, 0.0, 20.0, 100.0, 10.0),
            node(3, 0.0, 30.0, 100.0, 270.0),
        ];
        nodes[0].children = vec![1, 3];
        nodes[0].scroll_height = 300.0;
        nodes[1].children = vec![2];
        nodes[1].parent = Some(0);
        nodes[2].parent = Some(1);
        nodes[3].parent = Some(0);
        let mut styled = vec![
            styled_node(),
            styled_node(),
            styled_node(),
            styled_node(),
        ];
        styled[0].style.overflow_y = Overflow::Auto;
        styled[1].style.position = Position::Sticky;
        styled[1].style.top = Length::Px(0.0);
        styled[2].style.position = Position::Sticky;
        styled[2].style.top = Length::Px(0.0);

        let offsets = sticky_offsets(&layout(nodes, 0), &styled, &scroll_y(100.0));
        // 外层：包含块是根（100 高），头高 50 → 最多下移 50
        assert_eq!(offsets.get(&1).copied(), Some((0.0, 50.0)));
        // 内层：跟着外层下移 50 后再吸顶，包含块（外层）底边 100 → 顶边最多到 90
        assert_eq!(offsets.get(&2).copied(), Some((0.0, 20.0)));
    }
}
