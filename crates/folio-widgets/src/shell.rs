//! 外壳组件：展示卡 / 页头、两栏工作区 / 面板、分栏、图标链接卡、头像、底栏数值、复制进度。
//!
//! 标签名、class 与属性照抄 `reference/demo-index.html` 的「展示卡 / 登录卡」「两栏工作区」
//! 「折叠分区 → 图标链接卡」「弹窗外壳 → 分栏」「日志 / 二维码 / 复制进度」与 `#shell` 底栏。

use crate::element::Element;

/// 展示卡：`<div class="f-panel">…</div>`（顶部 3px 流光条 + 入场动画）。
///
/// `plain` 为真时加 `f-panel--plain`（去掉流光条）。
pub fn panel(plain: bool) -> Element {
    Element::new("div")
        .class("f-panel")
        .when(plain, |element| element.class("f-panel--plain"))
}

/// 页头：`<div class="f-page-head">…</div>`（居中，图标 + 标题 + 副标题）。
pub fn page_head() -> Element {
    Element::new("div").class("f-page-head")
}

/// 页头图标：`<div class="f-page-icon">…</div>`（64px 品牌渐变方块，SVG 由调用方补）。
pub fn page_icon() -> Element {
    Element::new("div").class("f-page-icon")
}

/// 页头标题：`<h1 class="f-page-title">管理后台</h1>`。
pub fn page_title(text: &str) -> Element {
    Element::new("h1").class("f-page-title").text(text)
}

/// 页头副标题：`<p class="f-page-sub">输入管理员密码进入面板</p>`。
pub fn page_sub(text: &str) -> Element {
    Element::new("p").class("f-page-sub").text(text)
}

/// 工作区里详情面板的位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneSide {
    /// 详情在右（默认，不写 `data-pane`）
    Right,
    /// 详情在左：`data-pane="left"`
    Left,
    /// 只有列表：`data-pane="none"`
    None,
}

impl PaneSide {
    /// 全部位置。
    pub const ALL: [Self; 3] = [Self::Right, Self::Left, Self::None];

    /// `data-pane` 属性值（默认位置不写属性）。
    pub(crate) fn attr(self) -> Option<&'static str> {
        match self {
            Self::Right => None,
            Self::Left => Some("left"),
            Self::None => Some("none"),
        }
    }
}

/// 两栏工作区：`<div class="f-workspace">…</div>`（左列表 + 右详情，窄窗口自动单列）。
pub fn workspace(side: PaneSide) -> Element {
    let element = Element::new("div").class("f-workspace");
    match side.attr() {
        Some(value) => element.attr("data-pane", value),
        None => element,
    }
}

/// 面板：`<aside class="f-pane">…</aside>`（头 / 滚动内容 / 尾三段）。
pub fn pane() -> Element {
    Element::new("aside").class("f-pane")
}

/// 裸面板：`<section class="f-pane f-pane--bare">…</section>`（无底色 / 边框 / 阴影）。
pub fn pane_bare() -> Element {
    Element::new("section")
        .class("f-pane")
        .class("f-pane--bare")
}

/// 面板头：`<div class="f-pane__head">适配器设置</div>`。
pub fn pane_head(text: &str) -> Element {
    Element::new("div").class("f-pane__head").text(text)
}

/// 面板内容区：`<div class="f-pane__body">…</div>`（永远可滚、不撑破布局）。
pub fn pane_body() -> Element {
    Element::new("div").class("f-pane__body")
}

/// 面板尾：`<div class="f-pane__foot">…</div>`。
pub fn pane_foot() -> Element {
    Element::new("div").class("f-pane__foot")
}

/// 分栏外壳：`<div class="f-split">…</div>`（左媒体 / 右内容）。
pub fn split() -> Element {
    Element::new("div").class("f-split")
}

/// 分栏媒体区：`<div class="f-split__media">…</div>`。
pub fn split_media() -> Element {
    Element::new("div").class("f-split__media")
}

/// 分栏内容区：`<div class="f-split__content">…</div>`。
pub fn split_content() -> Element {
    Element::new("div").class("f-split__content")
}

/// 图标链接卡的配色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileKind {
    /// 中性（默认，不加修饰类）
    Plain,
    /// 品牌：`f-tile--brand`
    Brand,
    /// GitHub：`f-tile--gh`
    Gh,
    /// Telegram：`f-tile--tg`
    Tg,
    /// 返回顶部：`f-tile--up`
    Up,
}

