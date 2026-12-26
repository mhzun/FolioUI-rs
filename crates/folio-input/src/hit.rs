//! 命中测试：视口坐标 → 命中的元素。
//!
//! 规则（与浏览器一致）：
//!
//! - 按绘制顺序**倒序**找最上层的盒子（后画的在上）；
//! - 布局坐标不含滚动偏移，命中时把祖先滚动容器的偏移累加进去；
//! - `position: sticky` 的盒子整棵子树按当前滚动量平移（与绘制同一套偏移）；
//! - `transform` 沿祖先链累积，命中前把查询点映射回本节点的布局坐标（与绘制同原点）；
//! - `overflow` 非 `visible` 的祖先只在自己的 padding box 内接受命中（裁剪）；
//! - `pointer-events: none` 的元素自身不命中，但它的后代仍可命中；
//! - 文本节点与伪元素不作为命中目标（伪元素算宿主的）。

use std::collections::HashMap;

use folio_layout::{sticky_offsets, LayoutId, LayoutKind, LayoutNode, LayoutTree};
use folio_style::computed::{ComputedStyle, Overflow, PointerEvents, Position};
use folio_style::{NodeId, StyledNode, Tree};
use folio_values::transform::Affine;

use crate::scroll::ScrollState;

/// 命中视口坐标 `(x, y)` 的最上层元素。
pub fn hit_test(
    styled: &[StyledNode],
    layout: &LayoutTree,
    scrolls: &ScrollState,
    x: f32,
    y: f32,
) -> Option<NodeId> {
    let root = layout.root?;
    let sticky = sticky_offsets(layout, styled, &|source| scrolls.offset_of(source));
    hit_rec(
        styled,
        layout,
        scrolls,
        &sticky,
        root,
        Probe {
            x,
            y,
            matrix: Affine::IDENTITY,
        },
    )
}

/// 命中查询：视口坐标 + 视口到当前节点父盒布局坐标系的累积变换。
#[derive(Debug, Clone, Copy)]
struct Probe {
    x: f32,
    y: f32,
    /// 祖先的 `transform` 与滚动偏移按绘制顺序累积出的矩阵。
    matrix: Affine,
}

/// 节点自身的 `transform` 矩阵（原点 = border box 中心，与 `folio-paint` 一致）。
fn own_transform(box_: &LayoutNode, style: &ComputedStyle) -> Affine {
    if style.transform.is_identity() {
        return Affine::IDENTITY;
    }
    let affine = style.transform.to_affine(box_.width, box_.height);
    let (center_x, center_y) = (box_.x + box_.width / 2.0, box_.y + box_.height / 2.0);
    Affine::translate(center_x, center_y) * affine * Affine::translate(-center_x, -center_y)
}

/// 命中节点到根的祖先链（含自身，由近到远）。
pub fn hit_chain(tree: &Tree, node: NodeId) -> Vec<NodeId> {
    let mut chain = vec![node];
    let mut current = tree.parent(node);
    while let Some(id) = current {
        chain.push(id);
        current = tree.parent(id);
    }
    chain
}

/// 在命中链上找第一个满足条件的元素（由近到远）。
pub fn find_in_chain(tree: &Tree, node: NodeId, predicate: impl Fn(NodeId) -> bool) -> Option<NodeId> {
    hit_chain(tree, node).into_iter().find(|id| predicate(*id))
}

