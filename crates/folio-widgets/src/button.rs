//! 按钮：`f-btn` 的语义 / 尺寸 / 形态 / 状态。

use crate::element::Element;

/// 按钮语义。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtnTone {
    /// 次要操作：`f-btn`
    Default,
    /// 主要操作：`f-btn--primary`
    Primary,
    /// 危险操作：`f-btn--danger`
    Danger,
    /// 警示（确认破坏性操作）：`f-btn--amber`
    Amber,
    /// 描边：`f-btn--ghost`
    Ghost,
}

impl BtnTone {
    /// 全部语义。
    pub const ALL: [Self; 5] = [
        Self::Default,
        Self::Primary,
        Self::Danger,
        Self::Amber,
        Self::Ghost,
    ];

    /// 语义修饰类名。
    pub(crate) fn class(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Primary => Some("f-btn--primary"),
            Self::Danger => Some("f-btn--danger"),
            Self::Amber => Some("f-btn--amber"),
            Self::Ghost => Some("f-btn--ghost"),
        }
    }
}

/// 按钮尺寸。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtnSize {
    /// 默认（38px 高）：`f-btn`
    Default,
    /// 小号：`f-btn--sm`
    Sm,
    /// 大号：`f-btn--lg`
    Lg,
}

impl BtnSize {
    /// 全部尺寸。
    pub const ALL: [Self; 3] = [Self::Default, Self::Sm, Self::Lg];

    /// 尺寸修饰类名。
    pub(crate) fn class(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Sm => Some("f-btn--sm"),
            Self::Lg => Some("f-btn--lg"),
        }
    }
}

/// 按钮形态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtnShape {
    /// 行内按钮：`f-btn`
    Default,
    /// 块级：`f-btn--block`
    Block,
    /// 正方形图标按钮：`f-btn--icon`
    Icon,
}

impl BtnShape {
    /// 全部形态。
    pub const ALL: [Self; 3] = [Self::Default, Self::Block, Self::Icon];

    /// 形态修饰类名。
    pub(crate) fn class(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Block => Some("f-btn--block"),
            Self::Icon => Some("f-btn--icon"),
        }
    }
}

/// 按钮状态类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtnState {
    /// 不加状态类
    Default,
    /// 激活态：`is-active`
    Active,
    /// 加载中（内嵌转圈）：`is-loading`
    Loading,
    /// 图标自转：`is-spinning`
    Spinning,
    /// 禁用样式类：`is-disabled`（原生禁用用 [`Element::disabled`]）
    Disabled,
}

impl BtnState {
    /// 全部状态。
    pub const ALL: [Self; 5] = [
        Self::Default,
        Self::Active,
        Self::Loading,
        Self::Spinning,
        Self::Disabled,
    ];

    /// 状态类名。
    pub(crate) fn class(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Active => Some("is-active"),
            Self::Loading => Some("is-loading"),
            Self::Spinning => Some("is-spinning"),
            Self::Disabled => Some("is-disabled"),
        }
    }
}

/// 按钮：`<button class="f-btn f-btn--primary f-btn--sm">新建</button>`（demo `#shell`）。
///
/// class 顺序固定为 `f-btn` → 语义 → 形态 → 尺寸 → 状态，与 demo 一致
/// （`f-btn f-btn--primary f-btn--block f-btn--lg`、`f-btn f-btn--icon is-active`）。
/// 内容用 `.text()` / `.child()` 填：文字按钮 `.text("主要操作")`，
/// 图标按钮 `.child(svg)`。demo 里的 `title` / `data-tip` / `type` 用 `.attr()` 补。
pub fn btn(tone: BtnTone, size: BtnSize, shape: BtnShape, state: BtnState) -> Element {
    let mut element = Element::new("button").class("f-btn");
    for class in [tone.class(), shape.class(), size.class(), state.class()]
        .into_iter()
        .flatten()
    {
        element = element.class(class);
    }
    element
}