impl TileKind {
    /// 全部配色。
    pub const ALL: [Self; 5] = [Self::Plain, Self::Brand, Self::Gh, Self::Tg, Self::Up];

    /// 追加在 `f-tile` 之后的配色类。
    pub(crate) fn class(self) -> Option<&'static str> {
        match self {
            Self::Plain => None,
            Self::Brand => Some("f-tile--brand"),
            Self::Gh => Some("f-tile--gh"),
            Self::Tg => Some("f-tile--tg"),
            Self::Up => Some("f-tile--up"),
        }
    }
}

/// 图标链接卡：`<a class="f-tile f-tile--gh" title="GitHub">…</a>`，SVG 由调用方补。
pub fn tile(kind: TileKind, title: &str) -> Element {
    let element = Element::new("a").class("f-tile");
    let element = match kind.class() {
        Some(class) => element.class(class),
        None => element,
    };
    element.attr("title", title)
}

/// 头像尺寸。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvatarSize {
    /// 32px（默认，不加修饰类）
    Md,
    /// 24px：`f-avatar--sm`
    Sm,
    /// 40px：`f-avatar--lg`
    Lg,
}

impl AvatarSize {
    /// 全部尺寸。
    pub const ALL: [Self; 3] = [Self::Md, Self::Sm, Self::Lg];

    /// 追加在 `f-avatar` 之后的尺寸类。
    pub(crate) fn class(self) -> Option<&'static str> {
        match self {
            Self::Md => None,
            Self::Sm => Some("f-avatar--sm"),
            Self::Lg => Some("f-avatar--lg"),
        }
    }
}

/// 头像：`<span class="f-avatar">…</span>`（文字首字母或 `<img>`）。
pub fn avatar(size: AvatarSize) -> Element {
    let element = Element::new("span").class("f-avatar");
    match size.class() {
        Some(class) => element.class(class),
        None => element,
    }
}

/// 底栏 / 状态行的语义。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatTone {
    /// 中性（默认，不加状态类）
    Default,
    /// 警示：`is-warn`
    Warn,
    /// 危险：`is-danger`
    Danger,
}

impl StatTone {
    /// 全部语义。
    pub const ALL: [Self; 3] = [Self::Default, Self::Warn, Self::Danger];

    /// 状态类名。
    pub(crate) fn class(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Warn => Some("is-warn"),
            Self::Danger => Some("is-danger"),
        }
    }
}

/// 状态行：`<div class="f-stat">…</div>`（单行省略）。
pub fn stat(text: &str, tone: StatTone) -> Element {
    let element = Element::new("div").class("f-stat");
    let element = match tone.class() {
        Some(class) => element.class(class),
        None => element,
    };
    element.text(text)
}

/// 金额：`<span class="f-amount">¥ 1,234.56</span>`（26px / 800 / 等宽数字）。
pub fn amount(text: &str) -> Element {
    Element::new("span").class("f-amount").text(text)
}

/// 金额行：`<div class="f-amount-row">…</div>`（金额 + 标签，基线对齐、可换行）。
pub fn amount_row() -> Element {
    Element::new("div").class("f-amount-row")
}

/// 明细行：`<div class="f-detail">现金 ¥1,000.00 · 券 ¥234.56 · 12:30 更新</div>`。
pub fn detail(text: &str, tone: StatTone) -> Element {
    let element = Element::new("div").class("f-detail");
    let element = match tone.class() {
        Some(class) => element.class(class),
        None => element,
    };
    element.text(text)
}

/// 操作区：`<div class="f-actions">…</div>`。
pub fn actions() -> Element {
    Element::new("div").class("f-actions")
}

/// 问号提示按钮：`<button class="f-hint-btn" type="button" data-tip="初始密码见部署文档">?</button>`。
pub fn hint_btn(tip: &str) -> Element {
    Element::new("button")
        .class("f-hint-btn")
        .attr("type", "button")
        .attr("data-tip", tip)
        .text("?")
}

/// 复制进度按钮：给已有按钮追加 `f-copy`（底部 3px 进度条走 `--f-copy-progress`）。
///
/// demo 的实例是 `<button class="f-btn f-btn--primary f-copy" style="--f-copy-progress:65%">`。
pub fn copy_progress(button: Element) -> Element {
    button.class("f-copy")
}

/// 版本小红点：`<span class="f-dot-ver"></span>`（右上角 9px 呼吸点）。
pub fn dot_ver() -> Element {
    Element::new("span").class("f-dot-ver")
}
