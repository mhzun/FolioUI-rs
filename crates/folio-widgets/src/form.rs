//! 表单组件：字段 / 标签 / 说明、输入框、下拉、多行文本、开关、复选、单选、搜索、分段、选项卡。
//!
//! 标签名、class、属性与子节点顺序照抄 `reference/demo-index.html` 的「表单」「选项卡」两节；
//! 校验态用 `is-invalid` / `is-valid`，选中态用 `is-active`（与原版一致）。

use crate::element::Element;

/// 文本输入框的 `type`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    /// `text`
    Text,
    /// `password`
    Password,
    /// `search`
    Search,
    /// `email`
    Email,
    /// `number`
    Number,
    /// `url`
    Url,
    /// `tel`
    Tel,
}

impl InputKind {
    /// 全部种类。
    pub const ALL: [Self; 7] = [
        Self::Text,
        Self::Password,
        Self::Search,
        Self::Email,
        Self::Number,
        Self::Url,
        Self::Tel,
    ];

    /// `type` 属性值。
    pub(crate) fn value(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Password => "password",
            Self::Search => "search",
            Self::Email => "email",
            Self::Number => "number",
            Self::Url => "url",
            Self::Tel => "tel",
        }
    }
}

/// 输入框 / 多行文本的校验状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldState {
    /// 不加状态类
    Default,
    /// 校验失败：`is-invalid`
    Invalid,
    /// 校验通过：`is-valid`
    Valid,
}

impl FieldState {
    /// 全部状态。
    pub const ALL: [Self; 3] = [Self::Default, Self::Invalid, Self::Valid];

    /// 状态类名。
    pub(crate) fn class(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Invalid => Some("is-invalid"),
            Self::Valid => Some("is-valid"),
        }
    }
}

/// 字段容器：`<div class="f-field">`。
pub fn field() -> Element {
    Element::new("div").class("f-field")
}

/// 字段标签：`<label class="f-label">输入框</label>`。
pub fn label(text: &str) -> Element {
    Element::new("label").class("f-label").text(text)
}

/// 字段说明：`<p class="f-hint">带说明文字，字号 12px</p>`。
pub fn hint(text: &str) -> Element {
    Element::new("p").class("f-hint").text(text)
}

/// 输入框：`<input class="f-input" type="text">`。
///
/// `placeholder` / `value` / `disabled` / `style` 由调用方用 `.attr()` / `.disabled()` 补。
pub fn input(kind: InputKind, state: FieldState) -> Element {
    let mut element = Element::new("input").class("f-input");
    if let Some(class) = state.class() {
        element = element.class(class);
    }
    element.attr("type", kind.value())
}

/// 多行文本：`<textarea class="f-textarea"></textarea>`。
pub fn textarea(state: FieldState) -> Element {
    let mut element = Element::new("textarea").class("f-textarea");
    if let Some(class) = state.class() {
        element = element.class(class);
    }
    element
}

/// 下拉选择：`<select class="f-select">`，选项用 [`option`]。
pub fn select() -> Element {
    Element::new("select").class("f-select")
}

/// 下拉选项：`<option>选项一</option>`。
pub fn option(text: &str) -> Element {
    Element::new("option").text(text)
}

/// 开关：`<label class="f-switch"><input type="checkbox" checked><span class="f-switch__track"></span></label>`。
pub fn switch(checked: bool) -> Element {
    switch_with(checked, false)
}

/// 开关（可禁用）。
pub fn switch_with(checked: bool, disabled: bool) -> Element {
    Element::new("label")
        .class("f-switch")
        .child(
            Element::new("input")
                .attr("type", "checkbox")
                .checked(checked)
                .disabled(disabled),
        )
        .child(Element::new("span").class("f-switch__track"))
}

/// 开关行：`<div class="f-switch-row">`。
pub fn switch_row() -> Element {
    Element::new("div").class("f-switch-row")
}

/// 复选框：`<label class="f-checkbox"><input type="checkbox" checked><span class="f-checkbox__label">启用自动获取</span></label>`。
pub fn checkbox(text: &str, checked: bool) -> Element {
    checkbox_with(text, checked, false)
}

