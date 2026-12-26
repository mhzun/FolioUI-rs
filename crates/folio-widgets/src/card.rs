//! 卡片：`f-card` 及其子元素。

use crate::element::Element;

/// 卡片外观变体。
///
/// 每个变体对应一组修饰类，class 顺序照抄 demo（`f-card f-card--accent f-card--hover`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardVariant {
    /// 基础卡片：`f-card`
    Plain,
    /// 可悬停：`f-card f-card--hover`
    Hover,
    /// 左侧强调条：`f-card f-card--accent`
    Accent,
    /// 强调条 + 可悬停：`f-card f-card--accent f-card--hover`
    AccentHover,
    /// 入场动画：`f-card f-card--enter`（错峰序号用 `.style("--i:3")` 传）
    Enter,
}

impl CardVariant {
    /// 全部外观变体。
    pub const ALL: [Self; 5] = [
        Self::Plain,
        Self::Hover,
        Self::Accent,
        Self::AccentHover,
        Self::Enter,
    ];

    /// 追加在 `f-card` 之后的修饰类。
    pub(crate) fn modifiers(self) -> &'static [&'static str] {
        match self {
            Self::Plain => &[],
            Self::Hover => &["f-card--hover"],
            Self::Accent => &["f-card--accent"],
            Self::AccentHover => &["f-card--accent", "f-card--hover"],
            Self::Enter => &["f-card--enter"],
        }
    }
}

/// 卡片状态类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardState {
    /// 不加状态类
    Default,
    /// 选中态：`is-selected`
    Selected,
}

impl CardState {
    /// 全部状态。
    pub const ALL: [Self; 2] = [Self::Default, Self::Selected];

    /// 状态类名。
    pub(crate) fn class(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Selected => Some("is-selected"),
        }
    }
}

/// 卡片：`<article class="f-card f-card--hover">…</article>`（demo `#shell`）。
///
/// 标签名取 demo 里列表 / 卡片 / 数值网格三处一致的 `article`；
/// 表格、空态这类当容器用的 `div.f-card` 直接用 [`Element::new`] 拼。
pub fn card(variant: CardVariant, state: CardState) -> Element {
    let element = Element::new("article")
        .class("f-card")
        .classes(variant.modifiers());
    match state.class() {
        Some(class) => element.class(class),
        None => element,
    }
}

/// 卡片主区：`<div class="f-card__main">…</div>`（demo `#shell`，卡片左侧）。
pub fn card_main() -> Element {
    Element::new("div").class("f-card__main")
}

/// 卡片标题行：`<div class="f-card__title">…</div>`（demo `#shell`，放名称与徽章）。
pub fn card_title() -> Element {
    Element::new("div").class("f-card__title")
}

/// 卡片名称：`<span class="f-card__name">第一条记录</span>`（demo `#shell`）。
pub fn card_name(text: &str) -> Element {
    Element::new("span").class("f-card__name").text(text)
}

/// 卡片描述行：`<div class="f-card__meta">…</div>`（demo `#shell`，标题下方）。
pub fn card_meta() -> Element {
    Element::new("div").class("f-card__meta")
}

/// 卡片描述：`<span class="f-card__desc">描述文字，过长会自动省略</span>`（demo `#shell`）。
pub fn card_desc(text: &str) -> Element {
    Element::new("span").class("f-card__desc").text(text)
}

/// 卡片右侧：`<div class="f-card__side">…</div>`（demo `#shell`，放数值与单位）。
pub fn card_side() -> Element {
    Element::new("div").class("f-card__side")
}
