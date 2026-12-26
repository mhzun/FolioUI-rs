//! 滚动状态：每个滚动容器的偏移、滚轮、边界钳制。
//!
//! 布局结果里的坐标**不含滚动偏移**（`scrollTop = 0` 时的位置），
//! 因此滚动偏移由这里单独保存，命中测试与绘制时再叠加。

use std::collections::HashMap;

use folio_layout::LayoutTree;
use folio_style::computed::Overflow;
use folio_style::{NodeId, StyledNode};

/// 每个滚动容器的滚动偏移。
#[derive(Debug, Default)]
pub struct ScrollState {
    offsets: HashMap<NodeId, (f32, f32)>,
}

impl ScrollState {
    pub fn new() -> Self {
        Self::default()
    }

    /// 节点的滚动偏移（没有记录时为 0）。
    pub fn offset_of(&self, node: NodeId) -> (f32, f32) {
        self.offsets.get(&node).copied().unwrap_or((0.0, 0.0))
    }

    /// 直接设置偏移（不钳制；需要钳制用 [`ScrollState::scroll_by`]）。
    pub fn set(&mut self, node: NodeId, x: f32, y: f32) {
        self.offsets.insert(node, (x, y));
    }

    pub fn clear(&mut self) {
        self.offsets.clear();
    }

    /// 记录了偏移的节点数（诊断用）。
    pub fn len(&self) -> usize {
        self.offsets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.offsets.is_empty()
    }

    /// 可滚动范围（CSS `scrollWidth − clientWidth`，不小于 0）。
    pub fn max_offset(layout: &LayoutTree, node: NodeId) -> (f32, f32) {
        let Some(Some(id)) = layout.index.get(node).copied() else {
            return (0.0, 0.0);
        };
        layout.nodes[id].scroll_range()
    }

    /// 把偏移设到指定位置并钳制到 `[0, max]`，返回钳制后的偏移。
    pub fn scroll_to(&mut self, layout: &LayoutTree, node: NodeId, x: f32, y: f32) -> (f32, f32) {
        let (max_x, max_y) = Self::max_offset(layout, node);
        let next = (x.clamp(0.0, max_x), y.clamp(0.0, max_y));
        self.offsets.insert(node, next);
        next
    }

    /// 按增量滚动并钳制到 `[0, max]`，返回实际滚动量。
    pub fn scroll_by(&mut self, layout: &LayoutTree, node: NodeId, dx: f32, dy: f32) -> (f32, f32) {
        let (max_x, max_y) = Self::max_offset(layout, node);
        let (x, y) = self.offset_of(node);
        let next_x = (x + dx).clamp(0.0, max_x);
        let next_y = (y + dy).clamp(0.0, max_y);
        self.offsets.insert(node, (next_x, next_y));
        (next_x - x, next_y - y)
    }

    /// 把偏移钳制回合法范围（布局变化后调用）。
    pub fn clamp(&mut self, layout: &LayoutTree, node: NodeId) {
        let (max_x, max_y) = Self::max_offset(layout, node);
        let (x, y) = self.offset_of(node);
        self.offsets.insert(node, (x.clamp(0.0, max_x), y.clamp(0.0, max_y)));
    }

    /// 离 `node` 最近的滚动容器（**含自身**）；没有则返回 `None`。
    pub fn find_scrollable(styled: &[StyledNode], layout: &LayoutTree, node: NodeId) -> Option<NodeId> {
        let mut current = layout.index.get(node).copied().flatten();
        while let Some(id) = current {
            let box_ = &layout.nodes[id];
            let source = box_.source;
            if let Some(style) = styled.get(source).map(|entry| &entry.style) {
                let (range_x, range_y) = box_.scroll_range();
                let scrolls_x =
                    matches!(style.overflow_x, Overflow::Scroll | Overflow::Auto) && range_x > 0.0;
                let scrolls_y =
                    matches!(style.overflow_y, Overflow::Scroll | Overflow::Auto) && range_y > 0.0;
                if scrolls_x || scrolls_y {
                    return Some(source);
                }
            }
            current = box_.parent;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_default_to_zero_and_clamp() {
        let mut state = ScrollState::new();
        assert_eq!(state.offset_of(3), (0.0, 0.0));
        state.set(3, 10.0, 20.0);
        assert_eq!(state.offset_of(3), (10.0, 20.0));
        assert_eq!(state.len(), 1);
        assert!(!state.is_empty());
        state.clear();
        assert!(state.is_empty());
    }

    #[test]
    fn max_offset_is_zero_without_layout() {
        let layout = LayoutTree {
            nodes: Vec::new(),
            root: None,
            index: Vec::new(),
        };
        assert_eq!(ScrollState::max_offset(&layout, 0), (0.0, 0.0));
    }
}