fn hit_rec(
    styled: &[StyledNode],
    layout: &LayoutTree,
    scrolls: &ScrollState,
    sticky: &HashMap<LayoutId, (f32, f32)>,
    id: LayoutId,
    probe: Probe,
) -> Option<NodeId> {
    let box_ = &layout.nodes[id];
    let style = styled.get(box_.source).map(|entry| &entry.style);
    // 自身 sticky 平移与 transform 叠加在祖先累积矩阵之上；查询点换算进本节点的布局坐标
    // （未滚动、已消去自身 sticky 与 transform）。退化矩阵（`scale(0)`）无法命中。
    let (shift_x, shift_y) = sticky.get(&id).copied().unwrap_or((0.0, 0.0));
    let local = probe.matrix
        * Affine::translate(shift_x, shift_y)
        * style.map_or(Affine::IDENTITY, |style| own_transform(box_, style));
    let inverse = local.inverse()?;
    let (px, py) = inverse.map_point(probe.x, probe.y);
    let in_box = px >= box_.x && px <= box_.x + box_.width && py >= box_.y && py <= box_.y + box_.height;

    let (scroll_x, scroll_y) = scrolls.offset_of(box_.source);

    // 裁剪：overflow 非 visible 的祖先只在 padding box 内接受后代命中；
    // `visible` 的祖先不裁剪，溢出的后代照样可以命中（与浏览器一致）。
    let clipped = style.is_some_and(clips);
    let inside_clip = !clipped || {
        let (cx, cy, cw, ch) = padding_box(box_);
        px >= cx && px <= cx + cw && py >= cy && py <= cy + ch
    };
    if inside_clip {
        // 自身滚动只平移内容（文本与子节点），与绘制一致
        let child_probe = Probe {
            matrix: local * Affine::translate(-scroll_x, -scroll_y),
            ..probe
        };
        // 子节点按绘制顺序倒序查（后画的在上），与 Appendix E 的层序一致。
        let parent_flex = style.is_some_and(|style| style.display.is_flex_or_grid());
        match paint_order(styled, layout, box_, parent_flex) {
            Some(order) => {
                for &child in order.iter().rev() {
                    if let Some(found) = hit_rec(styled, layout, scrolls, sticky, child, child_probe)
                    {
                        return Some(found);
                    }
                }
            }
            None => {
                for &child in box_.children.iter().rev() {
                    if let Some(found) = hit_rec(styled, layout, scrolls, sticky, child, child_probe)
                    {
                        return Some(found);
                    }
                }
            }
        }
    }

    if in_box
        && box_.kind == LayoutKind::Element
        && style.is_none_or(|style| {
            style.pointer_events != PointerEvents::None && !style.visibility.hides_paint()
        })
    {
        return Some(box_.source);
    }
    None
}

/// 子节点按绘制顺序（先画的在前）排列；全是流内子节点时返回 `None`（树序即可）。
fn paint_order(
    styled: &[StyledNode],
    layout: &LayoutTree,
    node: &LayoutNode,
    parent_flex: bool,
) -> Option<Vec<LayoutId>> {
    let layered = node.children.iter().any(|&child| {
        layout
            .nodes
            .get(child)
            .is_some_and(|child_node| paint_key(styled, child_node, parent_flex).0 != 1)
    });
    if !layered {
        return None;
    }
    let mut keyed: Vec<(u8, i32, usize, LayoutId)> = node
        .children
        .iter()
        .enumerate()
        .filter_map(|(order, &child)| {
            let child_node = layout.nodes.get(child)?;
            let (rank, z) = paint_key(styled, child_node, parent_flex);
            Some((rank, z, order, child))
        })
        .collect();
    keyed.sort_unstable();
    Some(keyed.into_iter().map(|entry| entry.3).collect())
}

/// 盒子在父层叠上下文里的绘制顺序键 `(层序, z-index)`。
///
/// 层序与 Appendix E 一致：负层 → 流内 → 零层（`z-index: auto` / `0` 的定位盒）→ 正层。
fn paint_key(styled: &[StyledNode], node: &LayoutNode, parent_flex: bool) -> (u8, i32) {
    let style = folio_layout::style_of(node, styled);
    let positioned = style.position != Position::Static;
    if !(positioned || parent_flex) {
        return (1, 0);
    }
    match style.z_index {
        None if !positioned => (1, 0),
        None => (2, 0),
        Some(z) if z < 0 => (0, z),
        Some(0) => (2, 0),
        Some(z) => (3, z),
    }
}

fn clips(style: &ComputedStyle) -> bool {
    !matches!(style.overflow_x, Overflow::Visible) || !matches!(style.overflow_y, Overflow::Visible)
}

