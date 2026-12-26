//! 工具类：布局（`f-row` / `f-col` / `f-grow` / `f-wrap` / `f-between` / `f-form-row`）、
//! 文本（`f-muted` / `f-strong` / `f-mono` / `f-nowrap` / `f-ellipsis` / `f-num`）、
//! 分隔线（`f-divider`）、横向滚动（`f-scroll-x`）、无障碍隐藏（`f-sr-only`）、
//! 焦点环（`f-focusable`）与页面根（`f-body`）。
//!
//! 工具类是**可叠加**的：需要组合时用 `.class()` 追加，例如
//! `row().class("f-between")`（demo 的 `<div class="f-row f-between">`）。

use crate::element::Element;

/// 页面根：`<body class="f-body">`。
pub fn body() -> Element {
    Element::new("body").class("f-body")
}

/// 横向行：`<div class="f-row">`（flex、垂直居中、间距 `--f-space-2`）。
pub fn row() -> Element {
    Element::new("div").class("f-row")
}

/// 纵向列：`<div class="f-col">`（flex column、间距 10px）。
pub fn col() -> Element {
    Element::new("div").class("f-col")
}

/// 占满剩余空间：`<div class="f-grow">`（`flex: 1 1 auto; min-width: 0`）。
pub fn grow() -> Element {
    Element::new("div").class("f-grow")
}

/// 允许换行：`<div class="f-wrap">`（`flex-wrap: wrap`）。
pub fn wrap() -> Element {
    Element::new("div").class("f-wrap")
}

/// 两端对齐：`<div class="f-between">`（`justify-content: space-between`）。
pub fn between() -> Element {
    Element::new("div").class("f-between")
}

/// 分区内的表单行：`<div class="f-form-row">`（左标签 + 右控件的网格）。
pub fn form_row() -> Element {
    Element::new("div").class("f-form-row")
}

/// 次要文字：`<span class="f-muted">次要文字</span>`。
pub fn muted(text: &str) -> Element {
    Element::new("span").class("f-muted").text(text)
}

/// 加粗文字：`<span class="f-strong">两端对齐（f-row f-between）</span>`。
pub fn strong(text: &str) -> Element {
    Element::new("span").class("f-strong").text(text)
}

/// 等宽数字：`<span class="f-num">1,234,567.89</span>`（`tabular-nums`）。
pub fn num(text: &str) -> Element {
    Element::new("span").class("f-num").text(text)
}

/// 等宽字体：`<span class="f-mono">is-loading</span>`。
pub fn mono(text: &str) -> Element {
    Element::new("span").class("f-mono").text(text)
}

/// 不换行：`<span class="f-nowrap">`。
pub fn nowrap() -> Element {
    Element::new("span").class("f-nowrap")
}

/// 单行省略：`<span class="f-ellipsis">很长的文字会被省略号截断，不会把布局撑破</span>`。
pub fn ellipsis(text: &str) -> Element {
    Element::new("span").class("f-ellipsis").text(text)
}

/// 分隔线：`<div class="f-divider"></div>`。
pub fn divider() -> Element {
    Element::new("div").class("f-divider")
}

/// 横向滚动容器：`<div class="f-scroll-x">`。
pub fn scroll_x() -> Element {
    Element::new("div").class("f-scroll-x")
}

/// 无障碍隐藏：`<span class="f-sr-only">`（视觉不可见，读屏可读）。
pub fn sr_only(text: &str) -> Element {
    Element::new("span").class("f-sr-only").text(text)
}

/// 显式焦点环：`<div class="f-focusable">`（只有 `:focus-visible` 才画环）。
pub fn focusable() -> Element {
    Element::new("div").class("f-focusable")
}
