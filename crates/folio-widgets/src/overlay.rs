//! 浮层：轻提示（toast）、提示框（tooltip）、下拉菜单（menu）、模态（modal）。
//!
//! 结构与行为照抄 `reference/folio.js` 的 `toast` / `dismissToast` /
//! `showTip` / `positionTip` / `hideTip` / `menu` / `closeMenu` / `modal`：
//!
//! - toast：最多 4 条（超限先收最早的）、悬停暂停、移出后 1200ms 继续、点击关闭、
//!   退场加 `is-out` 并在 220ms 后移除；
//! - tooltip：悬停 120ms 后出现、聚焦立即出现、Esc / 失焦 / 滚动 / 缩放隐藏、
//!   下方放不下翻到上方、左右夹在 8px 留白内；
//! - menu：贴锚点左下方（间距 6）、放不下翻上去、打开即聚焦第一项、
//!   上下方向键循环、Esc 关闭并把焦点还给锚点、点外面关闭；
//! - modal：遮罩 + 对话框、打开时锁宿主滚动、焦点圈在对话框里、
//!   Esc / 点遮罩可关（`dismissible`）、关闭后焦点还给触发者、初始焦点取第一个可聚焦控件。

use folio_input::{is_focusable, Key, Session};
use folio_style::{NodeId, StyledNode, Tree};

use crate::element::Element;

/// 矩形（视口坐标）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    /// 左边界
    pub x: f32,
    /// 上边界
    pub y: f32,
    /// 宽度
    pub width: f32,
    /// 高度
    pub height: f32,
}

impl Rect {
    /// 右边界。
    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    /// 下边界。
    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }
}

/// 提示框定位（等价 `positionTip`）：`(top, left)`。
///
/// 默认在目标下方（间距 8），下方放不下翻到上方；左右夹在 `[8, 视口宽 - 宽 - 8]`。
pub fn place_tooltip(anchor: Rect, size: (f32, f32), viewport: (f32, f32)) -> (f32, f32) {
    const PAD: f32 = 8.0;
    let (tip_width, tip_height) = size;
    let mut top = anchor.bottom() + PAD;
    if top + tip_height > viewport.1 - PAD {
        top = (anchor.y - tip_height - PAD).max(PAD);
    }
    let mut left = anchor.x + anchor.width / 2.0 - tip_width / 2.0;
    left = left.min(viewport.0 - tip_width - PAD).max(PAD);
    (top, left)
}

/// 菜单定位（等价 `menu` 的定位段）：`(top, left)`。
///
/// 默认贴锚点左下方（间距 6），下方放不下翻到上方；`left` 取
/// `min(锚点左边界, 视口宽 - 菜单宽 - 8)`，再夹到不小于 8。
pub fn place_menu(anchor: Rect, size: (f32, f32), viewport: (f32, f32)) -> (f32, f32) {
    const GAP: f32 = 6.0;
    const PAD: f32 = 8.0;
    let (menu_width, menu_height) = size;
    let mut top = anchor.bottom() + GAP;
    if top + menu_height > viewport.1 - PAD {
        top = (anchor.y - menu_height - GAP).max(PAD);
    }
    let left = anchor.x.min(viewport.0 - menu_width - PAD).max(PAD);
    (top, left)
}

// ---------------------------------------------------------------------------
// 构造器
// ---------------------------------------------------------------------------

/// 轻提示种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    /// 成功（默认）
    Success,
    /// 信息
    Info,
    /// 警告
    Warn,
    /// 危险
    Danger,
}

impl ToastKind {
    /// 全部种类。
    pub const ALL: [Self; 4] = [Self::Success, Self::Info, Self::Warn, Self::Danger];

    /// 修饰类名。
    pub(crate) fn class(self) -> &'static str {
        match self {
            Self::Success => "f-toast--success",
            Self::Info => "f-toast--info",
            Self::Warn => "f-toast--warn",
            Self::Danger => "f-toast--danger",
        }
    }
}

/// 轻提示容器：`<div class="f-toast-wrap" role="status" aria-live="polite" aria-atomic="false">`。
pub fn toast_wrap() -> Element {
    Element::new("div")
        .class("f-toast-wrap")
        .attr("role", "status")
        .attr("aria-live", "polite")
        .attr("aria-atomic", "false")
}

/// 一条轻提示：`<div class="f-toast f-toast--success"><span class="f-toast__dot"></span><span>已保存</span></div>`。
pub fn toast(message: &str, kind: ToastKind) -> Element {
    Element::new("div")
        .class("f-toast")
        .class(kind.class())
        .child(Element::new("span").class("f-toast__dot"))
        .child(Element::new("span").text(message))
}

/// 提示框外壳：`<div class="f-tooltip" role="tooltip">`。
pub fn tooltip_shell() -> Element {
    Element::new("div").class("f-tooltip").attr("role", "tooltip")
}

/// 提示框：`<div class="f-tooltip" role="tooltip">文字</div>`。
pub fn tooltip(text: &str) -> Element {
    tooltip_shell().text(text)
}

/// 提示框头部：`<div class="f-tooltip__header">…</div>`（加粗 + 下边框）。
pub fn tooltip_header(text: &str) -> Element {
    Element::new("div").class("f-tooltip__header").text(text)
}

/// 提示框分节：`<div class="f-tooltip__section">…</div>`。
pub fn tooltip_section() -> Element {
    Element::new("div").class("f-tooltip__section")
}

/// 提示框分节标题：`<div class="f-tooltip__section-title">…</div>`。
pub fn tooltip_section_title(text: &str) -> Element {
    Element::new("div")
        .class("f-tooltip__section-title")
        .text(text)
}