/// 复选框（可禁用）：`<label class="f-checkbox"><input type="checkbox" disabled><span class="f-checkbox__label">已禁用项</span></label>`。
pub fn checkbox_with(text: &str, checked: bool, disabled: bool) -> Element {
    Element::new("label")
        .class("f-checkbox")
        .child(
            Element::new("input")
                .attr("type", "checkbox")
                .checked(checked)
                .disabled(disabled),
        )
        .child(Element::new("span").class("f-checkbox__label").text(text))
}

/// 复选 / 单选行：`<div class="f-checkbox-row">`。
pub fn checkbox_row() -> Element {
    Element::new("div").class("f-checkbox-row")
}

/// 单选框：`<label class="f-radio"><input type="radio" name="r" checked><span class="f-radio__label">按月</span></label>`。
pub fn radio(name: &str, text: &str, checked: bool) -> Element {
    radio_with(name, text, checked, false)
}

/// 单选框（可禁用）。
pub fn radio_with(name: &str, text: &str, checked: bool, disabled: bool) -> Element {
    Element::new("label")
        .class("f-radio")
        .child(
            Element::new("input")
                .attr("type", "radio")
                .attr("name", name)
                .checked(checked)
                .disabled(disabled),
        )
        .child(Element::new("span").class("f-radio__label").text(text))
}

/// 搜索输入框：`<input class="f-search__input" type="text">`。
pub fn search_input() -> Element {
    Element::new("input")
        .class("f-search__input")
        .attr("type", "text")
}

/// 搜索框：`<label class="f-search">` + 图标 + 给定的输入框（[`search_input`]）。
///
/// 清空按钮用 [`search_clear`] 追加（demo 的顺序是图标 → 输入框 → 清空按钮）。
pub fn search(input: Element) -> Element {
    Element::new("label")
        .class("f-search")
        .child(search_icon())
        .child(input)
}

/// 搜索图标（demo 里的放大镜 SVG）。
fn search_icon() -> Element {
    Element::new("svg")
        .class("f-search__icon")
        .attr("viewBox", "0 0 24 24")
        .attr("fill", "none")
        .attr("stroke", "currentColor")
        .attr("stroke-width", "2")
        .attr("stroke-linecap", "round")
        .child(
            Element::new("circle")
                .attr("cx", "11")
                .attr("cy", "11")
                .attr("r", "7"),
        )
        .child(Element::new("path").attr("d", "M20 20l-3.2-3.2"))
}

/// 搜索清空按钮：`<button class="f-search__clear" type="button" aria-label="清空">✕</button>`。
pub fn search_clear() -> Element {
    Element::new("button")
        .class("f-search__clear")
        .attr("type", "button")
        .attr("aria-label", "清空")
        .text("✕")
}

/// 分段控件：`<div class="f-segmented">`，子项用 [`segmented_item`]。
pub fn segmented() -> Element {
    Element::new("div").class("f-segmented")
}

/// 分段项：`<button type="button" class="is-active">全部</button>`。
pub fn segmented_item(text: &str, active: bool) -> Element {
    Element::new("button")
        .attr("type", "button")
        .when(active, |element| element.class("is-active"))
        .text(text)
}

/// 选项卡容器：`<div class="f-tabs">`，子项用 [`tab`]。
pub fn tabs() -> Element {
    Element::new("div").class("f-tabs")
}

/// 选项卡：`<button class="f-tabs__tab is-active" data-tab="t1">概览</button>`。
pub fn tab(key: &str, text: &str, active: bool) -> Element {
    Element::new("button")
        .class("f-tabs__tab")
        .when(active, |element| element.class("is-active"))
        .attr("data-tab", key)
        .text(text)
}

/// 选项卡面板：`<div data-tab-panel="t1">`，`hidden` 与激活项互斥（由 `init_tabs` 维护）。
pub fn tab_panel(key: &str, hidden: bool) -> Element {
    Element::new("div")
        .attr("data-tab-panel", key)
        .when(hidden, |element| element.attr("hidden", ""))
}
