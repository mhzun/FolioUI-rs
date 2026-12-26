//! 折叠分区：`f-section` 及其头部 / 图标 / 箭头 / 折叠体。
//!
//! 结构照抄 `reference/demo-index.html` 的「折叠分区」一节：
//! `f-section` → `f-section__head`（图标 + 标题 + 箭头）+ `f-section__body` > `f-section__inner`。
//!
//! 折叠行为由 `folio_input::init_collapse` 接线（等价原版 `bindCollapse` / `initCollapse`）：
//! 头部可点击、Enter / 空格也能切，切换 `is-collapsed` 并同步 `aria-expanded`。

use crate::element::Element;

/// 分区图标的十种配色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionIcon {
    /// 流量用量：`f-section__icon--usage`
    Usage,
    /// 网络：`f-section__icon--network`
    Network,
    /// 链接：`f-section__icon--link`
    Link,
    /// 闪电：`f-section__icon--bolt`
    Bolt,
    /// 配置：`f-section__icon--config`
    Config,
    /// ECH：`f-section__icon--ech`
    Ech,
    /// CDN：`f-section__icon--cdn`
    Cdn,
    /// 转换：`f-section__icon--convert`
    Convert,
    /// 通知：`f-section__icon--notify`
    Notify,
    /// 日志：`f-section__icon--log`
    Log,
}

impl SectionIcon {
    /// 全部配色。
    pub const ALL: [Self; 10] = [
        Self::Usage,
        Self::Network,
        Self::Link,
        Self::Bolt,
        Self::Config,
        Self::Ech,
        Self::Cdn,
        Self::Convert,
        Self::Notify,
        Self::Log,
    ];

    /// 追加在 `f-section__icon` 之后的配色类。
    pub(crate) fn class(self) -> &'static str {
        match self {
            Self::Usage => "f-section__icon--usage",
            Self::Network => "f-section__icon--network",
            Self::Link => "f-section__icon--link",
            Self::Bolt => "f-section__icon--bolt",
            Self::Config => "f-section__icon--config",
            Self::Ech => "f-section__icon--ech",
            Self::Cdn => "f-section__icon--cdn",
            Self::Convert => "f-section__icon--convert",
            Self::Notify => "f-section__icon--notify",
            Self::Log => "f-section__icon--log",
        }
    }
}

/// 分区：`<div class="f-section">…</div>`，`collapsed` 为真时加 `is-collapsed`。
pub fn section(collapsed: bool) -> Element {
    Element::new("div")
        .class("f-section")
        .when(collapsed, |element| element.class("is-collapsed"))
}

/// 分区头部：`<div class="f-section__head">…</div>`。
///
/// `non_collapsible` 为真时加 `is-non-collapsible`（原版 `bindCollapse` 会跳过它）。
pub fn section_head(non_collapsible: bool) -> Element {
    Element::new("div")
        .class("f-section__head")
        .when(non_collapsible, |element| {
            element.class("is-non-collapsible")
        })
}

/// 分区图标：`<span class="f-section__icon f-section__icon--usage">…</span>`，SVG 由调用方补。
pub fn section_icon(icon: SectionIcon) -> Element {
    Element::new("span")
        .class("f-section__icon")
        .class(icon.class())
}

/// 折叠箭头：demo 里的 `<svg class="f-section__collapse" viewBox="0 0 24 24"><path d="M9 6l6 6-6 6" …/></svg>`。
pub fn section_collapse() -> Element {
    Element::new("svg")
        .class("f-section__collapse")
        .attr("viewBox", "0 0 24 24")
        .child(
            Element::new("path")
                .attr("d", "M9 6l6 6-6 6")
                .attr("fill", "none")
                .attr("stroke", "currentColor")
                .attr("stroke-width", "2.4")
                .attr("stroke-linecap", "round")
                .attr("stroke-linejoin", "round"),
        )
}

/// 折叠体：`<div class="f-section__body">`（`grid-template-rows: 1fr ↔ 0fr` 过渡）。
pub fn section_body() -> Element {
    Element::new("div").class("f-section__body")
}

/// 折叠体内层：`<div class="f-section__inner">`（`overflow: hidden` + 收起后 `visibility: hidden`）。
pub fn section_inner() -> Element {
    Element::new("div").class("f-section__inner")
}