/// 提示框列表：`<ul class="f-tooltip__list">…</ul>`（每项左侧带品牌色圆点）。
pub fn tooltip_list() -> Element {
    Element::new("ul").class("f-tooltip__list")
}

/// 菜单项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuItem {
    /// 一个可点的条目
    Item {
        /// 文案
        label: String,
        /// 危险样式（`is-danger`）
        danger: bool,
    },
    /// 分隔线
    Separator,
}

impl MenuItem {
    /// 普通条目。
    pub fn item(label: &str) -> Self {
        Self::Item {
            label: label.to_string(),
            danger: false,
        }
    }

    /// 危险条目。
    pub fn danger(label: &str) -> Self {
        Self::Item {
            label: label.to_string(),
            danger: true,
        }
    }

    /// 分隔线。
    pub fn separator() -> Self {
        Self::Separator
    }
}

/// 菜单容器：`<div class="f-menu" role="menu">`。
pub fn menu() -> Element {
    Element::new("div").class("f-menu").attr("role", "menu")
}

/// 菜单条目：`<button type="button" class="f-menu__item" role="menuitem">编辑</button>`。
pub fn menu_item(label: &str, danger: bool) -> Element {
    Element::new("button")
        .attr("type", "button")
        .class("f-menu__item")
        .when(danger, |element| element.class("is-danger"))
        .attr("role", "menuitem")
        .text(label)
}

/// 菜单分隔线：`<div class="f-menu__sep"></div>`。
pub fn menu_sep() -> Element {
    Element::new("div").class("f-menu__sep")
}

/// 模态尺寸。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalSize {
    /// 小
    Sm,
    /// 中（默认，不加修饰类）
    Md,
    /// 大
    Lg,
}

impl ModalSize {
    /// 全部尺寸。
    pub const ALL: [Self; 3] = [Self::Sm, Self::Md, Self::Lg];

    /// 修饰类名（`md` 不加）。
    pub(crate) fn class(self) -> Option<&'static str> {
        match self {
            Self::Sm => Some("f-modal--sm"),
            Self::Md => None,
            Self::Lg => Some("f-modal--lg"),
        }
    }
}

/// 遮罩：`<div class="f-modal-mask">`。
pub fn modal_mask() -> Element {
    Element::new("div").class("f-modal-mask")
}

/// 对话框：`<div class="f-modal" role="dialog" aria-modal="true">`。
pub fn modal_box(size: ModalSize, title_id: &str) -> Element {
    let mut element = Element::new("div")
        .class("f-modal")
        .attr("role", "dialog")
        .attr("aria-modal", "true")
        .attr("aria-labelledby", title_id);
    if let Some(class) = size.class() {
        element = element.class(class);
    }
    element
}

/// 对话框头部：标题 + 关闭键。
pub fn modal_head(title: &str, title_id: &str) -> Element {
    Element::new("div")
        .class("f-modal__head")
        .child(
            Element::new("h3")
                .class("f-modal__title")
                .id(title_id)
                .text(title),
        )
        .child(
            Element::new("button")
                .class("f-btn")
                .class("f-btn--icon")
                .class("f-btn--sm")
                .class("f-btn--ghost")
                .attr("type", "button")
                .attr("aria-label", "关闭")
                .text("✕"),
        )
}

/// 对话框正文：`<div class="f-modal__body">`。
pub fn modal_body() -> Element {
    Element::new("div").class("f-modal__body")
}

/// 对话框底部：取消 + 确认。
pub fn modal_foot(cancel: &str, confirm: &str, danger: bool) -> Element {
    Element::new("div")
        .class("f-modal__foot")
        .child(
            Element::new("button")
                .class("f-btn")
                .attr("type", "button")
                .text(cancel),
        )
        .child(
            Element::new("button")
                .class("f-btn")
                .class(if danger {
                    "f-btn--danger"
                } else {
                    "f-btn--primary"
                })
                .attr("type", "button")
                .text(confirm),
        )
}

// ---------------------------------------------------------------------------
// 轻提示栈
// ---------------------------------------------------------------------------

/// 一条轻提示的计时状态。
#[derive(Debug, Clone, Copy)]
struct ToastEntry {
    node: NodeId,
    /// 到期时间（悬停暂停时为 `None`）
    expires_at: Option<f64>,
    /// 退场结束时间（开始退场后才有）
    remove_at: Option<f64>,
}

/// 轻提示栈：最多 4 条、悬停暂停、点击关闭、退场 220ms。
#[derive(Debug, Default)]
pub struct ToastStack {
    wrap: Option<NodeId>,
    entries: Vec<ToastEntry>,
}

impl ToastStack {
    /// 空栈。
    pub fn new() -> Self {
        Self::default()
    }

    /// 最多同时存活的条数。
    pub const MAX_TOASTS: usize = 4;
    /// 鼠标移出后继续计时的时长。
    pub const RESUME_MS: f64 = 1200.0;
    /// 退场动画时长（`is-out` 到移除）。
    pub const OUT_MS: f64 = 220.0;

    /// 容器节点（还没有就是 `None`）。
    pub fn wrap(&self) -> Option<NodeId> {
        self.wrap
    }

