//! 提示块：`f-notice` 五个语义变体，以及兼容旧类名
//! （`f-message` / `f-callout` / `f-code` / `f-alert-box` / `f-alert-note` / `f-alert-text`）。
//!
//! 结构照抄 `reference/demo-index.html` 的「提示块」一节与「展示卡」里的 `f-message`。

use crate::element::Element;

/// 提示块语义。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeTone {
    /// 中性（默认，不加修饰类）
    Plain,
    /// 信息：`f-notice--info`
    Info,
    /// 成功：`f-notice--success`
    Success,
    /// 注意：`f-notice--warn`
    Warn,
    /// 危险：`f-notice--danger`
    Danger,
    /// 品牌：`f-notice--brand`
    Brand,
}

impl NoticeTone {
    /// 全部语义。
    pub const ALL: [Self; 6] = [
        Self::Plain,
        Self::Info,
        Self::Success,
        Self::Warn,
        Self::Danger,
        Self::Brand,
    ];

    /// 追加在 `f-notice` 之后的语义类。
    pub(crate) fn class(self) -> Option<&'static str> {
        match self {
            Self::Plain => None,
            Self::Info => Some("f-notice--info"),
            Self::Success => Some("f-notice--success"),
            Self::Warn => Some("f-notice--warn"),
            Self::Danger => Some("f-notice--danger"),
            Self::Brand => Some("f-notice--brand"),
        }
    }
}

/// 提示块：`<div class="f-notice f-notice--info">…</div>`。
///
/// 子节点顺序照抄 demo：图标（[`notice_icon`]）+ 一个内容 `div`（可含 [`notice_title`]）。
pub fn notice(tone: NoticeTone) -> Element {
    let element = Element::new("div").class("f-notice");
    match tone.class() {
        Some(class) => element.class(class),
        None => element,
    }
}

/// 提示块图标：`<svg class="f-notice__icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">`。
///
/// 图形由调用方用 `.child()` 补（demo 里每个语义一套 `<circle>` / `<path>`）。
pub fn notice_icon() -> Element {
    Element::new("svg")
        .class("f-notice__icon")
        .attr("viewBox", "0 0 24 24")
        .attr("fill", "none")
        .attr("stroke", "currentColor")
        .attr("stroke-width", "2")
}

/// 提示块标题：`<span class="f-notice__title">提示</span>`。
pub fn notice_title(text: &str) -> Element {
    Element::new("span").class("f-notice__title").text(text)
}

/// 兼容旧类名的消息条语义。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageKind {
    /// 中性（默认，不加修饰类）
    Plain,
    /// 成功：`f-message--success`
    Success,
    /// 失败：`f-message--error`（带 `f-shake` 动画）
    Error,
}

impl MessageKind {
    /// 全部语义。
    pub const ALL: [Self; 3] = [Self::Plain, Self::Success, Self::Error];

    /// 追加在 `f-message` 之后的语义类。
    pub(crate) fn class(self) -> Option<&'static str> {
        match self {
            Self::Plain => None,
            Self::Success => Some("f-message--success"),
            Self::Error => Some("f-message--error"),
        }
    }
}

/// 消息条：`<div class="f-message f-message--success">登录成功，正在进入面板…</div>`。
pub fn message(kind: MessageKind) -> Element {
    let element = Element::new("div").class("f-message");
    match kind.class() {
        Some(class) => element.class(class),
        None => element,
    }
}

/// 兼容旧类名的标注块语义。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalloutKind {
    /// 中性（默认，不加修饰类）
    Plain,
    /// 通过：`f-callout--ok`
    Ok,
    /// 路由：`f-callout--route`
    Route,
}

impl CalloutKind {
    /// 全部语义。
    pub const ALL: [Self; 3] = [Self::Plain, Self::Ok, Self::Route];

    /// 追加在 `f-callout` 之后的语义类。
    pub(crate) fn class(self) -> Option<&'static str> {
        match self {
            Self::Plain => None,
            Self::Ok => Some("f-callout--ok"),
            Self::Route => Some("f-callout--route"),
        }
    }
}

/// 标注块：`<div class="f-callout f-callout--ok">…</div>`。
pub fn callout(kind: CalloutKind) -> Element {
    let element = Element::new("div").class("f-callout");
    match kind.class() {
        Some(class) => element.class(class),
        None => element,
    }
}

/// 代码块：`<div class="f-code">ADMIN_TOKEN=xxxxxxxx  # 环境变量，改动后需重启</div>`。
pub fn code(text: &str) -> Element {
    Element::new("div").class("f-code").text(text)
}

/// 危险提示框：`<div class="f-alert-box">…</div>`（可含 `<ol>` 步骤列表）。
pub fn alert_box() -> Element {
    Element::new("div").class("f-alert-box")
}

/// 信息提示框：`<div class="f-alert-note">…</div>`。
pub fn alert_note() -> Element {
    Element::new("div").class("f-alert-note")
}

/// 信息提示框标题：`<p class="f-alert-note__title">…</p>`。
pub fn alert_note_title(text: &str) -> Element {
    Element::new("p").class("f-alert-note__title").text(text)
}

/// 危险提示文字：`<p class="f-alert-text">…</p>`。
pub fn alert_text(text: &str) -> Element {
    Element::new("p").class("f-alert-text").text(text)
}
