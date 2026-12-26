//! 弹窗外壳与媒体类组件：详情弹窗（`f-detail-*`）、帮助 / 文档（`f-help*`）、
//! 日志窗（`f-logs*`）、二维码框（`f-qr`）。
//!
//! 结构照抄 `reference/demo-index.html` 的「弹窗外壳」与「日志 / 二维码 / 复制进度」两节；
//! 原版只提供外观与布局，地图、二维码渲染等功能不内置。

use crate::element::Element;

/// 详情弹窗外壳：`<div class="f-detail-modal">…</div>`（最大 900px、`max-height: 90vh`、自身可滚）。
pub fn detail_modal() -> Element {
    Element::new("div").class("f-detail-modal")
}

/// 详情弹窗头部：`<div class="f-detail-head">…</div>`（吸顶，`z-index: 10`）。
pub fn detail_head() -> Element {
    Element::new("div").class("f-detail-head")
}

/// 详情标题：`<h3 class="f-detail-title">节点详情</h3>`，来源用 [`detail_source`] 追加。
pub fn detail_title(text: &str) -> Element {
    Element::new("h3").class("f-detail-title").text(text)
}

/// 详情标题里的来源：`<span class="f-detail-source">· CF</span>`。
pub fn detail_source(text: &str) -> Element {
    Element::new("span").class("f-detail-source").text(text)
}

/// 详情关闭按钮：`<button class="f-detail-close" type="button" aria-label="关闭">✕</button>`。
pub fn detail_close() -> Element {
    Element::new("button")
        .class("f-detail-close")
        .attr("type", "button")
        .attr("aria-label", "关闭")
        .text("✕")
}

/// 详情媒体区：`<div class="f-detail-media">…</div>`（默认 350px 高，地图 / 媒体由调用方填）。
pub fn detail_media() -> Element {
    Element::new("div").class("f-detail-media")
}

/// 详情两列网格：`<div class="f-detail-grid">…</div>`。
pub fn detail_grid() -> Element {
    Element::new("div").class("f-detail-grid")
}

/// 详情列：`<div class="f-detail-col">…</div>`。
pub fn detail_col() -> Element {
    Element::new("div").class("f-detail-col")
}

/// 详情卡片：`<div class="f-detail-card">…</div>`。
pub fn detail_card() -> Element {
    Element::new("div").class("f-detail-card")
}

/// 详情小节标题：`<div class="f-detail-section">基本信息</div>`。
pub fn detail_section(text: &str) -> Element {
    Element::new("div").class("f-detail-section").text(text)
}

/// 详情条目：`<div class="f-detail-item">`（左标签 + 右值，非末项带虚线分隔）。
pub fn detail_item() -> Element {
    Element::new("div").class("f-detail-item")
}

/// 详情条目标签：`<span class="f-detail-label">IP</span>`。
pub fn detail_label(text: &str) -> Element {
    Element::new("span").class("f-detail-label").text(text)
}

/// 详情条目值：`<span class="f-detail-value">104.16.0.0</span>`（等宽、右对齐、可选中）。
pub fn detail_value(text: &str) -> Element {
    Element::new("span").class("f-detail-value").text(text)
}

/// 帮助 / 文档外壳：`<div class="f-help">…</div>`。
pub fn help() -> Element {
    Element::new("div").class("f-help")
}

/// 帮助摘要：`<div class="f-help-summary">…</div>`，`warning` 为真时加 `is-warning`。
pub fn help_summary(warning: bool) -> Element {
    Element::new("div")
        .class("f-help-summary")
        .when(warning, |element| element.class("is-warning"))
}

/// 帮助标题：`<div class="f-help-title">使用指南</div>`。
pub fn help_title(text: &str) -> Element {
    Element::new("div").class("f-help-title").text(text)
}

/// 帮助双列网格：`<div class="f-help-grid">…</div>`。
pub fn help_grid() -> Element {
    Element::new("div").class("f-help-grid")
}

/// 帮助卡片：`<div class="f-help-card"><h4>卡片一</h4><p>说明文字，双列排布。</p></div>`。
pub fn help_card() -> Element {
    Element::new("div").class("f-help-card")
}

/// 帮助单列列表：`<div class="f-help-list">…</div>`。
pub fn help_list() -> Element {
    Element::new("div").class("f-help-list")
}

/// 帮助示例：`<div class="f-help-example"><h4>示例路径</h4><pre>…</pre></div>`。
pub fn help_example() -> Element {
    Element::new("div").class("f-help-example")
}

/// 日志窗：`<div class="f-logs">…</div>`（两套主题都是深底，文本可选中）。
pub fn logs() -> Element {
    Element::new("div").class("f-logs")
}

/// 日志行：`<div class="f-logs__line">[12:30:41] INFO  connected 104.16.0.0:443</div>`。
pub fn logs_line(text: &str) -> Element {
    Element::new("div").class("f-logs__line").text(text)
}

/// 日志加载中：`<div class="f-logs__loading">…</div>`。
pub fn logs_loading(text: &str) -> Element {
    Element::new("div").class("f-logs__loading").text(text)
}

/// 日志底栏：`<div class="f-logs__footer">…</div>`。
pub fn logs_footer() -> Element {
    Element::new("div").class("f-logs__footer")
}

/// 日志底栏文字：`<p class="f-logs__foot-text">…</p>`。
pub fn logs_foot_text(text: &str) -> Element {
    Element::new("p").class("f-logs__foot-text").text(text)
}

/// 日志弹窗：`<div class="f-logs-modal">…</div>`（`width: 90vw; max-width: 1400px`）。
pub fn logs_modal() -> Element {
    Element::new("div").class("f-logs-modal")
}

/// 二维码框：`<div class="f-qr">…</div>`（始终白底，保证扫码）。
pub fn qr() -> Element {
    Element::new("div").class("f-qr")
}

/// 二维码说明：`<div class="f-qr__caption">订阅二维码（仅外框）</div>`。
pub fn qr_caption(text: &str) -> Element {
    Element::new("div").class("f-qr__caption").text(text)
}