    /// 存活的条数（不含正在退场的）。
    pub fn alive(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.remove_at.is_none())
            .count()
    }

    /// 栈里是否包含这个节点。
    pub fn contains(&self, node: NodeId) -> bool {
        self.entries.iter().any(|entry| entry.node == node)
    }

    /// 等价 `ensureToastWrap`：容器不在就挂到 `host` 末尾。返回容器节点。
    pub fn ensure(&mut self, tree: &mut Tree, host: NodeId) -> NodeId {
        if let Some(wrap) = self.wrap {
            if tree.parent(wrap).is_some() {
                return wrap;
            }
        }
        let existing = {
            let mut found = None;
            tree.walk(|id| {
                if found.is_none() && tree.is_element(id) && tree.has_class(id, "f-toast-wrap") {
                    found = Some(id);
                }
            });
            found
        };
        let wrap = match existing {
            Some(id) => id,
            None => {
                let id = toast_wrap().build_detached(tree);
                tree.append(host, id);
                id
            }
        };
        self.wrap = Some(wrap);
        wrap
    }

    /// 弹一条轻提示；超出 4 条先收掉最早的。返回新节点。
    pub fn push(
        &mut self,
        tree: &mut Tree,
        host: NodeId,
        message: &str,
        kind: ToastKind,
        ms: f64,
        now: f64,
    ) -> NodeId {
        let wrap = self.ensure(tree, host);
        if self.alive() >= Self::MAX_TOASTS {
            if let Some(oldest) = self
                .entries
                .iter()
                .find(|entry| entry.remove_at.is_none())
                .map(|entry| entry.node)
            {
                self.dismiss(tree, oldest, now);
            }
        }
        let node = toast(message, kind).build_detached(tree);
        tree.append(wrap, node);
        self.entries.push(ToastEntry {
            node,
            expires_at: Some(now + ms),
            remove_at: None,
        });
        node
    }

    /// 开始退场（加 `is-out`，220ms 后移除）。返回是否真的开始了。
    pub fn dismiss(&mut self, tree: &mut Tree, node: NodeId, now: f64) -> bool {
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.node == node) else {
            return false;
        };
        if entry.remove_at.is_some() {
            return false;
        }
        entry.remove_at = Some(now + Self::OUT_MS);
        entry.expires_at = None;
        tree.class(node, "is-out");
        true
    }

    /// 悬停进入（暂停）或移出（1200ms 后继续）。
    pub fn on_hover(&mut self, node: NodeId, entering: bool, now: f64) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.node == node) {
            if entry.remove_at.is_some() {
                return;
            }
            entry.expires_at = if entering {
                None
            } else {
                Some(now + Self::RESUME_MS)
            };
        }
    }

    /// 点击关闭。
    pub fn on_click(&mut self, tree: &mut Tree, node: NodeId, now: f64) -> bool {
        self.dismiss(tree, node, now)
    }

    /// 每帧调用：到期的开始退场，退场结束的移除。返回是否改了树。
    pub fn tick(&mut self, tree: &mut Tree, now: f64) -> bool {
        let mut changed = false;
        for entry in &mut self.entries {
            if entry.remove_at.is_none()
                && entry.expires_at.is_some_and(|at| at <= now)
            {
                entry.remove_at = Some(now + Self::OUT_MS);
                entry.expires_at = None;
                tree.class(entry.node, "is-out");
                changed = true;
            }
        }
        let expired: Vec<NodeId> = self
            .entries
            .iter()
            .filter(|entry| entry.remove_at.is_some_and(|at| at <= now))
            .map(|entry| entry.node)
            .collect();
        for node in expired {
            if let Some(wrap) = self.wrap {
                tree.remove_child(wrap, node);
            }
            self.entries.retain(|entry| entry.node != node);
            changed = true;
        }
        changed
    }
}

// ---------------------------------------------------------------------------
// 提示框
// ---------------------------------------------------------------------------

/// 提示框控制器：悬停延迟 120ms、聚焦立即显示、Esc / 失焦 / 滚动 / 缩放隐藏。
#[derive(Debug, Default)]
pub struct Tooltip {
    node: Option<NodeId>,
    target: Option<NodeId>,
    pending: Option<(NodeId, f64)>,
}

impl Tooltip {
    /// 悬停到出现的延迟。
    pub const DELAY_MS: f64 = 120.0;

    /// 当前提示框节点。
    pub fn node(&self) -> Option<NodeId> {
        self.node
    }

    /// 当前提示的目标。
    pub fn target(&self) -> Option<NodeId> {
        self.target
    }

    /// 读目标的提示文案：`data-tip-html` 优先（富文本），否则 `data-tip` 纯文本。
    fn content(tree: &Tree, target: NodeId) -> Option<TooltipContent> {
        if let Some(html) = tree.attr(target, "data-tip-html") {
            if !html.is_empty() {
                return Some(TooltipContent::Html(html.to_string()));
            }
        }
        let text = tree.attr(target, "data-tip")?;
        if text.is_empty() {
            return None;
        }
        Some(TooltipContent::Text(text.to_string()))
    }

    /// 鼠标进入：120ms 后显示。返回是否排了一个待显示的提示。
    pub fn on_pointer_over(&mut self, tree: &Tree, target: NodeId, now: f64) -> bool {
        if self.target == Some(target) || Self::content(tree, target).is_none() {
            return false;
        }
        self.pending = Some((target, now + Self::DELAY_MS));
        true
    }

    /// 鼠标移出：取消待显示并隐藏。返回是否改了树。
    pub fn on_pointer_out(&mut self, tree: &mut Tree) -> bool {
        let had_pending = self.pending.take().is_some();
        had_pending | self.hide(tree)
    }

    /// 聚焦：立即显示。返回是否改了树。
    pub fn on_focus(&mut self, tree: &mut Tree, host: NodeId, target: NodeId) -> bool {
        self.pending = None;
        self.show(tree, host, target)
    }

    /// 失焦：隐藏。
    pub fn on_blur(&mut self, tree: &mut Tree) -> bool {
        self.hide(tree)
    }

    /// 滚动 / 缩放：隐藏。
    pub fn on_scroll(&mut self, tree: &mut Tree) -> bool {
        self.hide(tree)
    }

