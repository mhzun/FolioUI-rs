//! 空态 / 加载：`f-empty` 四个插槽、`f-spinner`、`f-skeleton`。
//!
//! 结构照抄 `reference/demo-index.html` 的「空态 / 骨架屏」一节。

use crate::element::Element;

/// 空态容器：`<div class="f-empty">…</div>`（绝对定位铺满最近的定位祖先）。
pub fn empty() -> Element {
    Element::new("div").class("f-empty")
}

/// 空态图标：`<div class="f-empty__icon">…</div>`，SVG 由调用方补。
pub fn empty_icon() -> Element {
    Element::new("div").class("f-empty__icon")
}

/// 空态标题：`<div class="f-empty__title">还没有适配器</div>`。
pub fn empty_title(text: &str) -> Element {
    Element::new("div").class("f-empty__title").text(text)
}

/// 空态描述：`<p class="f-empty__desc">…</p>`（可含 `<ul>` 列表）。
pub fn empty_desc() -> Element {
    Element::new("p").class("f-empty__desc")
}

/// 空态操作区：`<div class="f-empty__actions">…</div>`。
pub fn empty_actions() -> Element {
    Element::new("div").class("f-empty__actions")
}

/// 加载转圈：`<div class="f-spinner"></div>`（26px）。
pub fn spinner() -> Element {
    Element::new("div").class("f-spinner")
}

/// 迷你加载转圈：`<span class="f-spinner--sm"></span>`（14px，行内）。
pub fn spinner_sm() -> Element {
    Element::new("span").class("f-spinner--sm")
}

/// 骨架屏条：`<div class="f-skeleton"></div>`，`circle` 为真时是 32px 圆形。
pub fn skeleton(circle: bool) -> Element {
    Element::new("div")
        .class("f-skeleton")
        .when(circle, |element| element.class("f-skeleton--circle"))
}
