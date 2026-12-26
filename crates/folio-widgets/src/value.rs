//! 数值：卡片右侧主数值 / 单位 / 星标。

use crate::element::Element;

/// 主数值语义色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueTone {
    /// 默认：`f-value`
    Default,
    /// `f-value--success`
    Success,
    /// `f-value--warn`
    Warn,
    /// `f-value--danger`
    Danger,
    /// 弱化：`f-value--muted`
    Muted,
}

impl ValueTone {
    /// 全部语义变体。
    pub const ALL: [Self; 5] = [
        Self::Default,
        Self::Success,
        Self::Warn,
        Self::Danger,
        Self::Muted,
    ];

    /// 语义修饰类名。
    pub(crate) fn class(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Success => Some("f-value--success"),
            Self::Warn => Some("f-value--warn"),
            Self::Danger => Some("f-value--danger"),
            Self::Muted => Some("f-value--muted"),
        }
    }
}

/// 主数值：`<div class="f-value">12 次</div>`（demo `#shell` 的 `f-card__side`）。
///
/// 语义变体：`<div class="f-value f-value--success">¥ 1.60</div>`。
pub fn value(text: &str, tone: ValueTone) -> Element {
    let element = Element::new("div").class("f-value");
    match tone.class() {
        Some(class) => element.class(class).text(text),
        None => element.text(text),
    }
}

/// 单位语义色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitTone {
    /// 默认：`f-unit`
    Default,
    /// `f-unit--warn`
    Warn,
    /// `f-unit--success`
    Success,
}

impl UnitTone {
    /// 全部语义变体。
    pub const ALL: [Self; 3] = [Self::Default, Self::Warn, Self::Success];

    /// 语义修饰类名。
    pub(crate) fn class(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Warn => Some("f-unit--warn"),
            Self::Success => Some("f-unit--success"),
        }
    }
}

/// 单位：`<span class="f-unit">今日</span>`（demo `#shell`，主数值下方）。
///
/// 语义变体：`<span class="f-unit f-unit--warn">忙时</span>`。
pub fn unit(text: &str, tone: UnitTone) -> Element {
    let element = Element::new("span").class("f-unit");
    match tone.class() {
        Some(class) => element.class(class).text(text),
        None => element.text(text),
    }
}

/// 星标：`<span class="f-star">★</span>`（demo `#shell`，放在 `f-card__title` 最前）。
pub fn star() -> Element {
    Element::new("span").class("f-star").text("★")
}