    /// 键盘：Esc 隐藏。返回是否处理了。
    pub fn on_key(&mut self, tree: &mut Tree, key: Key) -> bool {
        if key == Key::Escape {
            return self.hide(tree);
        }
        false
    }

    /// 每帧调用：到点把待显示的提示显示出来。返回是否改了树。
    pub fn tick(&mut self, tree: &mut Tree, host: NodeId, now: f64) -> bool {
        let Some((target, at)) = self.pending else {
            return false;
        };
        if at > now {
            return false;
        }
        self.pending = None;
        self.show(tree, host, target)
    }

    /// 立即显示某个目标的提示。返回是否改了树。
    pub fn show(&mut self, tree: &mut Tree, host: NodeId, target: NodeId) -> bool {
        let Some(content) = Self::content(tree, target) else {
            return false;
        };
        self.hide(tree);
        let node = match content {
            TooltipContent::Text(text) => tooltip(&text).build_detached(tree),
            TooltipContent::Html(html) => {
                let node = tooltip_shell().build_detached(tree);
                let parsed = folio_html::parse(&html);
                graft_body(tree, &parsed, node);
                node
            }
        };
        tree.append(host, node);
        self.node = Some(node);
        self.target = Some(target);
        true
    }

    /// 隐藏。返回是否改了树。
    pub fn hide(&mut self, tree: &mut Tree) -> bool {
        let Some(node) = self.node.take() else {
            return false;
        };
        if let Some(parent) = tree.parent(node) {
            tree.remove_child(parent, node);
        }
        self.target = None;
        true
    }

    /// 按 [`place_tooltip`] 写 `top` / `left`（布局出来之后调用）。
    pub fn position(
        &mut self,
        tree: &mut Tree,
        anchor: Rect,
        size: (f32, f32),
        viewport: (f32, f32),
    ) -> bool {
        let Some(node) = self.node else {
            return false;
        };
        let (top, left) = place_tooltip(anchor, size, viewport);
        tree.set_inline_property(node, "top", &format!("{top}px"));
        tree.set_inline_property(node, "left", &format!("{left}px"));
        true
    }
}

enum TooltipContent {
    Text(String),
    Html(String),
}

/// 把解析出来的文档里 `body` 的内容搬进 `dst` 的 `dst_parent` 下。
fn graft_body(dst: &mut Tree, src: &Tree, dst_parent: NodeId) {
    let mut body = None;
    src.walk(|id| {
        if body.is_none() && src.is_element(id) && src.node(id).tag.eq_ignore_ascii_case("body") {
            body = Some(id);
        }
    });
    let container = body.or_else(|| src.root());
    if let Some(container) = container {
        graft(dst, src, container, dst_parent);
    }
}

/// 把 `src` 树里 `src_node` 的子树搬进 `dst` 的 `dst_parent` 下。
fn graft(dst: &mut Tree, src: &Tree, src_node: NodeId, dst_parent: NodeId) {
    for &child in src.children(src_node) {
        if src.is_element(child) {
            let node = dst.element(&src.node(child).tag);
            for class in &src.node(child).classes {
                dst.class(node, class);
            }
            for (name, value) in &src.node(child).attrs {
                dst.set_attr(node, name, value);
            }
            dst.append(dst_parent, node);
            graft(dst, src, child, node);
        } else {
            let node = dst.text(&src.node(child).text);
            dst.append(dst_parent, node);
        }
    }
}

// ---------------------------------------------------------------------------
// 下拉菜单
// ---------------------------------------------------------------------------

/// 下拉菜单控制器：同一时间只有一个打开的菜单。
#[derive(Debug, Default)]
pub struct Menu {
    node: Option<NodeId>,
    anchor: Option<NodeId>,
    items: Vec<NodeId>,
}

impl Menu {
    /// 当前菜单节点。
    pub fn node(&self) -> Option<NodeId> {
        self.node
    }

    /// 是否打开着。
    pub fn is_open(&self) -> bool {
        self.node.is_some()
    }

    /// 菜单里的条目节点（按文档顺序）。
    pub fn items(&self) -> &[NodeId] {
        &self.items
    }

    /// 打开菜单并聚焦第一项；已有菜单先关掉。返回新菜单节点。
    pub fn open(
        &mut self,
        tree: &mut Tree,
        host: NodeId,
        anchor: NodeId,
        items: &[MenuItem],
        session: &mut Session,
    ) -> NodeId {
        self.close(tree, session, false);
        let node = menu().build_detached(tree);
        let mut item_nodes = Vec::new();
        for item in items {
            let child = match item {
                MenuItem::Separator => menu_sep().build_detached(tree),
                MenuItem::Item { label, danger } => {
                    let id = menu_item(label, *danger).build_detached(tree);
                    item_nodes.push(id);
                    id
                }
            };
            tree.append(node, child);
        }
        tree.append(host, node);
        self.node = Some(node);
        self.anchor = Some(anchor);
        self.items = item_nodes;
        if let Some(&first) = self.items.first() {
            session.set_focus(tree, Some(first));
        }
        node
    }

    /// 关闭菜单；`restore_focus` 时把焦点还给锚点。返回是否真的关了。
    pub fn close(&mut self, tree: &mut Tree, session: &mut Session, restore_focus: bool) -> bool {
        let Some(node) = self.node.take() else {
            return false;
        };
        if let Some(parent) = tree.parent(node) {
            tree.remove_child(parent, node);
        }
        let anchor = self.anchor.take();
        self.items.clear();
        if restore_focus {
            if let Some(anchor) = anchor {
                session.set_focus(tree, Some(anchor));
            }
        }
        true
    }

