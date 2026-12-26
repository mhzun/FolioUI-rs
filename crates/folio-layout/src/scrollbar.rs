//! 覆盖式滚动条的几何。
//!
//! 滚动条不占布局宽（见 crate 文档），画在滚动容器 padding box 的内侧边上：
//! 纵向在右、横向在下。几何只依赖布局结果与滚动偏移，
//! 绘制（folio-paint）与命中 / 拖动（folio-input）共用这一份计算。
//!
//! 尺寸照抄原版 CSS：
//!
//! ```css
//! .f-list::-webkit-scrollbar { width: 8px; }
//! .f-list::-webkit-scrollbar-thumb {
//!   border-radius: var(--f-radius-pill);
//!   border: 2px solid transparent;
//!   background-clip: content-box;
//! }
//! ```
//!
//! 即 8px 轨道、拇指四边各 2px 透明边框（可见部分 4px 宽的胶囊）。

use folio_style::computed::{ComputedStyle, Overflow, ScrollbarWidth};

use crate::LayoutNode;

/// 轨道宽度（`::-webkit-scrollbar { width: 8px }`）。
pub const SCROLLBAR_WIDTH: f32 = 8.0;
/// 拇指四周的透明边框（`border: 2px solid transparent` + `background-clip: content-box`）。
pub const SCROLLBAR_INSET: f32 = 2.0;
/// 拇指最小长度（内容再长也留一截可抓的拇指）。
pub const SCROLLBAR_MIN_THUMB: f32 = 24.0;

/// 一个滚动条的几何（视口坐标；滚动条跟着容器走，不受容器自身滚动偏移影响）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollbarGeom {
    /// 轨道 `[x, y, w, h]`。
    pub track: [f32; 4],
    /// 拇指槽位 `[x, y, w, h]`（未扣透明边框，拖动命中用）。
    pub thumb: [f32; 4],
    /// 可见拇指 `[x, y, w, h]`（槽位四边各内缩 [`SCROLLBAR_INSET`]，绘制用）。
    pub visible: [f32; 4],
}

impl ScrollbarGeom {
    /// 点是否落在轨道里。
    pub fn track_contains(&self, x: f32, y: f32) -> bool {
        contains(self.track, x, y)
    }

    /// 点是否落在拇指槽位里。
    pub fn thumb_contains(&self, x: f32, y: f32) -> bool {
        contains(self.thumb, x, y)
    }
}

fn contains(rect: [f32; 4], x: f32, y: f32) -> bool {
    x >= rect[0] && x <= rect[0] + rect[2] && y >= rect[1] && y <= rect[1] + rect[3]
}

/// 该盒子是否显示纵向 / 横向滚动条（`scrollbar-width: none` 一律不显示）。
pub fn scrollbar_axes(node: &LayoutNode, style: &ComputedStyle) -> (bool, bool) {
    if style.scrollbar_width == ScrollbarWidth::None {
        return (false, false);
    }
    let (range_x, range_y) = node.scroll_range();
    let vertical =
        matches!(style.overflow_y, Overflow::Scroll | Overflow::Auto) && range_y > 0.0;
    let horizontal =
        matches!(style.overflow_x, Overflow::Scroll | Overflow::Auto) && range_x > 0.0;
    (vertical, horizontal)
}

/// 纵向滚动条几何；`offset` 为当前纵向滚动偏移。内容不溢出时返回 `None`。
pub fn vertical_scrollbar(node: &LayoutNode, offset: f32) -> Option<ScrollbarGeom> {
    let (_, client_height) = node.client_size();
    let max = (node.scroll_height - client_height).max(0.0);
    if max <= 0.0 {
        return None;
    }
    let (left, top, width, height) = padding_box(node);
    let track = [left + width - SCROLLBAR_WIDTH, top, SCROLLBAR_WIDTH, height];
    let ratio = (client_height / node.scroll_height).clamp(0.0, 1.0);
    let thumb_len = (height * ratio).clamp(SCROLLBAR_MIN_THUMB.min(height), height);
    let travel = (height - thumb_len).max(0.0);
    let progress = (offset / max).clamp(0.0, 1.0);
    let thumb = [track[0], top + travel * progress, SCROLLBAR_WIDTH, thumb_len];
    Some(ScrollbarGeom {
        track,
        thumb,
        visible: inset(thumb),
    })
}

