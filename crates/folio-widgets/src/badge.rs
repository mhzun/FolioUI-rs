//! 徽章族：徽章 / 小标签 / 标签 / 标签胶囊 / 状态点。

use crate::element::Element;

/// 徽章语义色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeTone {
    /// `f-badge--success`
    Success,
    /// `f-badge--warn`
    Warn,
    /// `f-badge--danger`
    Danger,
    /// `f-badge--info`
    Info,
    /// `f-badge--brand`
    Brand,
    /// `f-badge--neutral`
    Neutral,
    /// `f-badge--critical`（实底安全等级）
    Critical,
    /// `f-badge--high`（实底安全等级）
    High,
    /// `f-badge--elevated`（实底安全等级）
    Elevated,
    /// `f-badge--low`（实底安全等级）
    Low,
    /// `f-badge--verylow`（实底安全等级）
    VeryLow,
    /// `f-badge--warning`（实底）
    Warning,
}

impl BadgeTone {
    /// 全部语义变体。
    pub const ALL: [Self; 12] = [
        Self::Success,
        Self::Warn,
        Self::Danger,
        Self::Info,
        Self::Brand,
        Self::Neutral,
        Self::Critical,
        Self::High,
        Self::Elevated,
        Self::Low,
        Self::VeryLow,
        Self::Warning,
    ];

    /// 语义修饰类名。
    pub(crate) fn class(self) -> &'static str {
        match self {
            Self::Success => "f-badge--success",
            Self::Warn => "f-badge--warn",
            Self::Danger => "f-badge--danger",
            Self::Info => "f-badge--info",
            Self::Brand => "f-badge--brand",
            Self::Neutral => "f-badge--neutral",
            Self::Critical => "f-badge--critical",
            Self::High => "f-badge--high",
            Self::Elevated => "f-badge--elevated",
            Self::Low => "f-badge--low",
            Self::VeryLow => "f-badge--verylow",
            Self::Warning => "f-badge--warning",
        }
    }
}

/// 徽章填充：淡底或实底。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeFill {
    /// 淡底：`f-badge f-badge--<语义>`
    Soft,
    /// 实底：`f-badge f-badge--solid f-badge--<语义>`
    Solid,
}

impl BadgeFill {
    /// 全部填充。
    pub const ALL: [Self; 2] = [Self::Soft, Self::Solid];
}

/// 徽章：`<span class="f-badge f-badge--success">8 折</span>`（demo `#shell`）。
///
/// 实底：`<span class="f-badge f-badge--solid f-badge--critical">Critical</span>`（demo `#badges`）。
pub fn badge(text: &str, tone: BadgeTone, fill: BadgeFill) -> Element {
    let element = Element::new("span").class("f-badge");
    let element = match fill {
        BadgeFill::Soft => element,
        BadgeFill::Solid => element.class("f-badge--solid"),
    };
    element.class(tone.class()).text(text)
}

/// 中性小标签：`<span class="f-chip">1M</span>`（demo `#shell`）。
pub fn chip(text: &str) -> Element {
    Element::new("span").class("f-chip").text(text)
}

/// 品牌标签：`<span class="f-tag">含券</span>`（demo `#shell` 的底栏）。
pub fn tag(text: &str) -> Element {
    Element::new("span").class("f-tag").text(text)
}

/// 标签胶囊语义。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagPillTone {
    /// `f-tag-pill--auto`
    Auto,
    /// `f-tag-pill--manual`
    Manual,
    /// `f-tag-pill--brand`
    Brand,
}

impl TagPillTone {
    /// 全部语义变体。
    pub const ALL: [Self; 3] = [Self::Auto, Self::Manual, Self::Brand];

    /// 语义修饰类名。
    pub(crate) fn class(self) -> &'static str {
        match self {
            Self::Auto => "f-tag-pill--auto",
            Self::Manual => "f-tag-pill--manual",
            Self::Brand => "f-tag-pill--brand",
        }
    }
}

/// `f-tag-pill` 与语义修饰类（[`crate::metric`] 拼 `f-metric__tag` 时复用）。
pub(crate) fn tag_pill_classes(tone: TagPillTone) -> [&'static str; 2] {
    ["f-tag-pill", tone.class()]
}

/// 标签胶囊：`<span class="f-tag-pill f-tag-pill--auto">自动</span>`（demo `#workspace`）。
pub fn tag_pill(text: &str, tone: TagPillTone) -> Element {
    Element::new("span")
        .classes(&tag_pill_classes(tone))
        .text(text)
}

/// 状态点种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusKind {
    /// 灰色默认：`f-status`
    Default,
    /// 加载中：`f-status f-status--loading`
    Loading,
    /// 正常：`f-status f-status--success`
    Success,
    /// 失败：`f-status f-status--error`
    Error,
}

impl StatusKind {
    /// 全部种类。
    pub const ALL: [Self; 4] = [Self::Default, Self::Loading, Self::Success, Self::Error];

    /// 修饰类名。
    pub(crate) fn class(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Loading => Some("f-status--loading"),
            Self::Success => Some("f-status--success"),
            Self::Error => Some("f-status--error"),
        }
    }
}

/// 状态点：`<span class="f-status f-status--loading"></span>`（demo `#badges`）。
pub fn status(kind: StatusKind) -> Element {
    let element = Element::new("span").class("f-status");
    match kind.class() {
        Some(class) => element.class(class),
        None => element,
    }
}