    /// 按 [`place_menu`] 写 `top` / `left`（布局出来之后调用）。
    pub fn position(
        &mut self,
        tree: &mut Tree,
        anchor: Rect,
        size: (f32, f32),
        viewport: (f32, f32),
    ) -> bool {
        let Some(node) = self.node else {
            return false;
        };
        let (top, left) = place_menu(anchor, size, viewport);
        tree.set_inline_property(node, "top", &format!("{top}px"));
        tree.set_inline_property(node, "left", &format!("{left}px"));
        true
    }

    /// 键盘：上下方向键循环移动焦点，Esc 关闭并把焦点还给锚点。返回是否处理了。
    pub fn on_key(&mut self, tree: &mut Tree, key: Key, session: &mut Session) -> bool {
        if self.node.is_none() {
            return false;
        }
        match key {
            Key::ArrowDown | Key::ArrowUp => {
                if self.items.is_empty() {
                    return false;
                }
                let current = self
                    .items
                    .iter()
                    .position(|&item| session.focus() == Some(item))
                    .unwrap_or(0);
                let next = if key == Key::ArrowDown {
                    (current + 1) % self.items.len()
                } else {
                    (current + self.items.len() - 1) % self.items.len()
                };
                session.set_focus(tree, Some(self.items[next]));
                true
            }
            Key::Escape => {
                self.close(tree, session, true);
                true
            }
            _ => false,
        }
    }

    /// 鼠标按下：点在菜单外面就关闭。返回是否关了。
    pub fn on_pointer_down(&mut self, tree: &mut Tree, hit: Option<NodeId>, session: &mut Session) -> bool {
        let Some(node) = self.node else {
            return false;
        };
        let inside = hit.is_some_and(|hit| hit == node || is_descendant(tree, hit, node));
        if inside {
            return false;
        }
        self.close(tree, session, false)
    }
}

fn is_descendant(tree: &Tree, mut node: NodeId, ancestor: NodeId) -> bool {
    while let Some(parent) = tree.parent(node) {
        if parent == ancestor {
            return true;
        }
        node = parent;
    }
    false
}

// ---------------------------------------------------------------------------
// 模态
// ---------------------------------------------------------------------------

/// 模态配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModalOptions {
    /// 标题
    pub title: String,
    /// 取消键文案
    pub cancel_text: String,
    /// 确认键文案
    pub confirm_text: String,
    /// 尺寸
    pub size: ModalSize,
    /// 确认键用危险样式
    pub danger: bool,
    /// 点遮罩 / Esc 是否可关
    pub dismissible: bool,
}

impl Default for ModalOptions {
    fn default() -> Self {
        Self {
            title: String::new(),
            cancel_text: "取消".to_string(),
            confirm_text: "确定".to_string(),
            size: ModalSize::Md,
            danger: false,
            dismissible: true,
        }
    }
}

/// 一个打开着的模态。
#[derive(Debug, Clone, Copy)]
pub struct Modal {
    mask: NodeId,
    dialog: NodeId,
    confirm: NodeId,
    opener: Option<NodeId>,
    dismissible: bool,
}

impl Modal {
    /// 遮罩节点。
    pub fn mask(&self) -> NodeId {
        self.mask
    }

    /// 对话框节点。
    pub fn dialog(&self) -> NodeId {
        self.dialog
    }

    /// 确认键节点。
    pub fn confirm(&self) -> NodeId {
        self.confirm
    }

    /// 是否可被 Esc / 点遮罩关掉。
    pub fn dismissible(&self) -> bool {
        self.dismissible
    }
}

/// 模态栈：维护 `openModals` 计数与宿主滚动锁。
#[derive(Debug, Default)]
pub struct ModalStack {
    modals: Vec<Modal>,
    /// 锁滚动前宿主内联的 `overflow` 声明（`None` 表示原本没有）
    previous_overflow: Option<folio_css::Declaration>,
    locked_host: Option<NodeId>,
}

impl ModalStack {
    /// 栈里的模态数。
    pub fn len(&self) -> usize {
        self.modals.len()
    }

    /// 栈是否为空。
    pub fn is_empty(&self) -> bool {
        self.modals.is_empty()
    }

    /// 宿主滚动是否被锁着。
    pub fn scroll_locked(&self) -> bool {
        self.locked_host.is_some()
    }

    /// 栈顶模态。
    pub fn top(&self) -> Option<&Modal> {
        self.modals.last()
    }

    /// 打开一个模态：建遮罩 + 对话框、锁滚动、初始焦点给第一个可聚焦控件（没有就给确认键）。
    pub fn open(
        &mut self,
        tree: &mut Tree,
        host: NodeId,
        options: &ModalOptions,
        body: Option<Element>,
        styled: &[StyledNode],
        session: &mut Session,
    ) -> NodeId {
        let title_id = format!("f-modal-title-{}", self.modals.len() + 1);
        let mask = modal_mask().build_detached(tree);
        let dialog = modal_box(options.size, &title_id).build_detached(tree);
        let head = modal_head(&options.title, &title_id).build_detached(tree);
        let body_node = body.unwrap_or_else(modal_body).build_detached(tree);
        let foot = modal_foot(&options.cancel_text, &options.confirm_text, options.danger)
            .build_detached(tree);
        tree.append(dialog, head);
        tree.append(dialog, body_node);
        tree.append(dialog, foot);
        tree.append(mask, dialog);
        tree.append(host, mask);

        let buttons: Vec<NodeId> = tree
            .children(foot)
            .iter()
            .copied()
            .filter(|&child| tree.is_element(child) && tree.node(child).tag == "button")
            .collect();
        let confirm = buttons.get(1).copied().unwrap_or(foot);

        if self.locked_host.is_none() {
            self.previous_overflow = tree
                .node(host)
                .inline_style
                .iter()
                .find(|declaration| declaration.property.eq_ignore_ascii_case("overflow"))
                .cloned();
            self.locked_host = Some(host);
            tree.set_inline_property(host, "overflow", "hidden");
        }

        let opener = session.focus();
        let modal = Modal {
            mask,
            dialog,
            confirm,
            opener,
            dismissible: options.dismissible,
        };
        self.modals.push(modal);

        let focusables = focusable_descendants(tree, styled, dialog);
        let initial = focusables.first().copied().unwrap_or(confirm);
        session.set_focus(tree, Some(initial));
        mask
    }