/// padding box（裁剪区域）：内容盒加上四边内边距。
fn padding_box(box_: &LayoutNode) -> (f32, f32, f32, f32) {
    let left = box_.content_x - box_.padding[3];
    let top = box_.content_y - box_.padding[0];
    let width = box_.content_width + box_.padding[3] + box_.padding[1];
    let height = box_.content_height + box_.padding[0] + box_.padding[2];
    (left, top, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn node(kind: LayoutKind, source: NodeId, x: f32, y: f32, w: f32, h: f32) -> LayoutNode {
        LayoutNode {
            kind,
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

    fn layout(nodes: Vec<LayoutNode>, root: LayoutId, index: Vec<Option<LayoutId>>) -> LayoutTree {
        LayoutTree {
            nodes,
            root: Some(root),
            index,
        }
    }

    #[test]
    fn hits_topmost_child_and_falls_back_to_parent() {
        // 0: 根（100×100），1: 子（20×20 在 (10,10)），2: 文本节点
        let mut nodes = vec![
            node(LayoutKind::Element, 0, 0.0, 0.0, 100.0, 100.0),
            node(LayoutKind::Element, 1, 10.0, 10.0, 20.0, 20.0),
            node(LayoutKind::Text, 2, 10.0, 10.0, 20.0, 20.0),
        ];
        nodes[0].children = vec![1];
        nodes[1].children = vec![2];
        nodes[1].parent = Some(0);
        nodes[2].parent = Some(1);
        let layout = layout(nodes, 0, vec![Some(0), Some(1), Some(2)]);
        let styled = vec![
            styled_node(),
            styled_node(),
            styled_node(),
        ];
        let scrolls = ScrollState::new();

        // 命中子元素（文本节点不是命中目标）
        assert_eq!(hit_test(&styled, &layout, &scrolls, 15.0, 15.0), Some(1));
        // 子元素之外 → 根
        assert_eq!(hit_test(&styled, &layout, &scrolls, 50.0, 50.0), Some(0));
        // 根之外 → 无
        assert_eq!(hit_test(&styled, &layout, &scrolls, 150.0, 50.0), None);
    }

    #[test]
    fn pointer_events_none_skips_self_but_not_children() {
        let mut nodes = vec![
            node(LayoutKind::Element, 0, 0.0, 0.0, 100.0, 100.0),
            node(LayoutKind::Element, 1, 0.0, 0.0, 100.0, 100.0),
        ];
        nodes[0].children = vec![1];
        nodes[1].parent = Some(0);
        let layout = layout(nodes, 0, vec![Some(0), Some(1)]);
        let mut styled = vec![styled_node(), styled_node()];
        styled[1].style.pointer_events = PointerEvents::None;
        let scrolls = ScrollState::new();
        // 子元素在上（后画），但它 pointer-events: none → 落到根
        assert_eq!(hit_test(&styled, &layout, &scrolls, 10.0, 10.0), Some(0));
        styled[0].style.pointer_events = PointerEvents::None;
        styled[1].style.pointer_events = PointerEvents::Auto;
        assert_eq!(hit_test(&styled, &layout, &scrolls, 10.0, 10.0), Some(1));
    }

    #[test]
    fn scroll_offset_shifts_children() {
        let mut nodes = vec![
            node(LayoutKind::Element, 0, 0.0, 0.0, 100.0, 100.0),
            node(LayoutKind::Element, 1, 0.0, 0.0, 100.0, 100.0),
        ];
        nodes[0].children = vec![1];
        nodes[1].parent = Some(0);
        nodes[0].scroll_height = 400.0;
        let layout = layout(nodes, 0, vec![Some(0), Some(1)]);
        let styled = vec![styled_node(), styled_node()];
        let mut scrolls = ScrollState::new();

        // 未滚动：子元素占满视口
        assert_eq!(hit_test(&styled, &layout, &scrolls, 10.0, 30.0), Some(1));
        // 滚动 40px：内容上移 40，视口 y=30 对应内容 y=70（仍在子元素内）
        scrolls.set(0, 0.0, 40.0);
        assert_eq!(hit_test(&styled, &layout, &scrolls, 10.0, 30.0), Some(1));
        // 视口 y=80 对应内容 y=120，已滚出子元素 → 落到根
        assert_eq!(hit_test(&styled, &layout, &scrolls, 10.0, 80.0), Some(0));
    }

    #[test]
    fn clipped_ancestor_rejects_outside_points() {
        let mut nodes = vec![
            node(LayoutKind::Element, 0, 0.0, 0.0, 100.0, 50.0),
            node(LayoutKind::Element, 1, 0.0, 0.0, 100.0, 200.0),
        ];
        nodes[0].children = vec![1];
        nodes[1].parent = Some(0);
        let layout = layout(nodes, 0, vec![Some(0), Some(1)]);
        let mut styled = vec![styled_node(), styled_node()];
        styled[0].style.overflow_y = Overflow::Hidden;
        let scrolls = ScrollState::new();
        // 子元素比根高，溢出部分被裁掉
        assert_eq!(hit_test(&styled, &layout, &scrolls, 10.0, 60.0), None);
        assert_eq!(hit_test(&styled, &layout, &scrolls, 10.0, 10.0), Some(1));
    }

    #[test]
    fn transform_maps_the_probe_back_into_layout_space() {
        // 根 100×100；子元素 40×40 位于 (30,30)，整体平移 +50 → 视觉上在 (80,80)
        let mut nodes = vec![
            node(LayoutKind::Element, 0, 0.0, 0.0, 100.0, 100.0),
            node(LayoutKind::Element, 1, 30.0, 30.0, 40.0, 40.0),
        ];
        nodes[0].children = vec![1];
        nodes[1].parent = Some(0);
        let layout = layout(nodes, 0, vec![Some(0), Some(1)]);
        let mut styled = vec![styled_node(), styled_node()];
        styled[1].style.transform = folio_values::transform::parse_transform("translate(50px, 50px)")
            .expect("解析 transform");
        let scrolls = ScrollState::new();

        // 视觉位置 (90,90) 命中子元素；未变换的布局位置 (40,40) 已经移出 → 命中根
        assert_eq!(hit_test(&styled, &layout, &scrolls, 90.0, 90.0), Some(1));
        assert_eq!(hit_test(&styled, &layout, &scrolls, 40.0, 40.0), Some(0));
        // 平移后子元素右/下边缘已出根的盒子：根自身裁剪不生效（overflow visible），仍可命中
        assert_eq!(hit_test(&styled, &layout, &scrolls, 120.0, 120.0), Some(1));
    }

    #[test]
    fn degenerate_transform_never_hits() {
        let mut nodes = vec![
            node(LayoutKind::Element, 0, 0.0, 0.0, 100.0, 100.0),
            node(LayoutKind::Element, 1, 0.0, 0.0, 100.0, 100.0),
        ];
        nodes[0].children = vec![1];
        nodes[1].parent = Some(0);
        let layout = layout(nodes, 0, vec![Some(0), Some(1)]);
        let mut styled = vec![styled_node(), styled_node()];
        styled[1].style.transform =
            folio_values::transform::parse_transform("scale(0)").expect("解析 transform");
        let scrolls = ScrollState::new();
        // scale(0) 把子树压成一个点：子元素不可命中，落到根
        assert_eq!(hit_test(&styled, &layout, &scrolls, 10.0, 10.0), Some(0));
    }

    /// 滚动容器（0: 100×100，内容高 300）> 粘性头（1: 0..20）+ 内容（2: 20..300）。
    fn sticky_scene() -> (LayoutTree, Vec<StyledNode>) {
        let mut nodes = vec![
            node(LayoutKind::Element, 0, 0.0, 0.0, 100.0, 100.0),
            node(LayoutKind::Element, 1, 0.0, 0.0, 100.0, 20.0),
            node(LayoutKind::Element, 2, 0.0, 20.0, 100.0, 280.0),
        ];
        nodes[0].children = vec![1, 2];
        nodes[0].scroll_height = 300.0;
        nodes[1].parent = Some(0);
        nodes[2].parent = Some(0);
        let mut styled = vec![styled_node(), styled_node(), styled_node()];
        styled[0].style.overflow_y = Overflow::Auto;
        styled[1].style.position = Position::Sticky;
        styled[1].style.top = folio_values::Length::Px(0.0);
        (layout(nodes, 0, vec![Some(0), Some(1), Some(2)]), styled)
    }

    #[test]
    fn sticky_header_stays_hittable_after_scroll() {
        let (layout, styled) = sticky_scene();
        let mut scrolls = ScrollState::new();
        scrolls.set(0, 0.0, 30.0);
        // 头被吸到视口顶部（y 0..20），压在滚上来的内容之上
        assert_eq!(hit_test(&styled, &layout, &scrolls, 50.0, 10.0), Some(1));
        assert_eq!(hit_test(&styled, &layout, &scrolls, 50.0, 50.0), Some(2));
    }

    #[test]
    fn positioned_child_wins_over_a_later_inflow_sibling() {
        // 定位子节点在树里靠前，但它画在流内兄弟之上 → 命中它。
        let mut nodes = vec![
            node(LayoutKind::Element, 0, 0.0, 0.0, 100.0, 100.0),
            node(LayoutKind::Element, 1, 0.0, 0.0, 100.0, 100.0),
            node(LayoutKind::Element, 2, 0.0, 0.0, 100.0, 100.0),
        ];
        nodes[0].children = vec![1, 2];
        nodes[1].parent = Some(0);
        nodes[2].parent = Some(0);
        let layout = layout(nodes, 0, vec![Some(0), Some(1), Some(2)]);
        let mut styled = vec![styled_node(), styled_node(), styled_node()];
        styled[1].style.position = Position::Absolute;
        let scrolls = ScrollState::new();
        assert_eq!(hit_test(&styled, &layout, &scrolls, 10.0, 10.0), Some(1));
        // z-index 更低的定位兄弟让位给更高的那个
        styled[2].style.position = Position::Relative;
        styled[2].style.z_index = Some(5);
        assert_eq!(hit_test(&styled, &layout, &scrolls, 10.0, 10.0), Some(2));
    }

    #[test]
    fn visibility_hidden_box_is_skipped_but_visible_descendant_hits() {
        let mut nodes = vec![
            node(LayoutKind::Element, 0, 0.0, 0.0, 100.0, 100.0),
            node(LayoutKind::Element, 1, 0.0, 0.0, 100.0, 100.0),
            node(LayoutKind::Element, 2, 0.0, 0.0, 100.0, 100.0),
        ];
        nodes[0].children = vec![1];
        nodes[1].children = vec![2];
        nodes[1].parent = Some(0);
        nodes[2].parent = Some(1);
        let layout = layout(nodes, 0, vec![Some(0), Some(1), Some(2)]);
        let mut styled = vec![styled_node(), styled_node(), styled_node()];
        styled[1].style.visibility = folio_style::computed::Visibility::Hidden;
        let scrolls = ScrollState::new();
        // 隐藏的盒子自己不命中，但后代显式 `visible` 时照常命中（visibility 按计算样式取值）
        assert_eq!(hit_test(&styled, &layout, &scrolls, 10.0, 10.0), Some(2));
        // 后代也隐藏 → 落到根
        styled[2].style.visibility = folio_style::computed::Visibility::Hidden;
        assert_eq!(hit_test(&styled, &layout, &scrolls, 10.0, 10.0), Some(0));
    }

    #[test]
    fn chain_and_lookup() {
        let mut tree = Tree::new();
        let root = tree.element("div");
        let middle = tree.element("div");
        let leaf = tree.element("button");
        tree.append(root, middle);
        tree.append(middle, leaf);
        tree.set_attr(middle, "data-folio-tab", "a");
        tree.set_root(root);

        assert_eq!(hit_chain(&tree, leaf), vec![leaf, middle, root]);
        let found = find_in_chain(&tree, leaf, |id| tree.attr(id, "data-folio-tab").is_some());
        assert_eq!(found, Some(middle));
    }
}
