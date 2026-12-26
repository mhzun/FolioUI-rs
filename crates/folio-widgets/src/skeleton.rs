//! 应用骨架：拖动条 / 工具区 / 滚动区 / 固定底栏，以及列表与列表项。

use crate::card::{card, CardState, CardVariant};
use crate::element::Element;

/// 应用外壳：`<div class="f-app">`。
///
/// demo `#shell` 的最外层，里面依次是 `f-dragbar` / `f-toolbar` / `f-main` / `f-footer`。
pub fn app() -> Element {
    Element::new("div").class("f-app")
}

/// 拖动条：`<div class="f-dragbar"></div>`（demo `#shell` 的第一段）。
pub fn dragbar() -> Element {
    Element::new("div").class("f-dragbar")
}

/// 工具区：`<header class="f-toolbar">…</header>`（demo `#shell` 的第二段）。
pub fn toolbar() -> Element {
    Element::new("header").class("f-toolbar")
}

/// 滚动区：`<main class="f-main">…</main>`（demo `#shell` 的第三段）。
pub fn main() -> Element {
    Element::new("main").class("f-main")
}

/// 列表：`<div class="f-list">…</div>`（demo `#shell` 与 `#workspace`）。
pub fn list() -> Element {
    Element::new("div").class("f-list")
}

/// 列表项：`<article class="f-card f-card--hover">…</article>`。
///
/// demo `#shell` 的 `.f-list` 里每一行都是可悬停卡片；强调条、选中态等其它组合用 [`card`]。
pub fn list_item() -> Element {
    card(CardVariant::Hover, CardState::Default)
}

/// 固定底栏：`<footer class="f-footer">…</footer>`（demo `#shell` 的第四段）。
pub fn footer() -> Element {
    Element::new("footer").class("f-footer")
}