    /// 关掉栈顶模态；最后一个关掉时解开滚动锁，焦点还给触发者。
    pub fn close_top(&mut self, tree: &mut Tree, session: &mut Session) -> bool {
        let Some(modal) = self.modals.pop() else {
            return false;
        };
        if let Some(parent) = tree.parent(modal.mask) {
            tree.remove_child(parent, modal.mask);
        }
        if self.modals.is_empty() {
            if let Some(host) = self.locked_host.take() {
                match self.previous_overflow.take() {
                    Some(previous) => {
                        let inline = &mut tree.node_mut(host).inline_style;
                        match inline
                            .iter()
                            .position(|declaration| {
                                declaration.property.eq_ignore_ascii_case("overflow")
                            })
                        {
                            Some(index) => inline[index] = previous,
                            None => inline.push(previous),
                        }
                    }
                    None => {
                        tree.remove_inline_property(host, "overflow");
                    }
                }
            }
        }
        if let Some(opener) = modal.opener {
            session.set_focus(tree, Some(opener));
        }
        true
    }

    /// 键盘：Esc 关掉可关的栈顶模态；Tab 把焦点圈在对话框里。返回是否处理了。
    pub fn on_key(
        &mut self,
        tree: &mut Tree,
        styled: &[StyledNode],
        key: Key,
        shift: bool,
        session: &mut Session,
    ) -> bool {
        let Some(modal) = self.modals.last().copied() else {
            return false;
        };
        match key {
            Key::Escape => {
                if !modal.dismissible {
                    return false;
                }
                self.close_top(tree, session);
                true
            }
            Key::Tab => {
                let items = focusable_descendants(tree, styled, modal.dialog);
                if items.is_empty() {
                    return false;
                }
                let first = items[0];
                let last = items[items.len() - 1];
                let focus = session.focus();
                if shift && focus == Some(first) {
                    session.set_focus(tree, Some(last));
                    true
                } else if !shift && focus == Some(last) {
                    session.set_focus(tree, Some(first));
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    /// 鼠标按下在遮罩上（且不是点在对话框里）：可关就关掉。返回是否关了。
    pub fn on_mask_pointer_down(
        &mut self,
        tree: &mut Tree,
        hit: Option<NodeId>,
        session: &mut Session,
    ) -> bool {
        let Some(modal) = self.modals.last().copied() else {
            return false;
        };
        if !modal.dismissible || hit != Some(modal.mask) {
            return false;
        }
        self.close_top(tree, session)
    }

    /// 确认键的加载态（`is-loading` + `disabled`）。
    pub fn set_confirm_loading(&mut self, tree: &mut Tree, loading: bool) {
        let Some(modal) = self.modals.last().copied() else {
            return;
        };
        if loading {
            tree.class(modal.confirm, "is-loading");
            tree.set_attr(modal.confirm, "disabled", "");
        } else {
            tree.remove_class(modal.confirm, "is-loading");
            tree.remove_attr(modal.confirm, "disabled");
        }
    }
}

/// 对话框里按文档顺序的可聚焦控件。
fn focusable_descendants(tree: &Tree, styled: &[StyledNode], root: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack: Vec<NodeId> = tree.children(root).iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        if !tree.is_element(id) {
            continue;
        }
        if is_focusable(tree, styled, id) {
            out.push(id);
        }
        for &child in tree.children(id).iter().rev() {
            stack.push(child);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_style::ComputedStyle;

    fn styled_node() -> StyledNode {
        StyledNode {
            style: ComputedStyle::default(),
            before: None,
            after: None,
            placeholder: None,
            swatch_wrapper: None,
            swatch: None,
        }
    }

    fn scene() -> (Tree, NodeId, NodeId) {
        let mut tree = Tree::new();
        let root = tree.element("div");
        let anchor = tree.element("button");
        tree.set_attr(anchor, "data-tip", "刷新");
        tree.append(root, anchor);
        tree.set_root(root);
        (tree, root, anchor)
    }

    #[test]
    fn tooltip_position_flips_and_clamps() {
        let viewport = (800.0, 600.0);
        // 默认在下方
        let (top, left) = place_tooltip(
            Rect {
                x: 100.0,
                y: 100.0,
                width: 40.0,
                height: 20.0,
            },
            (80.0, 30.0),
            viewport,
        );
        assert_eq!(top, 128.0);
        assert_eq!(left, 80.0);

        // 下方放不下 → 翻到上方
        let (top, _) = place_tooltip(
            Rect {
                x: 100.0,
                y: 570.0,
                width: 40.0,
                height: 20.0,
            },
            (80.0, 30.0),
            viewport,
        );
        assert_eq!(top, 570.0 - 30.0 - 8.0);

        // 贴右边 → 夹在视口内
        let (_, left) = place_tooltip(
            Rect {
                x: 780.0,
                y: 100.0,
                width: 40.0,
                height: 20.0,
            },
            (80.0, 30.0),
            viewport,
        );
        assert_eq!(left, 800.0 - 80.0 - 8.0);

        // 贴左边 → 不小于 8
        let (_, left) = place_tooltip(
            Rect {
                x: 0.0,
                y: 100.0,
                width: 10.0,
                height: 20.0,
            },
            (80.0, 30.0),
            viewport,
        );
        assert_eq!(left, 8.0);
    }

    #[test]
    fn menu_position_flips_up_and_clamps_left() {
        let viewport = (800.0, 600.0);
        let anchor = Rect {
            x: 200.0,
            y: 100.0,
            width: 80.0,
            height: 30.0,
        };
        let (top, left) = place_menu(anchor, (160.0, 120.0), viewport);
        assert_eq!(top, 136.0);
        assert_eq!(left, 200.0);

        // 下方放不下 → 翻上去
        let low = Rect {
            y: 560.0,
            ..anchor
        };
        let (top, _) = place_menu(low, (160.0, 120.0), viewport);
        assert_eq!(top, 560.0 - 120.0 - 6.0);

        // 右侧放不下 → 左移并夹到 ≥ 8
        let right = Rect {
            x: 760.0,
            ..anchor
        };
        let (_, left) = place_menu(right, (160.0, 120.0), viewport);
        assert_eq!(left, 800.0 - 160.0 - 8.0);
    }

    #[test]
    fn toast_stack_caps_at_four_and_dismisses_the_oldest() {
        let (mut tree, root, _) = scene();
        let mut stack = ToastStack::new();
        let mut nodes = Vec::new();
        for index in 0..5 {
            nodes.push(stack.push(
                &mut tree,
                root,
                &format!("第 {index} 条"),
                ToastKind::Success,
                2400.0,
                0.0,
            ));
        }
        assert_eq!(stack.alive(), 4);
        // 最早的已经进入退场
        assert!(tree.has_class(nodes[0], "is-out"));

        // 退场 220ms 后移除
        assert!(!stack.tick(&mut tree, 219.0), "退场还没结束");
        assert!(stack.contains(nodes[0]));
        assert!(stack.tick(&mut tree, 220.0));
        assert!(!stack.contains(nodes[0]));
        assert_eq!(tree.parent(nodes[0]), None);
    }

    #[test]
    fn toast_hover_pauses_and_resumes_after_1200ms() {
        let (mut tree, root, _) = scene();
        let mut stack = ToastStack::new();
        let node = stack.push(&mut tree, root, "已保存", ToastKind::Success, 1000.0, 0.0);

        stack.on_hover(node, true, 100.0);
        assert!(!stack.tick(&mut tree, 5000.0), "悬停时不计时");
        assert!(!tree.has_class(node, "is-out"));

        stack.on_hover(node, false, 5000.0);
        assert!(!stack.tick(&mut tree, 6199.0));
        assert!(stack.tick(&mut tree, 6200.0));
        assert!(tree.has_class(node, "is-out"));
    }

    #[test]
    fn toast_click_dismisses() {
        let (mut tree, root, _) = scene();
        let mut stack = ToastStack::new();
        let node = stack.push(&mut tree, root, "点我关闭", ToastKind::Info, 2400.0, 0.0);
        assert!(stack.on_click(&mut tree, node, 10.0));
        assert!(!stack.on_click(&mut tree, node, 20.0), "已经在退场");
    }

    #[test]
    fn tooltip_delays_hover_and_shows_immediately_on_focus() {
        let (mut tree, root, anchor) = scene();
        let mut tip = Tooltip::default();

        assert!(tip.on_pointer_over(&tree, anchor, 0.0));
        assert!(!tip.tick(&mut tree, root, 119.0));
        assert!(tip.node().is_none());
        assert!(tip.tick(&mut tree, root, 120.0));
        let node = tip.node().expect("已显示");
        assert_eq!(tree.node(tree.children(node)[0]).text, "刷新");
        assert!(tree.has_class(node, "f-tooltip"));
        assert_eq!(tree.attr(node, "role"), Some("tooltip"));

        // 移出隐藏
        assert!(tip.on_pointer_out(&mut tree));
        assert!(tip.node().is_none());

        // 聚焦立即显示
        assert!(tip.on_focus(&mut tree, root, anchor));
        assert!(tip.node().is_some());
        // Esc 隐藏
        assert!(tip.on_key(&mut tree, Key::Escape));
        assert!(tip.node().is_none());
    }

    #[test]
    fn tooltip_renders_html_content() {
        let (mut tree, root, anchor) = scene();
        tree.set_attr(anchor, "data-tip-html", "<b>HTML 提示</b>");
        let mut tip = Tooltip::default();
        assert!(tip.show(&mut tree, root, anchor));
        let node = tip.node().expect("已显示");
        let child = tree.children(node)[0];
        assert_eq!(tree.node(child).tag, "b");
        assert_eq!(tree.node(tree.children(child)[0]).text, "HTML 提示");
    }

    #[test]
    fn tooltip_writes_top_and_left() {
        let (mut tree, root, anchor) = scene();
        let mut tip = Tooltip::default();
        tip.show(&mut tree, root, anchor);
        assert!(tip.position(
            &mut tree,
            Rect {
                x: 100.0,
                y: 100.0,
                width: 40.0,
                height: 20.0,
            },
            (80.0, 30.0),
            (800.0, 600.0)
        ));
        let node = tip.node().expect("已显示");
        let props: Vec<&str> = tree
            .node(node)
            .inline_style
            .iter()
            .map(|declaration| declaration.property.as_str())
            .collect();
        assert!(props.contains(&"top"));
        assert!(props.contains(&"left"));
    }

    #[test]
    fn menu_focuses_first_item_and_wraps_with_arrows() {
        let (mut tree, root, anchor) = scene();
        let mut session = Session::new();
        let mut menu = Menu::default();
        let items = [MenuItem::item("编辑"), MenuItem::separator(), MenuItem::danger("删除")];
        let node = menu.open(&mut tree, root, anchor, &items, &mut session);
        assert_eq!(menu.items().len(), 2);
        assert_eq!(session.focus(), Some(menu.items()[0]));
        assert!(tree.has_class(menu.items()[1], "is-danger"));
        assert_eq!(tree.children(node).len(), 3);

        assert!(menu.on_key(&mut tree, Key::ArrowDown, &mut session));
        assert_eq!(session.focus(), Some(menu.items()[1]));
        assert!(menu.on_key(&mut tree, Key::ArrowDown, &mut session));
        assert_eq!(session.focus(), Some(menu.items()[0]), "循环");
        assert!(menu.on_key(&mut tree, Key::ArrowUp, &mut session));
        assert_eq!(session.focus(), Some(menu.items()[1]), "循环");
    }

    #[test]
    fn menu_escape_restores_focus_and_outside_click_closes() {
        let (mut tree, root, anchor) = scene();
        let mut session = Session::new();
        session.set_focus(&mut tree, Some(anchor));
        let mut menu = Menu::default();
        let node = menu.open(&mut tree, root, anchor, &[MenuItem::item("编辑")], &mut session);

        // 点菜单里面不关
        assert!(!menu.on_pointer_down(&mut tree, Some(menu.items()[0]), &mut session));
        // 点外面关掉
        assert!(menu.on_pointer_down(&mut tree, Some(root), &mut session));
        assert!(!menu.is_open());
        assert_eq!(tree.parent(node), None);

        // Esc 关闭并把焦点还给锚点
        menu.open(&mut tree, root, anchor, &[MenuItem::item("编辑")], &mut session);
        assert!(menu.on_key(&mut tree, Key::Escape, &mut session));
        assert!(!menu.is_open());
        assert_eq!(session.focus(), Some(anchor));
    }

    #[test]
    fn modal_traps_focus_and_restores_it_on_close() {
        let (mut tree, root, anchor) = scene();
        let styled = vec![styled_node(); tree.len()];
        let mut session = Session::new();
        session.set_focus(&mut tree, Some(anchor));
        let mut stack = ModalStack::default();
        let options = ModalOptions {
            title: "确认删除".to_string(),
            ..ModalOptions::default()
        };
        let mask = stack.open(&mut tree, root, &options, None, &styled, &mut session);
        assert_eq!(stack.len(), 1);
        assert!(stack.scroll_locked());
        assert_eq!(tree.attr(tree.children(mask)[0], "role"), Some("dialog"));
        // 初始焦点是第一个可聚焦控件（关闭键）
        let dialog = stack.top().expect("栈顶").dialog();
        let items = focusable_descendants(&tree, &styled, dialog);
        assert_eq!(items.len(), 3, "关闭键 + 取消 + 确认");
        assert_eq!(session.focus(), Some(items[0]));

        // Tab 在最后一个上绕回第一个
        session.set_focus(&mut tree, Some(items[2]));
        assert!(stack.on_key(&mut tree, &styled, Key::Tab, false, &mut session));
        assert_eq!(session.focus(), Some(items[0]));
        // Shift+Tab 在第一个上绕到最后一个
        assert!(stack.on_key(&mut tree, &styled, Key::Tab, true, &mut session));
        assert_eq!(session.focus(), Some(items[2]));

        // Esc 关闭，焦点还给触发者，滚动锁解开
        assert!(stack.on_key(&mut tree, &styled, Key::Escape, false, &mut session));
        assert!(stack.is_empty());
        assert!(!stack.scroll_locked());
        assert_eq!(session.focus(), Some(anchor));
        assert_eq!(tree.parent(mask), None);
    }

    #[test]
    fn modal_mask_click_closes_only_when_dismissible() {
        let (mut tree, root, _) = scene();
        let styled = vec![styled_node(); tree.len()];
        let mut session = Session::new();
        let mut stack = ModalStack::default();

        let locked = ModalOptions {
            dismissible: false,
            ..ModalOptions::default()
        };
        let mask = stack.open(&mut tree, root, &locked, None, &styled, &mut session);
        assert!(!stack.on_mask_pointer_down(&mut tree, Some(mask), &mut session));
        assert!(!stack.on_key(&mut tree, &styled, Key::Escape, false, &mut session));
        assert_eq!(stack.len(), 1);
        stack.close_top(&mut tree, &mut session);

        let open = ModalOptions::default();
        let mask = stack.open(&mut tree, root, &open, None, &styled, &mut session);
        // 点对话框里面不关
        let dialog = stack.top().expect("栈顶").dialog();
        assert!(!stack.on_mask_pointer_down(&mut tree, Some(dialog), &mut session));
        assert!(stack.on_mask_pointer_down(&mut tree, Some(mask), &mut session));
        assert!(stack.is_empty());
    }

    #[test]
    fn modal_confirm_loading_toggles_class_and_disabled() {
        let (mut tree, root, _) = scene();
        let styled = vec![styled_node(); tree.len()];
        let mut session = Session::new();
        let mut stack = ModalStack::default();
        stack.open(
            &mut tree,
            root,
            &ModalOptions::default(),
            None,
            &styled,
            &mut session,
        );
        let confirm = stack.top().expect("栈顶").confirm();
        stack.set_confirm_loading(&mut tree, true);
        assert!(tree.has_class(confirm, "is-loading"));
        assert_eq!(tree.attr(confirm, "disabled"), Some(""));
        stack.set_confirm_loading(&mut tree, false);
        assert!(!tree.has_class(confirm, "is-loading"));
        assert_eq!(tree.attr(confirm, "disabled"), None);
    }
}
