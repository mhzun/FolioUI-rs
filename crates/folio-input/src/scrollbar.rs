//! 覆盖式滚动条的命中测试。
//!
//! 几何由 [`folio_layout::scrollbar`] 给出（绘制层用的是同一份计算）：
//! 轨道贴滚动容器 padding box 的内侧边，拇指随滚动偏移移动。

use folio_layout::scrollbar::{
    horizontal_scrollbar, scrollbar_axes, vertical_scrollbar, ScrollbarGeom,
};
use folio_layout::{LayoutKind, LayoutTree};
use folio_style::{NodeId, StyledNode};

use crate::hit::hit_test;
use crate::scroll::ScrollState;

/// 视口坐标 `(x, y)` 上的滚动条：`（滚动容器, 几何, 是否纵向）`。
///
/// 从命中节点往上找第一个滚动条轨道覆盖该点的滚动容器
/// （滚动条盖在内容之上，所以比内容优先）。
pub fn scrollbar_at(
    styled: &[StyledNode],
    layout: &LayoutTree,
    scrolls: &ScrollState,
    x: f32,
    y: f32,
) -> Option<(NodeId, ScrollbarGeom, bool)> {
    let hit = hit_test(styled, layout, scrolls, x, y)?;
    let mut current = layout.index.get(hit).copied().flatten();
    while let Some(id) = current {
        let node = &layout.nodes[id];
        if node.kind == LayoutKind::Element {
            if let Some(style) = styled.get(node.source).map(|entry| &entry.style) {
                let (vertical, horizontal) = scrollbar_axes(node, style);
                let (offset_x, offset_y) = scrolls.offset_of(node.source);
                if vertical {
                    if let Some(geom) = vertical_scrollbar(node, offset_y) {
                        if geom.track_contains(x, y) {
                            return Some((node.source, geom, true));
                        }
                    }
                }
                if horizontal {
                    if let Some(geom) = horizontal_scrollbar(node, offset_x) {
                        if geom.track_contains(x, y) {
                            return Some((node.source, geom, false));
                        }
                    }
                }
            }
        }
        current = node.parent;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_layout::{LayoutNode, LayoutTree};
    use folio_style::computed::{ComputedStyle, Overflow};
    use folio_style::Tree;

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

    #[test]
    fn finds_the_scrollbar_of_the_nearest_scrollable_ancestor() {
        let mut tree = Tree::new();
        let root = tree.element("div");
        let list = tree.element("div");
        let item = tree.element("div");
        tree.append(root, list);
        tree.append(list, item);
        tree.set_root(root);

        let mut styled = vec![styled_node(), styled_node(), styled_node()];
        styled[1].style.overflow_y = Overflow::Auto;

        let mut nodes = vec![
            layout_node(0, 0.0, 0.0, 200.0, 100.0),
            layout_node(1, 0.0, 0.0, 200.0, 100.0),
            layout_node(2, 0.0, 0.0, 200.0, 400.0),
        ];
        nodes[0].children = vec![1];
        nodes[1].children = vec![2];
        nodes[1].parent = Some(0);
        nodes[2].parent = Some(1);
        nodes[1].scroll_height = 400.0;
        let layout = LayoutTree {
            nodes,
            root: Some(0),
            index: vec![Some(0), Some(1), Some(2)],
        };
        let scrolls = ScrollState::new();

        // 轨道在容器右内侧 8px：x 192..200
        let (node, geom, vertical) =
            scrollbar_at(&styled, &layout, &scrolls, 195.0, 50.0).expect("命中轨道");
        assert_eq!(node, 1);
        assert!(vertical);
        // 拇指长度 = 100 × 100 / 400 = 25，偏移为 0 时贴在顶部
        assert!(geom.thumb_contains(195.0, 10.0));
        assert!(!geom.thumb_contains(195.0, 50.0));

        // 内容区域不命中滚动条
        assert!(scrollbar_at(&styled, &layout, &scrolls, 50.0, 50.0).is_none());
    }
}