/// 横向滚动条几何；`offset` 为当前横向滚动偏移。内容不溢出时返回 `None`。
pub fn horizontal_scrollbar(node: &LayoutNode, offset: f32) -> Option<ScrollbarGeom> {
    let (client_width, _) = node.client_size();
    let max = (node.scroll_width - client_width).max(0.0);
    if max <= 0.0 {
        return None;
    }
    let (left, top, width, height) = padding_box(node);
    let track = [left, top + height - SCROLLBAR_WIDTH, width, SCROLLBAR_WIDTH];
    let ratio = (client_width / node.scroll_width).clamp(0.0, 1.0);
    let thumb_len = (width * ratio).clamp(SCROLLBAR_MIN_THUMB.min(width), width);
    let travel = (width - thumb_len).max(0.0);
    let progress = (offset / max).clamp(0.0, 1.0);
    let thumb = [left + travel * progress, track[1], thumb_len, SCROLLBAR_WIDTH];
    Some(ScrollbarGeom {
        track,
        thumb,
        visible: inset(thumb),
    })
}

/// padding box：内容盒加上四边内边距 `[left, top, width, height]`。
fn padding_box(node: &LayoutNode) -> (f32, f32, f32, f32) {
    let left = node.content_x - node.padding[3];
    let top = node.content_y - node.padding[0];
    let width = node.content_width + node.padding[3] + node.padding[1];
    let height = node.content_height + node.padding[0] + node.padding[2];
    (left, top, width, height)
}

fn inset(rect: [f32; 4]) -> [f32; 4] {
    [
        rect[0] + SCROLLBAR_INSET,
        rect[1] + SCROLLBAR_INSET,
        (rect[2] - SCROLLBAR_INSET * 2.0).max(0.0),
        (rect[3] - SCROLLBAR_INSET * 2.0).max(0.0),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node() -> LayoutNode {
        LayoutNode {
            kind: crate::LayoutKind::Element,
            source: 0,
            parent: None,
            children: Vec::new(),
            x: 0.0,
            y: 0.0,
            width: 200.0,
            height: 100.0,
            content_x: 10.0,
            content_y: 10.0,
            content_width: 180.0,
            content_height: 80.0,
            padding: [10.0, 10.0, 10.0, 10.0],
            border: [0.0; 4],
            // CSS `scrollWidth` / `scrollHeight`：padding box 起算，无溢出时等于 client 尺寸
            scroll_width: 200.0,
            scroll_height: 400.0,
            text: None,
            text_x: 0.0,
            text_y: 0.0,
            baseline: None,
        }
    }

    fn style(overflow_y: Overflow, scrollbar_width: ScrollbarWidth) -> ComputedStyle {
        ComputedStyle {
            overflow_y,
            scrollbar_width,
            ..ComputedStyle::default()
        }
    }

    #[test]
    fn vertical_scrollbar_tracks_the_offset() {
        let node = node();
        let geom = vertical_scrollbar(&node, 0.0).expect("内容溢出");
        // 轨道贴在 padding box（右边界 200）内侧：x = 200 - 8
        assert_eq!(geom.track, [192.0, 0.0, 8.0, 100.0]);
        // 拇指长度 = 轨道长 × client / scroll = 100 × 100 / 400 = 25
        assert_eq!(geom.thumb[3], 25.0);
        assert_eq!(geom.thumb[1], 0.0);

        let max = node.scroll_range().1;
        assert_eq!(max, 300.0);
        let bottom = vertical_scrollbar(&node, max).expect("内容溢出");
        assert_eq!(bottom.thumb[1], 100.0 - 25.0);
        // 可见拇指四边各内缩 2px
        assert_eq!(geom.visible, [194.0, 2.0, 4.0, 21.0]);
    }

    #[test]
    fn no_scrollbar_without_overflow_or_when_hidden() {
        let mut fitted = node();
        fitted.scroll_height = 100.0;
        assert!(vertical_scrollbar(&fitted, 0.0).is_none());
        assert_eq!(
            scrollbar_axes(&fitted, &style(Overflow::Auto, ScrollbarWidth::Thin)),
            (false, false)
        );

        let overflowing = node();
        assert_eq!(
            scrollbar_axes(&overflowing, &style(Overflow::Auto, ScrollbarWidth::Thin)),
            (true, false)
        );
        assert_eq!(
            scrollbar_axes(&overflowing, &style(Overflow::Auto, ScrollbarWidth::None)),
            (false, false)
        );
        assert_eq!(
            scrollbar_axes(&overflowing, &style(Overflow::Hidden, ScrollbarWidth::Thin)),
            (false, false)
        );
    }

    #[test]
    fn horizontal_scrollbar_sits_on_the_bottom_edge() {
        let mut node = node();
        node.scroll_width = 400.0;
        let geom = horizontal_scrollbar(&node, 0.0).expect("内容溢出");
        // 轨道贴在 padding box 下边界（100）内侧
        assert_eq!(geom.track, [0.0, 92.0, 200.0, 8.0]);
        // 拇指长度 = 200 × 200 / 400 = 100
        assert_eq!(geom.thumb, [0.0, 92.0, 100.0, 8.0]);
    }
}
