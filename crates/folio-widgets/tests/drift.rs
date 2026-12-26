//! 防漂移测试：构造器产出的 DOM 必须与原版一致。
//!
//! 1. 产出的每个 class 名都必须在 `reference/folio.css` 的 class 选择器里出现；
//! 2. 产出的每个标签名都必须在 `reference/demo-index.html` 里出现（或在白名单里）；
//! 3. `#shell` / `#workspace` / `#buttons` 三个 section 里本 crate 覆盖的每个组件实例，
//!    构造器产出必须与手写的期望结构（标签 / class / 属性 / 子节点顺序 / 文本）完全一致；
//! 4. 期望结构里的每个元素与文本都必须能在 demo 的 HTML 里原样找到，
//!    防止「手写期望本身抄错」而让第 3 条变成空转；
//! 5. `Element` 自身的行为：class 去重、多次 `text` 生成多个文本节点、`when`、
//!    布尔属性 + 状态、文档顺序。
//!
//! demo 里只做排版的空白文本节点不建模（CSS 会折叠，不产生盒）。

use std::collections::BTreeSet;

use folio_style::{NodeId, Tree};
use folio_widgets::*;

const FOLIO_CSS: &str = include_str!("../../../reference/folio.css");
const DEMO_HTML: &str = include_str!("../../../reference/demo-index.html");

/// 构造器可能产出的全部 class（防「变体映射成空」或「构造器漏登记」）。
const MUST_PRODUCE: &[&str] = &[
    // 骨架
    "f-app",
    "f-dragbar",
    "f-toolbar",
    "f-main",
    "f-list",
    "f-footer",
    // 卡片
    "f-card",
    "f-card--hover",
    "f-card--accent",
    "f-card--enter",
    "is-selected",
    "f-card__main",
    "f-card__title",
    "f-card__name",
    "f-card__meta",
    "f-card__desc",
    "f-card__side",
    // 徽章族
    "f-badge",
    "f-badge--solid",
    "f-badge--success",
    "f-badge--warn",
    "f-badge--danger",
    "f-badge--info",
    "f-badge--brand",
    "f-badge--neutral",
    "f-badge--critical",
    "f-badge--high",
    "f-badge--elevated",
    "f-badge--low",
    "f-badge--verylow",
    "f-badge--warning",
    "f-chip",
    "f-tag",
    "f-tag-pill",
    "f-tag-pill--auto",
    "f-tag-pill--manual",
    "f-tag-pill--brand",
    "f-status",
    "f-status--loading",
    "f-status--success",
    "f-status--error",
    // 按钮
    "f-btn",
    "f-btn--primary",
    "f-btn--danger",
    "f-btn--amber",
    "f-btn--ghost",
    "f-btn--sm",
    "f-btn--lg",
    "f-btn--block",
    "f-btn--icon",
    "is-active",
    "is-loading",
    "is-spinning",
    "is-disabled",
    // 数值
    "f-value",
    "f-value--success",
    "f-value--warn",
    "f-value--danger",
    "f-value--muted",
    "f-unit",
    "f-unit--warn",
    "f-unit--success",
    "f-star",
    // 数值网格
    "f-metrics",
    "f-metrics--stack",
    "f-metric",
    "f-metric__label",
    "f-metric__value",
    "f-metric__tag",
    // 表单
    "f-field",
    "f-label",
    "f-hint",
    "f-input",
    "is-invalid",
    "is-valid",
    "f-select",
    "f-textarea",
    "f-switch",
    "f-switch__track",
    "f-switch-row",
    "f-checkbox",
    "f-checkbox__label",
    "f-checkbox-row",
    "f-radio",
    "f-radio__label",
    "f-search",
    "f-search__icon",
    "f-search__input",
    "f-search__clear",
    "f-segmented",
    "f-tabs",
    "f-tabs__tab",
    // 浮层
    "f-toast-wrap",
    "f-toast",
    "f-toast__dot",
    "f-toast--success",
    "f-toast--info",
    "f-toast--warn",
    "f-toast--danger",
    // `is-out` 不登记：它不是构造器产出的，而是 `ToastStack::dismiss` 退场时加的。
    "f-tooltip",
    "f-menu",
    "f-menu__item",
    "f-menu__sep",
    "is-danger",
    "f-modal-mask",
    "f-modal",
    "f-modal--sm",
    "f-modal--lg",
    "f-modal__head",
    "f-modal__title",
    "f-modal__body",
    "f-modal__foot",
    "is-loading",
    // 表格
    "f-table",
    "f-table--compact",
    "is-num",
    // 折叠分区
    "f-section",
    "is-collapsed",
    "f-section__head",
    "is-non-collapsible",
    "f-section__icon",
    "f-section__icon--usage",
    "f-section__icon--network",
    "f-section__icon--link",
    "f-section__icon--bolt",
    "f-section__icon--config",
    "f-section__icon--ech",
    "f-section__icon--cdn",
    "f-section__icon--convert",
    "f-section__icon--notify",
    "f-section__icon--log",
    "f-section__collapse",
    "f-section__body",
    "f-section__inner",
    // 进度
    "f-progress",
    "f-progress--success",
    "f-progress--info",
    "f-progress--warn",
    "f-progress--danger",
    "f-progress--striped",
    "f-progress--indeterminate",
    "f-progress--seg",
    "f-progress--compact",
    "f-progress__meta",
    "f-progress__label",
    "f-progress__value",
    "f-progress__track",
    "f-progress__fill",
    "f-progress__seg",
    "f-progress__seg--green",
    "f-progress__seg--blue",
    "f-progress__seg--amber",
    "f-progress__seg--violet",
    "f-progress__seg--gray",
    "f-progress__center",
    // 提示块（含兼容旧类名）
    "f-notice",
    "f-notice--info",
    "f-notice--success",
    "f-notice--warn",
    "f-notice--danger",
    "f-notice--brand",
    "f-notice__icon",
    "f-notice__title",
    "f-message",
    "f-message--success",
    "f-message--error",
    "f-callout",
    "f-callout--ok",
    "f-callout--route",
    "f-code",
    "f-alert-box",
    "f-alert-note",
    "f-alert-note__title",
    "f-alert-text",
    // 空态 / 加载
    "f-empty",
    "f-empty__icon",
    "f-empty__title",
    "f-empty__desc",
    "f-empty__actions",
    "f-spinner",
    "f-spinner--sm",
    "f-skeleton",
    "f-skeleton--circle",
    // 外壳
    "f-panel",
    "f-panel--plain",
    "f-page-head",
    "f-page-icon",
    "f-page-title",
    "f-page-sub",
    "f-workspace",
    "f-pane",
    "f-pane--bare",
    "f-pane__head",
    "f-pane__body",
    "f-pane__foot",
    "f-split",
    "f-split__media",
    "f-split__content",
    "f-tile",
    "f-tile--brand",
    "f-tile--gh",
    "f-tile--tg",
    "f-tile--up",
    "f-avatar",
    "f-avatar--sm",
    "f-avatar--lg",
    "f-stat",
    "is-warn",
    "f-amount",
    "f-amount-row",
    "f-detail",
    "f-actions",
    "f-hint-btn",
    "f-copy",
    "f-dot-ver",
    // 弹窗外壳 / 帮助 / 日志 / 二维码
    "f-detail-modal",
    "f-detail-head",
    "f-detail-title",
    "f-detail-source",
    "f-detail-close",
    "f-detail-media",
    "f-detail-grid",
    "f-detail-col",
    "f-detail-card",
    "f-detail-section",
    "f-detail-item",
    "f-detail-label",
    "f-detail-value",
    "f-help",
    "f-help-summary",
    "is-warning",
    "f-help-title",
    "f-help-grid",
    "f-help-card",
    "f-help-list",
    "f-help-example",
    "f-logs",
    "f-logs__line",
    "f-logs__loading",
    "f-logs__footer",
    "f-logs__foot-text",
    "f-logs-modal",
    "f-qr",
    "f-qr__caption",
    // 提示框内部
    "f-tooltip__header",
    "f-tooltip__section",
    "f-tooltip__section-title",
    "f-tooltip__list",
    // 工具类
    "f-body",
    "f-row",
    "f-col",
    "f-grow",
    "f-wrap",
    "f-between",
    "f-form-row",
    "f-muted",
    "f-strong",
    "f-num",
    "f-mono",
    "f-nowrap",
    "f-ellipsis",
    "f-divider",
    "f-scroll-x",
    "f-sr-only",
    "f-focusable",
];

/// 原版 JS 会加、但 `folio.css` 里没有规则的 class（浏览器里同样不产生样式）。
const UNSTYLED_CLASSES: &[&str] = &["f-modal--sm", "f-modal--lg"];

/// 允许但 demo 里没出现的标签（任务给的白名单）。
const TAG_WHITELIST: &[&str] = &[
    "div", "span", "button", "input", "svg", "path", "circle", "a", "p", "h1", "h2", "h3", "h4",
    "h5", "h6", "ul", "li", "section", "header", "main", "footer", "nav", "label", "table",
    "thead", "tbody", "tr", "td", "th", "code", "kbd", "strong", "em", "br", "hr", "img", "form",
    "select", "option", "textarea",
];

// ---------------------------------------------------------------------------
// 事实源扫描
// ---------------------------------------------------------------------------

/// 抽出 CSS 里所有 class 选择器的类名（含伪类、属性选择器组合子里的）。
fn css_class_names(css: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for prelude in selector_preludes(css) {
        let chars: Vec<char> = prelude.chars().collect();
        let mut index = 0;
        while index < chars.len() {
            if chars[index] == '.' && chars.get(index + 1).is_some_and(|c| is_ident_start(*c)) {
                let start = index + 1;
                let mut end = start;
                while chars.get(end).is_some_and(|c| is_ident_char(*c)) {
                    end += 1;
                }
                names.insert(chars[start..end].iter().collect());
                index = end;
            } else {
                index += 1;
            }
        }
    }
    names
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || c == '-' || !c.is_ascii()
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-' || !c.is_ascii()
}

/// 把 CSS 切成每条规则 / at-rule 的前导文本（选择器部分）：
/// 跳过注释与字符串，声明块内容在 `{` / `}` / `;` 处丢弃。
fn selector_preludes(css: &str) -> Vec<String> {
    let mut preludes = Vec::new();
    let mut buf = String::new();
    let mut chars = css.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                while let Some(c) = chars.next() {
                    if c == '*' && chars.peek() == Some(&'/') {
                        chars.next();
                        break;
                    }
                }
                buf.push(' ');
            }
            '"' | '\'' => {
                let quote = c;
                while let Some(c) = chars.next() {
                    if c == '\\' {
                        chars.next();
                    } else if c == quote {
                        break;
                    }
                }
                buf.push('"');
            }
            '{' => preludes.push(std::mem::take(&mut buf)),
            '}' | ';' => buf.clear(),
            _ => buf.push(c),
        }
    }
    preludes
}

/// 抽出 HTML 里出现的所有起始标签名（转小写）。
fn html_tag_names(html: &str) -> BTreeSet<String> {
    let bytes = html.as_bytes();
    let mut names = BTreeSet::new();
    let mut index = 0;
    while index + 1 < bytes.len() {
        if bytes[index] == b'<' && bytes[index + 1].is_ascii_alphabetic() {
            let start = index + 1;
            let mut end = start;
            while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'-') {
                end += 1;
            }
            names.insert(String::from_utf8_lossy(&bytes[start..end]).to_ascii_lowercase());
            index = end;
        } else {
            index += 1;
        }
    }
    names
}

// ---------------------------------------------------------------------------
// DOM 快照与断言
// ---------------------------------------------------------------------------

/// 节点树的结构快照：标签 / class / 属性 / 内联样式属性名 / 子节点 / 文本。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Dom {
    Element {
        tag: String,
        classes: Vec<String>,
        attrs: Vec<(String, String)>,
        style: Vec<String>,
        children: Vec<Dom>,
    },
    Text(String),
}

fn el(tag: &str, classes: &[&str], attrs: &[(&str, &str)], children: Vec<Dom>) -> Dom {
    Dom::Element {
        tag: tag.to_string(),
        classes: classes.iter().map(|class| (*class).to_string()).collect(),
        attrs: attrs
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect(),
        style: Vec::new(),
        children,
    }
}

impl Dom {
    /// 追加期望的内联样式属性名。
    fn with_style(mut self, properties: &[&str]) -> Dom {
        if let Dom::Element { style, .. } = &mut self {
            style.extend(properties.iter().map(|property| (*property).to_string()));
        }
        self
    }
}

fn text(content: &str) -> Dom {
    Dom::Text(content.to_string())
}

fn snapshot(tree: &Tree, id: NodeId) -> Dom {
    let node = tree.node(id);
    if !tree.is_element(id) {
        return Dom::Text(node.text.clone());
    }
    Dom::Element {
        tag: node.tag.clone(),
        classes: node.classes.clone(),
        attrs: node.attrs.clone(),
        style: node
            .inline_style
            .iter()
            .map(|declaration| declaration.property.clone())
            .collect(),
        children: tree
            .children(id)
            .iter()
            .map(|&child| snapshot(tree, child))
            .collect(),
    }
}

/// 把 `element` 挂成根并取结构快照。
fn dom(element: Element) -> Dom {
    let mut tree = Tree::new();
    let root = mount(&mut tree, element);
    snapshot(&tree, root)
}

/// 期望结构里的每个元素与文本都必须能在 demo 的 HTML 里原样找到。
///
/// 起始标签按「标签名 + class 串完全一致 + 期望属性逐个命中」匹配：
/// 属性顺序不限（demo 里 `type` 常写在 `class` 前面），demo 可以多写属性
/// （例如面板上的 `style`），但 class 串与属性值必须一字不差。
fn assert_anchored_in_demo(dom: &Dom) {
    match dom {
        Dom::Text(content) => assert!(
            DEMO_HTML.contains(content.as_str()),
            "demo 里找不到文本 {content:?}"
        ),
        Dom::Element {
            tag,
            classes,
            attrs,
            children,
            ..
        } => {
            assert!(
                demo_has_start_tag(tag, classes, attrs),
                "demo 里找不到起始标签 <{tag} class=\"{}\" {:?}>",
                classes.join(" "),
                attrs
            );
            for child in children {
                assert_anchored_in_demo(child);
            }
        }
    }
}

/// demo 里是否存在一个起始标签满足期望的 class 串与属性。
fn demo_has_start_tag(tag: &str, classes: &[String], attrs: &[(String, String)]) -> bool {
    let needle = format!("<{tag}");
    let mut from = 0usize;
    while let Some(offset) = DEMO_HTML[from..].find(&needle) {
        let start = from + offset + needle.len();
        let boundary = DEMO_HTML[start..].chars().next();
        // `<div` 不能命中 `<divider`
        if matches!(boundary, Some(c) if c.is_whitespace() || c == '>' || c == '/') {
            if let Some(end) = DEMO_HTML[start..].find('>') {
                if start_tag_matches(&DEMO_HTML[start..start + end], classes, attrs) {
                    return true;
                }
            }
        }
        from = start;
    }
    false
}

/// 解析起始标签里的属性（`name`、`name="value"`、`name='value'`、`name=value`）。
fn parse_tag_attrs(raw: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = raw.chars().collect();
    let mut out = Vec::new();
    let mut index = 0usize;
    while index < chars.len() {
        while index < chars.len() && chars[index].is_whitespace() {
            index += 1;
        }
        let name_start = index;
        while index < chars.len()
            && !chars[index].is_whitespace()
            && chars[index] != '='
            && chars[index] != '/'
        {
            index += 1;
        }
        if index == name_start {
            // 自闭合的 `/`
            index += 1;
            continue;
        }
        let name: String = chars[name_start..index].iter().collect();
        let mut value = String::new();
        if index < chars.len() && chars[index] == '=' {
            index += 1;
            if index < chars.len() && (chars[index] == '"' || chars[index] == '\'') {
                let quote = chars[index];
                index += 1;
                let value_start = index;
                while index < chars.len() && chars[index] != quote {
                    index += 1;
                }
                value = chars[value_start..index].iter().collect();
                index += 1;
            } else {
                let value_start = index;
                while index < chars.len() && !chars[index].is_whitespace() {
                    index += 1;
                }
                value = chars[value_start..index].iter().collect();
            }
        }
        out.push((name, value));
    }
    out
}

fn start_tag_matches(raw: &str, classes: &[String], attrs: &[(String, String)]) -> bool {
    let parsed = parse_tag_attrs(raw);
    let class = parsed
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("class"))
        .map(|(_, value)| value.as_str());
    if classes.is_empty() {
        if class.is_some() {
            return false;
        }
    } else if class != Some(classes.join(" ").as_str()) {
        return false;
    }
    attrs.iter().all(|(name, value)| {
        parsed.iter().any(|(candidate, candidate_value)| {
            candidate.eq_ignore_ascii_case(name) && candidate_value == value
        })
    })
}

/// 构造器产出必须与手写期望完全一致，且期望必须能在 demo 里原样找到。
fn assert_demo_instance(element: Element, expected: Dom) {
    assert_eq!(dom(element), expected);
    assert_anchored_in_demo(&expected);
}

// ---------------------------------------------------------------------------
// 全构造器 × 全变体
// ---------------------------------------------------------------------------

/// 所有构造器在各种参数组合下的产出。
fn all_samples() -> Vec<Element> {
    let mut samples = vec![
        app(),
        dragbar(),
        toolbar(),
        main(),
        list(),
        list_item(),
        footer(),
        card_main(),
        card_title(),
        card_name("名称"),
        card_meta(),
        card_desc("描述"),
        card_side(),
        chip("1M"),
        tag("含券"),
        star(),
    ];
    for variant in CardVariant::ALL {
        for state in CardState::ALL {
            samples.push(card(variant, state));
        }
    }
    for tone in BadgeTone::ALL {
        for fill in BadgeFill::ALL {
            samples.push(badge("徽章", tone, fill));
        }
    }
    for tone in TagPillTone::ALL {
        samples.push(tag_pill("自动", tone));
    }
    for kind in StatusKind::ALL {
        samples.push(status(kind));
    }
    for tone in BtnTone::ALL {
        for size in BtnSize::ALL {
            for shape in BtnShape::ALL {
                for state in BtnState::ALL {
                    samples.push(btn(tone, size, shape, state));
                }
            }
        }
    }
    for tone in ValueTone::ALL {
        samples.push(value("12 次", tone));
    }
    for tone in UnitTone::ALL {
        samples.push(unit("今日", tone));
    }
    for layout in MetricsLayout::ALL {
        samples.push(metrics(layout));
    }
    for tone in TagPillTone::ALL {
        samples.push(metric("IPv4", "35", Some((tone, "自动"))));
    }
    samples.push(metric("IPv4", "35", None));
    // 表单
    samples.push(field());
    samples.push(label("输入框"));
    samples.push(hint("带说明文字，字号 12px"));
    samples.push(select().children([option("选项一"), option("选项二")]));
    samples.push(switch(true));
    samples.push(switch_with(false, true));
    samples.push(switch_row());
    samples.push(checkbox("启用自动获取", true));
    samples.push(checkbox_with("已禁用项", false, true));
    samples.push(checkbox_row());
    samples.push(radio("r", "按月", true));
    samples.push(radio_with("r", "按年（省 20%）", false, true));
    samples.push(search(search_input()));
    samples.push(search_clear());
    samples.push(segmented().children([segmented_item("全部", true), segmented_item("进行中", false)]));
    samples.push(tabs().children([tab("t1", "概览", true), tab("t2", "用量", false)]));
    samples.push(tab_panel("t1", false));
    samples.push(tab_panel("t2", true));
    for kind in InputKind::ALL {
        for state in FieldState::ALL {
            samples.push(input(kind, state));
            samples.push(textarea(state));
        }
    }
    // 浮层（demo 里由 JS 运行时创建，所以没有实例锚定，只登记 class / 标签）
    samples.push(toast_wrap());
    for kind in ToastKind::ALL {
        samples.push(toast("已保存", kind));
    }
    samples.push(tooltip("刷新"));
    samples.push(
        menu()
            .child(menu_item("编辑", false))
            .child(menu_sep())
            .child(menu_item("删除", true)),
    );
    samples.push(modal_mask());
    for size in ModalSize::ALL {
        samples.push(modal_box(size, "f-modal-title-1"));
    }
    samples.push(modal_head("确认删除", "f-modal-title-1"));
    samples.push(modal_body());
    samples.push(modal_foot("取消", "确定", false));
    samples.push(modal_foot("取消", "删除", true));
    // 表格
    for density in TableDensity::ALL {
        samples.push(table(density));
    }
    samples.push(table_head());
    samples.push(table_body());
    samples.push(table_row());
    samples.push(table_header());
    samples.push(table_header_num());
    samples.push(table_cell());
    samples.push(table_cell_num());
    // 折叠分区
    samples.push(section(false));
    samples.push(section(true));
    samples.push(section_head(false));
    samples.push(section_head(true));
    for icon in SectionIcon::ALL {
        samples.push(section_icon(icon));
    }
    samples.push(section_collapse());
    samples.push(section_body());
    samples.push(section_inner());
    // 进度
    for tone in ProgressTone::ALL {
        for mode in ProgressMode::ALL {
            samples.push(progress(tone, mode));
        }
    }
    samples.push(progress_meta());
    samples.push(progress_label("模型目录加载"));
    samples.push(progress_value("62%"));
    samples.push(progress_track());
    samples.push(progress_fill());
    for color in ProgressSegColor::ALL {
        samples.push(progress_seg(color));
    }
    samples.push(progress_center("65%"));
    // 提示块
    for tone in NoticeTone::ALL {
        samples.push(notice(tone));
    }
    samples.push(notice_icon());
    samples.push(notice_title("提示"));
    for kind in MessageKind::ALL {
        samples.push(message(kind));
    }
    for kind in CalloutKind::ALL {
        samples.push(callout(kind));
    }
    samples.push(code("ADMIN_TOKEN=xxxxxxxx"));
    samples.push(alert_box());
    samples.push(alert_note());
    samples.push(alert_note_title("注意"));
    samples.push(alert_text("请输入有效的地址"));
    // 空态 / 加载
    samples.push(empty());
    samples.push(empty_icon());
    samples.push(empty_title("还没有适配器"));
    samples.push(empty_desc());
    samples.push(empty_actions());
    samples.push(spinner());
    samples.push(spinner_sm());
    samples.push(skeleton(false));
    samples.push(skeleton(true));
    // 外壳
    samples.push(panel(false));
    samples.push(panel(true));
    samples.push(page_head());
    samples.push(page_icon());
    samples.push(page_title("管理后台"));
    samples.push(page_sub("输入管理员密码进入面板"));
    for side in PaneSide::ALL {
        samples.push(workspace(side));
    }
    samples.push(pane());
    samples.push(pane_bare());
    samples.push(pane_head("适配器设置"));
    samples.push(pane_body());
    samples.push(pane_foot());
    samples.push(split());
    samples.push(split_media());
    samples.push(split_content());
    for kind in TileKind::ALL {
        samples.push(tile(kind, "GitHub"));
    }
    for size in AvatarSize::ALL {
        samples.push(avatar(size));
    }
    for tone in StatTone::ALL {
        samples.push(stat("状态", tone));
        samples.push(detail("现金 ¥1,000.00", tone));
    }
    samples.push(amount("¥ 1,234.56"));
    samples.push(amount_row());
    samples.push(actions());
    samples.push(hint_btn("初始密码见部署文档"));
    samples.push(copy_progress(btn(
        BtnTone::Primary,
        BtnSize::Default,
        BtnShape::Default,
        BtnState::Default,
    )));
    samples.push(dot_ver());
    // 弹窗外壳 / 帮助 / 日志 / 二维码
    samples.push(detail_modal());
    samples.push(detail_head());
    samples.push(detail_title("节点详情"));
    samples.push(detail_source("· CF"));
    samples.push(detail_close());
    samples.push(detail_media());
    samples.push(detail_grid());
    samples.push(detail_col());
    samples.push(detail_card());
    samples.push(detail_section("基本信息"));
    samples.push(detail_item());
    samples.push(detail_label("IP"));
    samples.push(detail_value("104.16.0.0"));
    samples.push(help());
    samples.push(help_summary(false));
    samples.push(help_summary(true));
    samples.push(help_title("使用指南"));
    samples.push(help_grid());
    samples.push(help_card());
    samples.push(help_list());
    samples.push(help_example());
    samples.push(logs());
    samples.push(logs_line("[12:30:41] INFO  connected 104.16.0.0:443"));
    samples.push(logs_loading("加载中…"));
    samples.push(logs_footer());
    samples.push(logs_foot_text("共 3 行"));
    samples.push(logs_modal());
    samples.push(qr());
    samples.push(qr_caption("订阅二维码（仅外框）"));
    // 提示框内部
    samples.push(tooltip_header("提示"));
    samples.push(tooltip_section());
    samples.push(tooltip_section_title("分节"));
    samples.push(tooltip_list());
    // 工具类
    samples.push(body());
    samples.push(row());
    samples.push(col());
    samples.push(grow());
    samples.push(wrap());
    samples.push(between());
    samples.push(form_row());
    samples.push(muted("次要文字"));
    samples.push(strong("两端对齐（f-row f-between）"));
    samples.push(num("1,234,567.89"));
    samples.push(mono("is-loading"));
    samples.push(nowrap());
    samples.push(ellipsis("很长的文字会被省略号截断，不会把布局撑破"));
    samples.push(divider());
    samples.push(scroll_x());
    samples.push(sr_only("无障碍隐藏"));
    samples.push(focusable());
    samples
}

/// 全部样例产出的 class 名与标签名集合。
fn produced_classes_and_tags() -> (BTreeSet<String>, BTreeSet<String>) {
    let mut classes = BTreeSet::new();
    let mut tags = BTreeSet::new();
    for sample in all_samples() {
        let mut tree = Tree::new();
        let root = mount(&mut tree, sample);
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let node = tree.node(id);
            if tree.is_element(id) {
                tags.insert(node.tag.clone());
            }
            classes.extend(node.classes.iter().cloned());
            stack.extend(tree.children(id).iter().copied());
        }
    }
    (classes, tags)
}

#[test]
fn every_produced_class_exists_in_reference_css() {
    let known = css_class_names(FOLIO_CSS);
    // 扫描器自检：事实源里确实有这些类名，且 f- 类名数量与只读快照一致（250 个）
    for anchor in [
        "f-card",
        "f-btn--primary",
        "f-metric__tag",
        "is-loading",
        "is-selected",
    ] {
        assert!(known.contains(anchor), "CSS 扫描结果里没有 {anchor}");
    }
    let folio_classes = known
        .iter()
        .filter(|class| class.starts_with("f-"))
        .count();
    assert!(
        folio_classes >= 250,
        "CSS 扫描只找到 {folio_classes} 个 f- 类名"
    );

    let (produced, _) = produced_classes_and_tags();
    for expected in MUST_PRODUCE {
        assert!(produced.contains(*expected), "构造器没有产出 {expected}");
    }
    let unregistered: Vec<&String> = produced
        .iter()
        .filter(|class| !MUST_PRODUCE.contains(&class.as_str()))
        .collect();
    assert!(
        unregistered.is_empty(),
        "构造器产出了未登记的 class：{unregistered:?}"
    );

    let unknown: Vec<&String> = produced
        .iter()
        .filter(|class| {
            !known.contains(class.as_str()) && !UNSTYLED_CLASSES.contains(&class.as_str())
        })
        .collect();
    assert!(
        unknown.is_empty(),
        "构造器产出了 CSS 里不存在的 class：{unknown:?}"
    );
}

#[test]
fn every_produced_tag_exists_in_demo_or_whitelist() {
    let demo_tags = html_tag_names(DEMO_HTML);
    let whitelist: BTreeSet<&str> = TAG_WHITELIST.iter().copied().collect();
    let (_, tags) = produced_classes_and_tags();
    assert!(!tags.is_empty());

    let unknown: Vec<&String> = tags
        .iter()
        .filter(|tag| !demo_tags.contains(tag.as_str()) && !whitelist.contains(tag.as_str()))
        .collect();
    assert!(
        unknown.is_empty(),
        "构造器产出了 demo 与白名单之外的标签：{unknown:?}"
    );
}

// ---------------------------------------------------------------------------
// demo `#shell`
// ---------------------------------------------------------------------------

const ICON_SVG_ATTRS: [(&str, &str); 6] = [
    ("viewBox", "0 0 24 24"),
    ("fill", "none"),
    ("stroke", "currentColor"),
    ("stroke-width", "2.1"),
    ("stroke-linecap", "round"),
    ("stroke-linejoin", "round"),
];

const REFRESH_PATHS: [&str; 2] = ["M20.5 12a8.5 8.5 0 1 1-2.6-6.1", "M20.5 4.2v5.2h-5.2"];
const CLOSE_PATHS: [&str; 1] = ["M6 6l12 12M18 6L6 18"];
const PIN_PATHS: [&str; 3] = [
    "M8 3.5h8",
    "M10 3.5 9 10l-2.2 3h10.4L15 10l-1-6.5",
    "M12 13v7.5",
];

/// demo 里的图标按钮内容：`<svg …><path d="…"/>…</svg>`。
fn icon_svg(paths: &[&str]) -> Element {
    let mut svg = Element::new("svg");
    for (name, value) in ICON_SVG_ATTRS {
        svg = svg.attr(name, value);
    }
    paths
        .iter()
        .fold(svg, |svg, d| svg.child(Element::new("path").attr("d", d)))
}

fn icon_svg_dom(paths: &[&str]) -> Dom {
    el(
        "svg",
        &[],
        &ICON_SVG_ATTRS,
        paths
            .iter()
            .map(|d| el("path", &[], &[("d", d)], vec![]))
            .collect(),
    )
}

#[test]
fn shell_section_components_match_demo() {
    // 四段骨架
    assert_demo_instance(app(), el("div", &["f-app"], &[], vec![]));
    assert_demo_instance(dragbar(), el("div", &["f-dragbar"], &[], vec![]));
    assert_demo_instance(toolbar(), el("header", &["f-toolbar"], &[], vec![]));
    assert_demo_instance(main(), el("main", &["f-main"], &[], vec![]));
    assert_demo_instance(list(), el("div", &["f-list"], &[], vec![]));
    assert_demo_instance(
        list_item(),
        el("article", &["f-card", "f-card--hover"], &[], vec![]),
    );
    assert_demo_instance(footer(), el("footer", &["f-footer"], &[], vec![]));

    // 工具区按钮：<button class="f-btn f-btn--primary f-btn--sm">新建</button>
    assert_demo_instance(
        btn(
            BtnTone::Primary,
            BtnSize::Sm,
            BtnShape::Default,
            BtnState::Default,
        )
        .text("新建"),
        el(
            "button",
            &["f-btn", "f-btn--primary", "f-btn--sm"],
            &[],
            vec![text("新建")],
        ),
    );

    // 第一张卡片
    let card1 = card(CardVariant::Hover, CardState::Default)
        .child(
            card_main()
                .child(card_title().child(card_name("第一条记录")).child(chip("1M")))
                .child(card_meta().child(card_desc("描述文字，过长会自动省略"))),
        )
        .child(
            card_side()
                .child(value("12 次", ValueTone::Default))
                .child(unit("今日", UnitTone::Default)),
        );
    let spec1 = el(
        "article",
        &["f-card", "f-card--hover"],
        &[],
        vec![
            el(
                "div",
                &["f-card__main"],
                &[],
                vec![
                    el(
                        "div",
                        &["f-card__title"],
                        &[],
                        vec![
                            el("span", &["f-card__name"], &[], vec![text("第一条记录")]),
                            el("span", &["f-chip"], &[], vec![text("1M")]),
                        ],
                    ),
                    el(
                        "div",
                        &["f-card__meta"],
                        &[],
                        vec![el(
                            "span",
                            &["f-card__desc"],
                            &[],
                            vec![text("描述文字，过长会自动省略")],
                        )],
                    ),
                ],
            ),
            el(
                "div",
                &["f-card__side"],
                &[],
                vec![
                    el("div", &["f-value"], &[], vec![text("12 次")]),
                    el("span", &["f-unit"], &[], vec![text("今日")]),
                ],
            ),
        ],
    );
    assert_demo_instance(card1.clone(), spec1.clone());

    // 第二张卡片（强调条 + 徽章 + 语义数值）
    let card2 = card(CardVariant::AccentHover, CardState::Default)
        .child(
            card_main()
                .child(
                    card_title()
                        .child(card_name("有优惠的条目"))
                        .child(badge("8 折", BadgeTone::Success, BadgeFill::Soft)),
                )
                .child(card_meta().child(card_desc("文本 · 思考"))),
        )
        .child(
            card_side()
                .child(value("¥ 1.60", ValueTone::Success))
                .child(unit("每百万 tokens", UnitTone::Default)),
        );
    let spec2 = el(
        "article",
        &["f-card", "f-card--accent", "f-card--hover"],
        &[],
        vec![
            el(
                "div",
                &["f-card__main"],
                &[],
                vec![
                    el(
                        "div",
                        &["f-card__title"],
                        &[],
                        vec![
                            el("span", &["f-card__name"], &[], vec![text("有优惠的条目")]),
                            el(
                                "span",
                                &["f-badge", "f-badge--success"],
                                &[],
                                vec![text("8 折")],
                            ),
                        ],
                    ),
                    el(
                        "div",
                        &["f-card__meta"],
                        &[],
                        vec![el(
                            "span",
                            &["f-card__desc"],
                            &[],
                            vec![text("文本 · 思考")],
                        )],
                    ),
                ],
            ),
            el(
                "div",
                &["f-card__side"],
                &[],
                vec![
                    el(
                        "div",
                        &["f-value", "f-value--success"],
                        &[],
                        vec![text("¥ 1.60")],
                    ),
                    el("span", &["f-unit"], &[], vec![text("每百万 tokens")]),
                ],
            ),
        ],
    );
    assert_demo_instance(card2.clone(), spec2.clone());

    // 第三张卡片（星标 + 警示单位）
    let card3 = card(CardVariant::Hover, CardState::Default)
        .child(
            card_main()
                .child(card_title().child(star()).child(card_name("推荐条目")))
                .child(card_meta().child(card_desc("视觉 · 思考"))),
        )
        .child(
            card_side()
                .child(value("¥ 10 / 30", ValueTone::Default))
                .child(unit("忙时", UnitTone::Warn)),
        );
    let spec3 = el(
        "article",
        &["f-card", "f-card--hover"],
        &[],
        vec![
            el(
                "div",
                &["f-card__main"],
                &[],
                vec![
                    el(
                        "div",
                        &["f-card__title"],
                        &[],
                        vec![
                            el("span", &["f-star"], &[], vec![text("★")]),
                            el("span", &["f-card__name"], &[], vec![text("推荐条目")]),
                        ],
                    ),
                    el(
                        "div",
                        &["f-card__meta"],
                        &[],
                        vec![el(
                            "span",
                            &["f-card__desc"],
                            &[],
                            vec![text("视觉 · 思考")],
                        )],
                    ),
                ],
            ),
            el(
                "div",
                &["f-card__side"],
                &[],
                vec![
                    el("div", &["f-value"], &[], vec![text("¥ 10 / 30")]),
                    el(
                        "span",
                        &["f-unit", "f-unit--warn"],
                        &[],
                        vec![text("忙时")],
                    ),
                ],
            ),
        ],
    );
    assert_demo_instance(card3.clone(), spec3.clone());

    // 四段骨架的组合：f-app > f-dragbar + f-toolbar + f-main > f-list > 卡片 + f-footer
    assert_demo_instance(
        app()
            .child(dragbar())
            .child(toolbar())
            .child(main().child(list().children([card1, card2, card3])))
            .child(footer()),
        el(
            "div",
            &["f-app"],
            &[],
            vec![
                el("div", &["f-dragbar"], &[], vec![]),
                el("header", &["f-toolbar"], &[], vec![]),
                el(
                    "main",
                    &["f-main"],
                    &[],
                    vec![el(
                        "div",
                        &["f-list"],
                        &[],
                        vec![spec1, spec2, spec3],
                    )],
                ),
                el("footer", &["f-footer"], &[], vec![]),
            ],
        ),
    );

    // 底栏：<span class="f-tag">含券</span>
    assert_demo_instance(tag("含券"), el("span", &["f-tag"], &[], vec![text("含券")]));

    // 底栏图标按钮：<button class="f-btn f-btn--icon" title="刷新" data-tip="刷新"><svg …></button>
    assert_demo_instance(
        btn(
            BtnTone::Default,
            BtnSize::Default,
            BtnShape::Icon,
            BtnState::Default,
        )
        .attr("title", "刷新")
        .attr("data-tip", "刷新")
        .child(icon_svg(&REFRESH_PATHS)),
        el(
            "button",
            &["f-btn", "f-btn--icon"],
            &[("title", "刷新"), ("data-tip", "刷新")],
            vec![icon_svg_dom(&REFRESH_PATHS)],
        ),
    );
}

// ---------------------------------------------------------------------------
// demo `#workspace`
// ---------------------------------------------------------------------------

#[test]
fn workspace_section_components_match_demo() {
    // <div class="f-list" style="height:100%">
    assert_demo_instance(
        list().style("height:100%"),
        el("div", &["f-list"], &[], vec![]).with_style(&["height"]),
    );

    // 选中态卡片 + 堆叠数值网格
    let card1 = card(CardVariant::Hover, CardState::Selected)
        .style("flex:0 0 auto")
        .child(
            card_main()
                .child(
                    card_title()
                        .child(card_name("以太网"))
                        .child(badge("已连接", BadgeTone::Success, BadgeFill::Soft)),
                )
                .child(card_meta().child(card_desc("物理适配器 · 192.168.1.20"))),
        )
        .child(metrics(MetricsLayout::Stack).children([
            metric("IPv4", "35", Some((TagPillTone::Auto, "自动"))),
            metric("IPv6", "25", Some((TagPillTone::Manual, "手动"))),
        ]));
    let spec1 = el(
            "article",
            &["f-card", "f-card--hover", "is-selected"],
            &[],
            vec![
                el(
                    "div",
                    &["f-card__main"],
                    &[],
                    vec![
                        el(
                            "div",
                            &["f-card__title"],
                            &[],
                            vec![
                                el("span", &["f-card__name"], &[], vec![text("以太网")]),
                                el(
                                    "span",
                                    &["f-badge", "f-badge--success"],
                                    &[],
                                    vec![text("已连接")],
                                ),
                            ],
                        ),
                        el(
                            "div",
                            &["f-card__meta"],
                            &[],
                            vec![el(
                                "span",
                                &["f-card__desc"],
                                &[],
                                vec![text("物理适配器 · 192.168.1.20")],
                            )],
                        ),
                    ],
                ),
                el(
                    "div",
                    &["f-metrics", "f-metrics--stack"],
                    &[],
                    vec![
                        el(
                            "div",
                            &["f-metric"],
                            &[],
                            vec![
                                el("span", &["f-metric__label"], &[], vec![text("IPv4")]),
                                el("span", &["f-metric__value"], &[], vec![text("35")]),
                                el(
                                    "span",
                                    &["f-metric__tag", "f-tag-pill", "f-tag-pill--auto"],
                                    &[],
                                    vec![text("自动")],
                                ),
                            ],
                        ),
                        el(
                            "div",
                            &["f-metric"],
                            &[],
                            vec![
                                el("span", &["f-metric__label"], &[], vec![text("IPv6")]),
                                el("span", &["f-metric__value"], &[], vec![text("25")]),
                                el(
                                    "span",
                                    &["f-metric__tag", "f-tag-pill", "f-tag-pill--manual"],
                                    &[],
                                    vec![text("手动")],
                                ),
                            ],
                        ),
                    ],
                ),
            ],
        )
        .with_style(&["flex"]);
    assert_demo_instance(card1, spec1);

    // 普通卡片 + 堆叠数值网格
    let card2 = card(CardVariant::Hover, CardState::Default)
        .style("flex:0 0 auto")
        .child(
            card_main()
                .child(card_title().child(card_name("WLAN 无线网络连接 2")))
                .child(card_meta().child(card_desc("物理适配器 · 未连接"))),
        )
        .child(metrics(MetricsLayout::Stack).children([
            metric("IPv4", "50", Some((TagPillTone::Manual, "手动"))),
            metric("IPv6", "25", Some((TagPillTone::Auto, "自动"))),
        ]));
    let spec2 = el(
            "article",
            &["f-card", "f-card--hover"],
            &[],
            vec![
                el(
                    "div",
                    &["f-card__main"],
                    &[],
                    vec![
                        el(
                            "div",
                            &["f-card__title"],
                            &[],
                            vec![el(
                                "span",
                                &["f-card__name"],
                                &[],
                                vec![text("WLAN 无线网络连接 2")],
                            )],
                        ),
                        el(
                            "div",
                            &["f-card__meta"],
                            &[],
                            vec![el(
                                "span",
                                &["f-card__desc"],
                                &[],
                                vec![text("物理适配器 · 未连接")],
                            )],
                        ),
                    ],
                ),
                el(
                    "div",
                    &["f-metrics", "f-metrics--stack"],
                    &[],
                    vec![
                        el(
                            "div",
                            &["f-metric"],
                            &[],
                            vec![
                                el("span", &["f-metric__label"], &[], vec![text("IPv4")]),
                                el("span", &["f-metric__value"], &[], vec![text("50")]),
                                el(
                                    "span",
                                    &["f-metric__tag", "f-tag-pill", "f-tag-pill--manual"],
                                    &[],
                                    vec![text("手动")],
                                ),
                            ],
                        ),
                        el(
                            "div",
                            &["f-metric"],
                            &[],
                            vec![
                                el("span", &["f-metric__label"], &[], vec![text("IPv6")]),
                                el("span", &["f-metric__value"], &[], vec![text("25")]),
                                el(
                                    "span",
                                    &["f-metric__tag", "f-tag-pill", "f-tag-pill--auto"],
                                    &[],
                                    vec![text("自动")],
                                ),
                            ],
                        ),
                    ],
                ),
            ],
        )
        .with_style(&["flex"]);
    assert_demo_instance(card2, spec2);

    // <button class="f-btn f-btn--primary f-btn--block" type="button">应用设置</button>
    assert_demo_instance(
        btn(
            BtnTone::Primary,
            BtnSize::Default,
            BtnShape::Block,
            BtnState::Default,
        )
        .attr("type", "button")
        .text("应用设置"),
        el(
            "button",
            &["f-btn", "f-btn--primary", "f-btn--block"],
            &[("type", "button")],
            vec![text("应用设置")],
        ),
    );
}

// ---------------------------------------------------------------------------
// demo `#buttons`
// ---------------------------------------------------------------------------

#[test]
fn buttons_section_components_match_demo() {
    // 语义
    assert_demo_instance(
        btn(
            BtnTone::Primary,
            BtnSize::Default,
            BtnShape::Default,
            BtnState::Default,
        )
        .text("主要操作"),
        el(
            "button",
            &["f-btn", "f-btn--primary"],
            &[],
            vec![text("主要操作")],
        ),
    );
    assert_demo_instance(
        btn(
            BtnTone::Default,
            BtnSize::Default,
            BtnShape::Default,
            BtnState::Default,
        )
        .text("次要操作"),
        el("button", &["f-btn"], &[], vec![text("次要操作")]),
    );
    assert_demo_instance(
        btn(
            BtnTone::Ghost,
            BtnSize::Default,
            BtnShape::Default,
            BtnState::Default,
        )
        .text("描边"),
        el(
            "button",
            &["f-btn", "f-btn--ghost"],
            &[],
            vec![text("描边")],
        ),
    );
    assert_demo_instance(
        btn(
            BtnTone::Amber,
            BtnSize::Default,
            BtnShape::Default,
            BtnState::Default,
        )
        .text("警示"),
        el(
            "button",
            &["f-btn", "f-btn--amber"],
            &[],
            vec![text("警示")],
        ),
    );
    assert_demo_instance(
        btn(
            BtnTone::Danger,
            BtnSize::Default,
            BtnShape::Default,
            BtnState::Default,
        )
        .text("危险操作"),
        el(
            "button",
            &["f-btn", "f-btn--danger"],
            &[],
            vec![text("危险操作")],
        ),
    );
    // <button class="f-btn" disabled>已禁用</button>
    assert_demo_instance(
        btn(
            BtnTone::Default,
            BtnSize::Default,
            BtnShape::Default,
            BtnState::Default,
        )
        .disabled(true)
        .text("已禁用"),
        el(
            "button",
            &["f-btn"],
            &[("disabled", "")],
            vec![text("已禁用")],
        ),
    );

    // 尺寸与形态
    assert_demo_instance(
        btn(
            BtnTone::Primary,
            BtnSize::Sm,
            BtnShape::Default,
            BtnState::Default,
        )
        .text("小号"),
        el(
            "button",
            &["f-btn", "f-btn--primary", "f-btn--sm"],
            &[],
            vec![text("小号")],
        ),
    );
    assert_demo_instance(
        btn(
            BtnTone::Primary,
            BtnSize::Default,
            BtnShape::Default,
            BtnState::Default,
        )
        .text("默认"),
        el("button", &["f-btn", "f-btn--primary"], &[], vec![text("默认")]),
    );
    assert_demo_instance(
        btn(
            BtnTone::Primary,
            BtnSize::Lg,
            BtnShape::Default,
            BtnState::Default,
        )
        .text("大号"),
        el(
            "button",
            &["f-btn", "f-btn--primary", "f-btn--lg"],
            &[],
            vec![text("大号")],
        ),
    );
    assert_demo_instance(
        btn(
            BtnTone::Default,
            BtnSize::Default,
            BtnShape::Icon,
            BtnState::Default,
        )
        .attr("title", "刷新")
        .attr("data-tip", "图标按钮 38×38")
        .child(icon_svg(&REFRESH_PATHS)),
        el(
            "button",
            &["f-btn", "f-btn--icon"],
            &[("title", "刷新"), ("data-tip", "图标按钮 38×38")],
            vec![icon_svg_dom(&REFRESH_PATHS)],
        ),
    );
    assert_demo_instance(
        btn(
            BtnTone::Default,
            BtnSize::Sm,
            BtnShape::Icon,
            BtnState::Default,
        )
        .attr("title", "小图标")
        .attr("data-tip", "30×30，和 --sm 一起用也不会变长方形")
        .child(icon_svg(&CLOSE_PATHS)),
        el(
            "button",
            &["f-btn", "f-btn--icon", "f-btn--sm"],
            &[
                ("title", "小图标"),
                ("data-tip", "30×30，和 --sm 一起用也不会变长方形"),
            ],
            vec![icon_svg_dom(&CLOSE_PATHS)],
        ),
    );
    assert_demo_instance(
        btn(
            BtnTone::Default,
            BtnSize::Default,
            BtnShape::Icon,
            BtnState::Active,
        )
        .attr("title", "已固定")
        .child(icon_svg(&PIN_PATHS)),
        el(
            "button",
            &["f-btn", "f-btn--icon", "is-active"],
            &[("title", "已固定")],
            vec![icon_svg_dom(&PIN_PATHS)],
        ),
    );
    assert_demo_instance(
        btn(
            BtnTone::Primary,
            BtnSize::Default,
            BtnShape::Default,
            BtnState::Loading,
        )
        .text("保存中"),
        el(
            "button",
            &["f-btn", "f-btn--primary", "is-loading"],
            &[],
            vec![text("保存中")],
        ),
    );

    // 块级
    assert_demo_instance(
        btn(
            BtnTone::Primary,
            BtnSize::Default,
            BtnShape::Block,
            BtnState::Default,
        )
        .text("块级主按钮"),
        el(
            "button",
            &["f-btn", "f-btn--primary", "f-btn--block"],
            &[],
            vec![text("块级主按钮")],
        ),
    );
}

// ---------------------------------------------------------------------------
// `Element` 自身的行为
// ---------------------------------------------------------------------------

#[test]
fn class_appends_and_dedupes() {
    let mut tree = Tree::new();
    let node = mount(
        &mut tree,
        Element::new("div")
            .class("f-card")
            .class("f-card--hover")
            .class("f-card")
            .classes(&["f-card--hover", "is-selected"]),
    );
    assert_eq!(
        tree.node(node).classes,
        ["f-card", "f-card--hover", "is-selected"]
    );
}

#[test]
fn text_appends_one_text_node_per_call() {
    let mut tree = Tree::new();
    let node = mount(&mut tree, Element::new("p").text("甲").text("乙"));
    let children = tree.children(node).to_vec();
    assert_eq!(children.len(), 2);
    assert!(children.iter().all(|&child| !tree.is_element(child)));
    assert_eq!(tree.node(children[0]).text, "甲");
    assert_eq!(tree.node(children[1]).text, "乙");
}

#[test]
fn when_applies_only_when_condition_holds() {
    let mut tree = Tree::new();
    let off = mount(
        &mut tree,
        Element::new("div").when(false, |element| element.class("is-selected")),
    );
    let on = mount(
        &mut tree,
        Element::new("div").when(true, |element| element.class("is-selected")),
    );
    assert!(tree.node(off).classes.is_empty());
    assert_eq!(tree.node(on).classes, ["is-selected"]);
}

#[test]
fn disabled_and_checked_set_attribute_and_state() {
    let mut tree = Tree::new();
    let off = mount(
        &mut tree,
        Element::new("button").disabled(false).checked(false),
    );
    let on = mount(
        &mut tree,
        Element::new("input").disabled(true).checked(true),
    );
    let toggled = mount(
        &mut tree,
        Element::new("input").disabled(true).disabled(false),
    );

    assert!(tree.node(off).attrs.is_empty());
    assert!(!tree.node(off).state.disabled);
    assert!(!tree.node(off).state.checked);

    assert_eq!(
        tree.node(on).attrs,
        [
            ("disabled".to_string(), String::new()),
            ("checked".to_string(), String::new())
        ]
    );
    assert!(tree.node(on).state.disabled);
    assert!(tree.node(on).state.checked);

    assert!(tree.node(toggled).attrs.is_empty());
    assert!(!tree.node(toggled).state.disabled);
}

#[test]
fn build_keeps_document_order() {
    let mut tree = Tree::new();
    let parent = tree.element("section");
    let node = Element::new("div")
        .child(Element::new("span").text("一"))
        .text("中间")
        .children([
            Element::new("span").text("二"),
            Element::new("span").text("三"),
        ])
        .build(&mut tree, parent);

    assert_eq!(tree.parent(node), Some(parent));
    let children = tree.children(node).to_vec();
    assert_eq!(children.len(), 4);
    assert_eq!(tree.node(children[0]).tag, "span");
    assert_eq!(tree.node(children[1]).text, "中间");
    assert_eq!(tree.node(children[2]).tag, "span");
    assert_eq!(tree.node(children[3]).tag, "span");
    assert_eq!(tree.node(children[0]).children.len(), 1);
    // 节点按文档顺序（前序）创建
    assert!(children.windows(2).all(|pair| pair[0] < pair[1]));
    let grandchild = tree.children(children[0])[0];
    assert!(grandchild < children[1]);
    assert_eq!(tree.node(grandchild).text, "一");
}

#[test]
fn mount_sets_root_and_applies_id_attrs_and_style() {
    let mut tree = Tree::new();
    let root = mount(
        &mut tree,
        Element::new("DIV")
            .id("app")
            .attr("data-pane", "left")
            .attr("data-pane", "right")
            .style("color: red; width: 12px")
            .child(Element::new("span").text("甲"))
            .text("乙"),
    );

    assert_eq!(tree.root(), Some(root));
    // 标签名统一转小写
    assert_eq!(tree.node(root).tag, "div");
    assert_eq!(tree.node(root).id.as_deref(), Some("app"));
    // 同名属性后设覆盖先设，位置保留首次出现处
    assert_eq!(
        tree.node(root).attrs,
        [("data-pane".to_string(), "right".to_string())]
    );
    assert_eq!(tree.node(root).inline_style.len(), 2);

    let mut order = Vec::new();
    tree.walk(|id| order.push(id));
    assert_eq!(order.len(), 4);
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(tree.node(order[1]).tag, "span");
    assert_eq!(tree.node(order[2]).text, "甲");
    assert_eq!(tree.node(order[3]).text, "乙");
}

// ---------------------------------------------------------------------------
// demo `#forms`
// ---------------------------------------------------------------------------

#[test]
fn forms_section_components_match_demo() {
    // 输入框 + 说明文字
    assert_demo_instance(
        field()
            .child(label("输入框"))
            .child(
                input(InputKind::Text, FieldState::Default)
                    .attr("placeholder", "点一下试试聚焦效果"),
            )
            .child(hint("带说明文字，字号 12px")),
        el(
            "div",
            &["f-field"],
            &[],
            vec![
                el("label", &["f-label"], &[], vec![text("输入框")]),
                el(
                    "input",
                    &["f-input"],
                    &[("type", "text"), ("placeholder", "点一下试试聚焦效果")],
                    vec![],
                ),
                el("p", &["f-hint"], &[], vec![text("带说明文字，字号 12px")]),
            ],
        ),
    );

    // 下拉选择
    assert_demo_instance(
        field()
            .child(label("下拉选择"))
            .child(select().children([option("选项一"), option("选项二"), option("选项三")])),
        el(
            "div",
            &["f-field"],
            &[],
            vec![
                el("label", &["f-label"], &[], vec![text("下拉选择")]),
                el(
                    "select",
                    &["f-select"],
                    &[],
                    vec![
                        el("option", &[], &[], vec![text("选项一")]),
                        el("option", &[], &[], vec![text("选项二")]),
                        el("option", &[], &[], vec![text("选项三")]),
                    ],
                ),
            ],
        ),
    );

    // 校验失败
    assert_demo_instance(
        field()
            .child(label("校验失败"))
            .child(input(InputKind::Text, FieldState::Invalid).attr("value", "格式不对")),
        el(
            "div",
            &["f-field"],
            &[],
            vec![
                el("label", &["f-label"], &[], vec![text("校验失败")]),
                el(
                    "input",
                    &["f-input", "is-invalid"],
                    &[("type", "text"), ("value", "格式不对")],
                    vec![],
                ),
            ],
        ),
    );

    // 已禁用
    assert_demo_instance(
        field()
            .child(label("已禁用"))
            .child(
                input(InputKind::Text, FieldState::Default)
                    .attr("value", "不可编辑")
                    .disabled(true),
            ),
        el(
            "div",
            &["f-field"],
            &[],
            vec![
                el("label", &["f-label"], &[], vec![text("已禁用")]),
                el(
                    "input",
                    &["f-input"],
                    &[("type", "text"), ("value", "不可编辑"), ("disabled", "")],
                    vec![],
                ),
            ],
        ),
    );

    // 多行文本
    assert_demo_instance(
        field()
            .child(label("多行文本"))
            .child(textarea(FieldState::Default).attr("placeholder", "支持纵向拉伸")),
        el(
            "div",
            &["f-field"],
            &[],
            vec![
                el("label", &["f-label"], &[], vec![text("多行文本")]),
                el(
                    "textarea",
                    &["f-textarea"],
                    &[("placeholder", "支持纵向拉伸")],
                    vec![],
                ),
            ],
        ),
    );

    // 开关行
    assert_demo_instance(
        switch_row().child(switch(true)),
        el(
            "div",
            &["f-switch-row"],
            &[],
            vec![el(
                "label",
                &["f-switch"],
                &[],
                vec![
                    el(
                        "input",
                        &[],
                        &[("type", "checkbox"), ("checked", "")],
                        vec![],
                    ),
                    el("span", &["f-switch__track"], &[], vec![]),
                ],
            )],
        ),
    );

    // 复选行（含已禁用项）
    assert_demo_instance(
        checkbox_row().children([
            checkbox("启用自动获取", true),
            checkbox("开启调试日志", false),
            checkbox_with("已禁用项", false, true),
        ]),
        el(
            "div",
            &["f-checkbox-row"],
            &[],
            vec![
                el(
                    "label",
                    &["f-checkbox"],
                    &[],
                    vec![
                        el(
                            "input",
                            &[],
                            &[("type", "checkbox"), ("checked", "")],
                            vec![],
                        ),
                        el(
                            "span",
                            &["f-checkbox__label"],
                            &[],
                            vec![text("启用自动获取")],
                        ),
                    ],
                ),
                el(
                    "label",
                    &["f-checkbox"],
                    &[],
                    vec![
                        el("input", &[], &[("type", "checkbox")], vec![]),
                        el(
                            "span",
                            &["f-checkbox__label"],
                            &[],
                            vec![text("开启调试日志")],
                        ),
                    ],
                ),
                el(
                    "label",
                    &["f-checkbox"],
                    &[],
                    vec![
                        el(
                            "input",
                            &[],
                            &[("type", "checkbox"), ("disabled", "")],
                            vec![],
                        ),
                        el(
                            "span",
                            &["f-checkbox__label"],
                            &[],
                            vec![text("已禁用项")],
                        ),
                    ],
                ),
            ],
        ),
    );

    // 单选行
    assert_demo_instance(
        checkbox_row().children([radio("r", "按月", true), radio("r", "按年（省 20%）", false)]),
        el(
            "div",
            &["f-checkbox-row"],
            &[],
            vec![
                el(
                    "label",
                    &["f-radio"],
                    &[],
                    vec![
                        el(
                            "input",
                            &[],
                            &[("type", "radio"), ("name", "r"), ("checked", "")],
                            vec![],
                        ),
                        el("span", &["f-radio__label"], &[], vec![text("按月")]),
                    ],
                ),
                el(
                    "label",
                    &["f-radio"],
                    &[],
                    vec![
                        el(
                            "input",
                            &[],
                            &[("type", "radio"), ("name", "r")],
                            vec![],
                        ),
                        el(
                            "span",
                            &["f-radio__label"],
                            &[],
                            vec![text("按年（省 20%）")],
                        ),
                    ],
                ),
            ],
        ),
    );

    // 搜索框 + 分段控件
    assert_demo_instance(
        search(search_input().attr("placeholder", "搜索点什么…"))
            .style("flex:1 1 220px")
            .child(search_clear()),
        el(
            "label",
            &["f-search"],
            &[],
            vec![
                el(
                    "svg",
                    &["f-search__icon"],
                    &[
                        ("viewBox", "0 0 24 24"),
                        ("fill", "none"),
                        ("stroke", "currentColor"),
                        ("stroke-width", "2"),
                        ("stroke-linecap", "round"),
                    ],
                    vec![
                        el(
                            "circle",
                            &[],
                            &[("cx", "11"), ("cy", "11"), ("r", "7")],
                            vec![],
                        ),
                        el("path", &[], &[("d", "M20 20l-3.2-3.2")], vec![]),
                    ],
                ),
                el(
                    "input",
                    &["f-search__input"],
                    &[("type", "text"), ("placeholder", "搜索点什么…")],
                    vec![],
                ),
                el(
                    "button",
                    &["f-search__clear"],
                    &[("type", "button"), ("aria-label", "清空")],
                    vec![text("✕")],
                ),
            ],
        )
        .with_style(&["flex"]),
    );

    assert_demo_instance(
        segmented().children([
            segmented_item("全部", true),
            segmented_item("进行中", false),
            segmented_item("已完成", false),
        ]),
        el(
            "div",
            &["f-segmented"],
            &[],
            vec![
                el(
                    "button",
                    &["is-active"],
                    &[("type", "button")],
                    vec![text("全部")],
                ),
                el("button", &[], &[("type", "button")], vec![text("进行中")]),
                el("button", &[], &[("type", "button")], vec![text("已完成")]),
            ],
        ),
    );
}

// ---------------------------------------------------------------------------
// demo `#tabs`
// ---------------------------------------------------------------------------

#[test]
fn tabs_section_components_match_demo() {
    assert_demo_instance(
        tabs().children([
            tab("t1", "概览", true),
            tab("t2", "用量", false),
            tab("t3", "设置", false),
        ]),
        el(
            "div",
            &["f-tabs"],
            &[],
            vec![
                el(
                    "button",
                    &["f-tabs__tab", "is-active"],
                    &[("data-tab", "t1")],
                    vec![text("概览")],
                ),
                el(
                    "button",
                    &["f-tabs__tab"],
                    &[("data-tab", "t2")],
                    vec![text("用量")],
                ),
                el(
                    "button",
                    &["f-tabs__tab"],
                    &[("data-tab", "t3")],
                    vec![text("设置")],
                ),
            ],
        ),
    );

    assert_demo_instance(
        tab_panel("t1", false).style("padding-top:14px"),
        el("div", &[], &[("data-tab-panel", "t1")], vec![]).with_style(&["padding-top"]),
    );
    assert_demo_instance(
        tab_panel("t2", true).style("padding-top:14px"),
        el(
            "div",
            &[],
            &[("data-tab-panel", "t2"), ("hidden", "")],
            vec![],
        )
        .with_style(&["padding-top"]),
    );
}

// ---------------------------------------------------------------------------
// demo `#progress`
// ---------------------------------------------------------------------------

#[test]
fn progress_section_components_match_demo() {
    // 细条
    assert_demo_instance(
        progress(ProgressTone::Default, ProgressMode::Bar)
            .child(
                progress_meta()
                    .child(progress_label("模型目录加载"))
                    .child(progress_value("62%")),
            )
            .child(progress_track().child(progress_fill().style("--f-progress-value:62%"))),
        el(
            "div",
            &["f-progress"],
            &[],
            vec![
                el(
                    "div",
                    &["f-progress__meta"],
                    &[],
                    vec![
                        el("span", &["f-progress__label"], &[], vec![text("模型目录加载")]),
                        el("span", &["f-progress__value"], &[], vec![text("62%")]),
                    ],
                ),
                el(
                    "div",
                    &["f-progress__track"],
                    &[],
                    vec![el("div", &["f-progress__fill"], &[], vec![])
                        .with_style(&["--f-progress-value"])],
                ),
            ],
        ),
    );

    // 语义色
    assert_demo_instance(
        progress(ProgressTone::Success, ProgressMode::Bar)
            .child(
                progress_meta()
                    .child(progress_label("已完成"))
                    .child(progress_value("100%")),
            )
            .child(progress_track().child(progress_fill().style("--f-progress-value:100%"))),
        el(
            "div",
            &["f-progress", "f-progress--success"],
            &[],
            vec![
                el(
                    "div",
                    &["f-progress__meta"],
                    &[],
                    vec![
                        el("span", &["f-progress__label"], &[], vec![text("已完成")]),
                        el("span", &["f-progress__value"], &[], vec![text("100%")]),
                    ],
                ),
                el(
                    "div",
                    &["f-progress__track"],
                    &[],
                    vec![el("div", &["f-progress__fill"], &[], vec![])
                        .with_style(&["--f-progress-value"])],
                ),
            ],
        ),
    );

    // 条纹
    assert_demo_instance(
        progress(ProgressTone::Warn, ProgressMode::Striped)
            .child(
                progress_meta()
                    .child(progress_label("条纹流动 · 进行中"))
                    .child(progress_value("45%")),
            )
            .child(progress_track().child(progress_fill().style("--f-progress-value:45%"))),
        el(
            "div",
            &["f-progress", "f-progress--warn", "f-progress--striped"],
            &[],
            vec![
                el(
                    "div",
                    &["f-progress__meta"],
                    &[],
                    vec![
                        el(
                            "span",
                            &["f-progress__label"],
                            &[],
                            vec![text("条纹流动 · 进行中")],
                        ),
                        el("span", &["f-progress__value"], &[], vec![text("45%")]),
                    ],
                ),
                el(
                    "div",
                    &["f-progress__track"],
                    &[],
                    vec![el("div", &["f-progress__fill"], &[], vec![])
                        .with_style(&["--f-progress-value"])],
                ),
            ],
        ),
    );

    // 不确定进度（填充不带内联值）
    assert_demo_instance(
        progress(ProgressTone::Default, ProgressMode::Indeterminate)
            .child(
                progress_meta()
                    .child(progress_label("不确定进度"))
                    .child(progress_value("—")),
            )
            .child(progress_track().child(progress_fill())),
        el(
            "div",
            &["f-progress", "f-progress--indeterminate"],
            &[],
            vec![
                el(
                    "div",
                    &["f-progress__meta"],
                    &[],
                    vec![
                        el("span", &["f-progress__label"], &[], vec![text("不确定进度")]),
                        el("span", &["f-progress__value"], &[], vec![text("—")]),
                    ],
                ),
                el(
                    "div",
                    &["f-progress__track"],
                    &[],
                    vec![el("div", &["f-progress__fill"], &[], vec![])],
                ),
            ],
        ),
    );

    // 分段配额
    assert_demo_instance(
        progress(ProgressTone::Default, ProgressMode::Seg)
            .child(
                progress_meta()
                    .child(progress_label("配额分布"))
                    .child(progress_value("已用 65%")),
            )
            .child(
                progress_track()
                    .child(progress_seg(ProgressSegColor::Green).style("--f-seg-w:12%"))
                    .child(
                        progress_seg(ProgressSegColor::Blue)
                            .style("--f-seg-from:12%;--f-seg-w:38%"),
                    )
                    .child(
                        progress_seg(ProgressSegColor::Amber)
                            .style("--f-seg-from:50%;--f-seg-w:15%"),
                    )
                    .child(progress_center("65%")),
            ),
        el(
            "div",
            &["f-progress", "f-progress--seg"],
            &[],
            vec![
                el(
                    "div",
                    &["f-progress__meta"],
                    &[],
                    vec![
                        el("span", &["f-progress__label"], &[], vec![text("配额分布")]),
                        el("span", &["f-progress__value"], &[], vec![text("已用 65%")]),
                    ],
                ),
                el(
                    "div",
                    &["f-progress__track"],
                    &[],
                    vec![
                        el(
                            "div",
                            &["f-progress__seg", "f-progress__seg--green"],
                            &[],
                            vec![],
                        )
                        .with_style(&["--f-seg-w"]),
                        el(
                            "div",
                            &["f-progress__seg", "f-progress__seg--blue"],
                            &[],
                            vec![],
                        )
                        .with_style(&["--f-seg-from", "--f-seg-w"]),
                        el(
                            "div",
                            &["f-progress__seg", "f-progress__seg--amber"],
                            &[],
                            vec![],
                        )
                        .with_style(&["--f-seg-from", "--f-seg-w"]),
                        el("div", &["f-progress__center"], &[], vec![text("65%")]),
                    ],
                ),
            ],
        ),
    );

    // 紧凑分段
    assert_demo_instance(
        progress(ProgressTone::Default, ProgressMode::SegCompact).child(
            progress_track()
                .child(progress_seg(ProgressSegColor::Green).style("--f-seg-w:8%"))
                .child(
                    progress_seg(ProgressSegColor::Violet)
                        .style("--f-seg-from:8%;--f-seg-w:22%"),
                )
                .child(progress_center("30%")),
        ),
        el(
            "div",
            &["f-progress", "f-progress--seg", "f-progress--compact"],
            &[],
            vec![el(
                "div",
                &["f-progress__track"],
                &[],
                vec![
                    el(
                        "div",
                        &["f-progress__seg", "f-progress__seg--green"],
                        &[],
                        vec![],
                    )
                    .with_style(&["--f-seg-w"]),
                    el(
                        "div",
                        &["f-progress__seg", "f-progress__seg--violet"],
                        &[],
                        vec![],
                    )
                    .with_style(&["--f-seg-from", "--f-seg-w"]),
                    el("div", &["f-progress__center"], &[], vec![text("30%")]),
                ],
            )],
        ),
    );
}

// ---------------------------------------------------------------------------
// demo `#notices`
// ---------------------------------------------------------------------------

#[test]
fn notices_section_components_match_demo() {
    assert_demo_instance(
        notice(NoticeTone::Info)
            .child(
                notice_icon()
                    .child(Element::new("circle").attr("cx", "12").attr("cy", "12").attr("r", "9"))
                    .child(Element::new("path").attr("d", "M12 16v-4M12 8h.01")),
            )
            .child(
                Element::new("div")
                    .child(notice_title("提示"))
                    .text("这是信息提示，用于补充说明。"),
            ),
        el(
            "div",
            &["f-notice", "f-notice--info"],
            &[],
            vec![
                el(
                    "svg",
                    &["f-notice__icon"],
                    &[
                        ("viewBox", "0 0 24 24"),
                        ("fill", "none"),
                        ("stroke", "currentColor"),
                        ("stroke-width", "2"),
                    ],
                    vec![
                        el("circle", &[], &[("cx", "12"), ("cy", "12"), ("r", "9")], vec![]),
                        el("path", &[], &[("d", "M12 16v-4M12 8h.01")], vec![]),
                    ],
                ),
                el(
                    "div",
                    &[],
                    &[],
                    vec![
                        el("span", &["f-notice__title"], &[], vec![text("提示")]),
                        text("这是信息提示，用于补充说明。"),
                    ],
                ),
            ],
        ),
    );

    assert_demo_instance(
        notice(NoticeTone::Danger)
            .child(
                notice_icon()
                    .child(Element::new("circle").attr("cx", "12").attr("cy", "12").attr("r", "9"))
                    .child(Element::new("path").attr("d", "M15 9l-6 6M9 9l6 6")),
            )
            .child(Element::new("div").child(notice_title("前置要求")).child(
                Element::new("ol")
                    .child(Element::new("li").text("必须为同密码 Trojan"))
                    .child(Element::new("li").text("非 WebSocket、非 TLS")),
            )),
        el(
            "div",
            &["f-notice", "f-notice--danger"],
            &[],
            vec![
                el(
                    "svg",
                    &["f-notice__icon"],
                    &[
                        ("viewBox", "0 0 24 24"),
                        ("fill", "none"),
                        ("stroke", "currentColor"),
                        ("stroke-width", "2"),
                    ],
                    vec![
                        el("circle", &[], &[("cx", "12"), ("cy", "12"), ("r", "9")], vec![]),
                        el("path", &[], &[("d", "M15 9l-6 6M9 9l6 6")], vec![]),
                    ],
                ),
                el(
                    "div",
                    &[],
                    &[],
                    vec![
                        el("span", &["f-notice__title"], &[], vec![text("前置要求")]),
                        el(
                            "ol",
                            &[],
                            &[],
                            vec![
                                el("li", &[], &[], vec![text("必须为同密码 Trojan")]),
                                el("li", &[], &[], vec![text("非 WebSocket、非 TLS")]),
                            ],
                        ),
                    ],
                ),
            ],
        ),
    );

    assert_demo_instance(
        notice(NoticeTone::Brand)
            .child(notice_icon().child(Element::new("path").attr("d", "M13 2 4 14h7l-1 8 9-12h-7z")))
            .child(Element::new("div").text("品牌色提示：用于引导性说明。")),
        el(
            "div",
            &["f-notice", "f-notice--brand"],
            &[],
            vec![
                el(
                    "svg",
                    &["f-notice__icon"],
                    &[
                        ("viewBox", "0 0 24 24"),
                        ("fill", "none"),
                        ("stroke", "currentColor"),
                        ("stroke-width", "2"),
                    ],
                    vec![el("path", &[], &[("d", "M13 2 4 14h7l-1 8 9-12h-7z")], vec![])],
                ),
                el("div", &[], &[], vec![text("品牌色提示：用于引导性说明。")]),
            ],
        ),
    );

    // 代码块与兼容旧类名
    assert_demo_instance(
        code("ADMIN_TOKEN=xxxxxxxx  # 环境变量，改动后需重启"),
        el(
            "div",
            &["f-code"],
            &[],
            vec![text("ADMIN_TOKEN=xxxxxxxx  # 环境变量，改动后需重启")],
        ),
    );
    assert_demo_instance(
        message(MessageKind::Success).text("登录成功，正在进入面板…"),
        el(
            "div",
            &["f-message", "f-message--success"],
            &[],
            vec![text("登录成功，正在进入面板…")],
        ),
    );
}

// ---------------------------------------------------------------------------
// demo `#panel`
// ---------------------------------------------------------------------------

#[test]
fn panel_section_components_match_demo() {
    assert_demo_instance(panel(false), el("div", &["f-panel"], &[], vec![]));
    assert_demo_instance(
        panel(true),
        el("div", &["f-panel", "f-panel--plain"], &[], vec![]),
    );
    assert_demo_instance(
        page_head()
            .child(
                page_icon().child(
                    Element::new("svg")
                        .attr("viewBox", "0 0 24 24")
                        .child(Element::new("path").attr(
                            "d",
                            "M12 2 4 5v6c0 5 3.4 8.5 8 11 4.6-2.5 8-6 8-11V5l-8-3z",
                        )),
                ),
            )
            .child(page_title("管理后台"))
            .child(page_sub("输入管理员密码进入面板")),
        el(
            "div",
            &["f-page-head"],
            &[],
            vec![
                el(
                    "div",
                    &["f-page-icon"],
                    &[],
                    vec![el(
                        "svg",
                        &[],
                        &[("viewBox", "0 0 24 24")],
                        vec![el(
                            "path",
                            &[],
                            &[(
                                "d",
                                "M12 2 4 5v6c0 5 3.4 8.5 8 11 4.6-2.5 8-6 8-11V5l-8-3z",
                            )],
                            vec![],
                        )],
                    )],
                ),
                el("h1", &["f-page-title"], &[], vec![text("管理后台")]),
                el(
                    "p",
                    &["f-page-sub"],
                    &[],
                    vec![text("输入管理员密码进入面板")],
                ),
            ],
        ),
    );
    assert_demo_instance(
        hint_btn("初始密码见部署文档"),
        el(
            "button",
            &["f-hint-btn"],
            &[("type", "button"), ("data-tip", "初始密码见部署文档")],
            vec![text("?")],
        ),
    );
}

// ---------------------------------------------------------------------------
// demo `#sections`
// ---------------------------------------------------------------------------

const USAGE_PATH: &str = "M13 2 4 14h7l-1 8 9-12h-7l1-6z";
const NETWORK_PATH: &str = "M3 12h18";

#[test]
fn sections_section_components_match_demo() {
    assert_demo_instance(
        section(false)
            .child(
                section_head(false)
                    .child(
                        section_icon(SectionIcon::Usage).child(
                            Element::new("svg")
                                .attr("viewBox", "0 0 24 24")
                                .attr("fill", "currentColor")
                                .child(Element::new("path").attr("d", USAGE_PATH)),
                        ),
                    )
                    .child(Element::new("span").text("流量用量"))
                    .child(section_collapse()),
            )
            .child(section_body().child(section_inner())),
        el(
            "div",
            &["f-section"],
            &[],
            vec![
                el(
                    "div",
                    &["f-section__head"],
                    &[],
                    vec![
                        el(
                            "span",
                            &["f-section__icon", "f-section__icon--usage"],
                            &[],
                            vec![el(
                                "svg",
                                &[],
                                &[("viewBox", "0 0 24 24"), ("fill", "currentColor")],
                                vec![el("path", &[], &[("d", USAGE_PATH)], vec![])],
                            )],
                        ),
                        el("span", &[], &[], vec![text("流量用量")]),
                        el(
                            "svg",
                            &["f-section__collapse"],
                            &[("viewBox", "0 0 24 24")],
                            vec![el(
                                "path",
                                &[],
                                &[
                                    ("d", "M9 6l6 6-6 6"),
                                    ("fill", "none"),
                                    ("stroke", "currentColor"),
                                    ("stroke-width", "2.4"),
                                    ("stroke-linecap", "round"),
                                    ("stroke-linejoin", "round"),
                                ],
                                vec![],
                            )],
                        ),
                    ],
                ),
                el(
                    "div",
                    &["f-section__body"],
                    &[],
                    vec![el("div", &["f-section__inner"], &[], vec![])],
                ),
            ],
        ),
    );

    // 已收起
    assert_demo_instance(
        section(true)
            .child(
                section_head(false)
                    .child(
                        section_icon(SectionIcon::Network).child(
                            Element::new("svg")
                                .attr("viewBox", "0 0 24 24")
                                .attr("fill", "none")
                                .attr("stroke", "currentColor")
                                .attr("stroke-width", "2")
                                .child(
                                    Element::new("circle")
                                        .attr("cx", "12")
                                        .attr("cy", "12")
                                        .attr("r", "9"),
                                )
                                .child(Element::new("path").attr("d", NETWORK_PATH)),
                        ),
                    )
                    .child(Element::new("span").text("网络与优选（已收起）"))
                    .child(section_collapse()),
            )
            .child(section_body().child(section_inner())),
        el(
            "div",
            &["f-section", "is-collapsed"],
            &[],
            vec![
                el(
                    "div",
                    &["f-section__head"],
                    &[],
                    vec![
                        el(
                            "span",
                            &["f-section__icon", "f-section__icon--network"],
                            &[],
                            vec![el(
                                "svg",
                                &[],
                                &[
                                    ("viewBox", "0 0 24 24"),
                                    ("fill", "none"),
                                    ("stroke", "currentColor"),
                                    ("stroke-width", "2"),
                                ],
                                vec![
                                    el("circle", &[], &[("cx", "12"), ("cy", "12"), ("r", "9")], vec![]),
                                    el("path", &[], &[("d", NETWORK_PATH)], vec![]),
                                ],
                            )],
                        ),
                        el("span", &[], &[], vec![text("网络与优选（已收起）")]),
                        el(
                            "svg",
                            &["f-section__collapse"],
                            &[("viewBox", "0 0 24 24")],
                            vec![el(
                                "path",
                                &[],
                                &[
                                    ("d", "M9 6l6 6-6 6"),
                                    ("fill", "none"),
                                    ("stroke", "currentColor"),
                                    ("stroke-width", "2.4"),
                                    ("stroke-linecap", "round"),
                                    ("stroke-linejoin", "round"),
                                ],
                                vec![],
                            )],
                        ),
                    ],
                ),
                el(
                    "div",
                    &["f-section__body"],
                    &[],
                    vec![el("div", &["f-section__inner"], &[], vec![])],
                ),
            ],
        ),
    );

    // 图标链接卡
    assert_demo_instance(
        tile(TileKind::Gh, "GitHub"),
        el("a", &["f-tile", "f-tile--gh"], &[("title", "GitHub")], vec![]),
    );
    assert_demo_instance(
        tile(TileKind::Tg, "Telegram"),
        el(
            "a",
            &["f-tile", "f-tile--tg"],
            &[("title", "Telegram")],
            vec![],
        ),
    );
    assert_demo_instance(
        tile(TileKind::Up, "返回顶部"),
        el("a", &["f-tile", "f-tile--up"], &[("title", "返回顶部")], vec![]),
    );
}

// ---------------------------------------------------------------------------
// demo `#table`
// ---------------------------------------------------------------------------

#[test]
fn table_section_components_match_demo() {
    assert_demo_instance(
        table(TableDensity::Default)
            .child(table_head().child(
                table_row()
                    .child(table_header().text("节点"))
                    .child(table_header().text("区域"))
                    .child(table_header_num().text("延迟"))
                    .child(table_header_num().text("流量"))
                    .child(table_header().text("状态")),
            ))
            .child(table_body().child(
                table_row()
                    .child(table_cell().text("HK-01"))
                    .child(table_cell().text("香港"))
                    .child(table_cell_num().text("42 ms"))
                    .child(table_cell_num().text("1.2 GB"))
                    .child(table_cell().child(badge("正常", BadgeTone::Success, BadgeFill::Soft))),
            )),
        el(
            "table",
            &["f-table"],
            &[],
            vec![
                el(
                    "thead",
                    &[],
                    &[],
                    vec![el(
                        "tr",
                        &[],
                        &[],
                        vec![
                            el("th", &[], &[], vec![text("节点")]),
                            el("th", &[], &[], vec![text("区域")]),
                            el("th", &["is-num"], &[], vec![text("延迟")]),
                            el("th", &["is-num"], &[], vec![text("流量")]),
                            el("th", &[], &[], vec![text("状态")]),
                        ],
                    )],
                ),
                el(
                    "tbody",
                    &[],
                    &[],
                    vec![el(
                        "tr",
                        &[],
                        &[],
                        vec![
                            el("td", &[], &[], vec![text("HK-01")]),
                            el("td", &[], &[], vec![text("香港")]),
                            el("td", &["is-num"], &[], vec![text("42 ms")]),
                            el("td", &["is-num"], &[], vec![text("1.2 GB")]),
                            el(
                                "td",
                                &[],
                                &[],
                                vec![el(
                                    "span",
                                    &["f-badge", "f-badge--success"],
                                    &[],
                                    vec![text("正常")],
                                )],
                            ),
                        ],
                    )],
                ),
            ],
        ),
    );
}

// ---------------------------------------------------------------------------
// demo `#shells`
// ---------------------------------------------------------------------------

#[test]
fn shells_section_components_match_demo() {
    // 详情弹窗
    assert_demo_instance(
        detail_modal()
            .child(
                detail_head()
                    .child(detail_title("节点详情").child(detail_source("· CF")))
                    .child(detail_close()),
            )
            .child(detail_media().text("地图 / 媒体区域"))
            .child(
                detail_grid()
                    .child(
                        detail_col().child(
                            detail_card()
                                .child(detail_section("基本信息"))
                                .child(
                                    detail_item()
                                        .child(detail_label("IP"))
                                        .child(detail_value("104.16.0.0")),
                                )
                                .child(
                                    detail_item()
                                        .child(detail_label("城市"))
                                        .child(detail_value("Shanghai")),
                                ),
                        ),
                    )
                    .child(
                        detail_col().child(
                            detail_card()
                                .child(detail_section("风险"))
                                .child(
                                    detail_item()
                                        .child(detail_label("欺诈分"))
                                        .child(detail_value("12")),
                                )
                                .child(detail_item().child(detail_label("等级")).child(badge(
                                    "Very Low",
                                    BadgeTone::VeryLow,
                                    BadgeFill::Solid,
                                ))),
                        ),
                    ),
            ),
        el(
            "div",
            &["f-detail-modal"],
            &[],
            vec![
                el(
                    "div",
                    &["f-detail-head"],
                    &[],
                    vec![
                        el(
                            "h3",
                            &["f-detail-title"],
                            &[],
                            vec![
                                text("节点详情"),
                                el("span", &["f-detail-source"], &[], vec![text("· CF")]),
                            ],
                        ),
                        el(
                            "button",
                            &["f-detail-close"],
                            &[("type", "button"), ("aria-label", "关闭")],
                            vec![text("✕")],
                        ),
                    ],
                ),
                el(
                    "div",
                    &["f-detail-media"],
                    &[],
                    vec![text("地图 / 媒体区域")],
                ),
                el(
                    "div",
                    &["f-detail-grid"],
                    &[],
                    vec![
                        el(
                            "div",
                            &["f-detail-col"],
                            &[],
                            vec![el(
                                "div",
                                &["f-detail-card"],
                                &[],
                                vec![
                                    el("div", &["f-detail-section"], &[], vec![text("基本信息")]),
                                    el(
                                        "div",
                                        &["f-detail-item"],
                                        &[],
                                        vec![
                                            el("span", &["f-detail-label"], &[], vec![text("IP")]),
                                            el(
                                                "span",
                                                &["f-detail-value"],
                                                &[],
                                                vec![text("104.16.0.0")],
                                            ),
                                        ],
                                    ),
                                    el(
                                        "div",
                                        &["f-detail-item"],
                                        &[],
                                        vec![
                                            el(
                                                "span",
                                                &["f-detail-label"],
                                                &[],
                                                vec![text("城市")],
                                            ),
                                            el(
                                                "span",
                                                &["f-detail-value"],
                                                &[],
                                                vec![text("Shanghai")],
                                            ),
                                        ],
                                    ),
                                ],
                            )],
                        ),
                        el(
                            "div",
                            &["f-detail-col"],
                            &[],
                            vec![el(
                                "div",
                                &["f-detail-card"],
                                &[],
                                vec![
                                    el("div", &["f-detail-section"], &[], vec![text("风险")]),
                                    el(
                                        "div",
                                        &["f-detail-item"],
                                        &[],
                                        vec![
                                            el(
                                                "span",
                                                &["f-detail-label"],
                                                &[],
                                                vec![text("欺诈分")],
                                            ),
                                            el(
                                                "span",
                                                &["f-detail-value"],
                                                &[],
                                                vec![text("12")],
                                            ),
                                        ],
                                    ),
                                    el(
                                        "div",
                                        &["f-detail-item"],
                                        &[],
                                        vec![
                                            el(
                                                "span",
                                                &["f-detail-label"],
                                                &[],
                                                vec![text("等级")],
                                            ),
                                            el(
                                                "span",
                                                &[
                                                    "f-badge",
                                                    "f-badge--solid",
                                                    "f-badge--verylow",
                                                ],
                                                &[],
                                                vec![text("Very Low")],
                                            ),
                                        ],
                                    ),
                                ],
                            )],
                        ),
                    ],
                ),
            ],
        ),
    );

    // 分栏
    assert_demo_instance(
        split()
            .child(split_media().text("媒体 / 地图"))
            .child(split_content().child(detail_section("地区与代理"))),
        el(
            "div",
            &["f-split"],
            &[],
            vec![
                el("div", &["f-split__media"], &[], vec![text("媒体 / 地图")]),
                el(
                    "div",
                    &["f-split__content"],
                    &[],
                    vec![el(
                        "div",
                        &["f-detail-section"],
                        &[],
                        vec![text("地区与代理")],
                    )],
                ),
            ],
        ),
    );

    // 帮助 / 文档
    assert_demo_instance(
        help()
            .child(
                help_summary(false)
                    .child(Element::new("strong").text("提示："))
                    .text("这里是帮助摘要说明文本，中性下陷底。"),
            )
            .child(help_summary(true).text("警告摘要：琥珀色底，用于注意事项。"))
            .child(help_title("使用指南"))
            .child(help_grid().child(
                help_card()
                    .child(Element::new("h4").text("卡片一"))
                    .child(Element::new("p").text("说明文字，双列排布。")),
            ))
            .child(help_list().child(
                help_example()
                    .child(Element::new("h4").text("示例路径"))
                    .child(Element::new("pre").text("/vless://uuid@host:443?security=tls")),
            )),
        el(
            "div",
            &["f-help"],
            &[],
            vec![
                el(
                    "div",
                    &["f-help-summary"],
                    &[],
                    vec![
                        el("strong", &[], &[], vec![text("提示：")]),
                        text("这里是帮助摘要说明文本，中性下陷底。"),
                    ],
                ),
                el(
                    "div",
                    &["f-help-summary", "is-warning"],
                    &[],
                    vec![text("警告摘要：琥珀色底，用于注意事项。")],
                ),
                el("div", &["f-help-title"], &[], vec![text("使用指南")]),
                el(
                    "div",
                    &["f-help-grid"],
                    &[],
                    vec![el(
                        "div",
                        &["f-help-card"],
                        &[],
                        vec![
                            el("h4", &[], &[], vec![text("卡片一")]),
                            el("p", &[], &[], vec![text("说明文字，双列排布。")]),
                        ],
                    )],
                ),
                el(
                    "div",
                    &["f-help-list"],
                    &[],
                    vec![el(
                        "div",
                        &["f-help-example"],
                        &[],
                        vec![
                            el("h4", &[], &[], vec![text("示例路径")]),
                            el(
                                "pre",
                                &[],
                                &[],
                                vec![text("/vless://uuid@host:443?security=tls")],
                            ),
                        ],
                    )],
                ),
            ],
        ),
    );
}

// ---------------------------------------------------------------------------
// demo `#terminal`
// ---------------------------------------------------------------------------

#[test]
fn terminal_section_components_match_demo() {
    assert_demo_instance(
        logs()
            .child(logs_line("[12:30:41] INFO  connected 104.16.0.0:443"))
            .child(logs_line("[12:30:42] WARN  high latency 812ms"))
            .child(logs_line("[12:30:43] INFO  fallback → socks5")),
        el(
            "div",
            &["f-logs"],
            &[],
            vec![
                el(
                    "div",
                    &["f-logs__line"],
                    &[],
                    vec![text("[12:30:41] INFO  connected 104.16.0.0:443")],
                ),
                el(
                    "div",
                    &["f-logs__line"],
                    &[],
                    vec![text("[12:30:42] WARN  high latency 812ms")],
                ),
                el(
                    "div",
                    &["f-logs__line"],
                    &[],
                    vec![text("[12:30:43] INFO  fallback → socks5")],
                ),
            ],
        ),
    );

    assert_demo_instance(
        qr().child(qr_caption("订阅二维码（仅外框）")),
        el(
            "div",
            &["f-qr"],
            &[],
            vec![el(
                "div",
                &["f-qr__caption"],
                &[],
                vec![text("订阅二维码（仅外框）")],
            )],
        ),
    );

    assert_demo_instance(
        copy_progress(btn(
            BtnTone::Primary,
            BtnSize::Default,
            BtnShape::Default,
            BtnState::Default,
        ))
        .style("--f-copy-progress:65%")
        .text("复制中… 65%"),
        el(
            "button",
            &["f-btn", "f-btn--primary", "f-copy"],
            &[],
            vec![text("复制中… 65%")],
        )
        .with_style(&["--f-copy-progress"]),
    );
}

// ---------------------------------------------------------------------------
// demo `#empty`
// ---------------------------------------------------------------------------

#[test]
fn empty_section_components_match_demo() {
    assert_demo_instance(
        empty()
            .child(spinner())
            .child(Element::new("p").text("加载中…")),
        el(
            "div",
            &["f-empty"],
            &[],
            vec![
                el("div", &["f-spinner"], &[], vec![]),
                el("p", &[], &[], vec![text("加载中…")]),
            ],
        ),
    );

    assert_demo_instance(
        empty()
            .child(empty_icon().child(
                Element::new("svg")
                    .attr("viewBox", "0 0 24 24")
                    .attr("fill", "none")
                    .attr("stroke", "currentColor")
                    .attr("stroke-width", "2")
                    .attr("stroke-linecap", "round")
                    .child(Element::new("circle").attr("cx", "11").attr("cy", "11").attr("r", "7"))
                    .child(Element::new("path").attr("d", "M20 20l-3.2-3.2")),
            ))
            .child(empty_title("还没有适配器"))
            .child(empty_desc().text("点击下方按钮重新读取网络适配器。"))
            .child(
                Element::new("ul")
                    .child(Element::new("li").text("首次使用需要以管理员身份运行"))
                    .child(Element::new("li").text("列表会自动记住上次的排序方式")),
            )
            .child(
                empty_actions()
                    .child(
                        btn(
                            BtnTone::Primary,
                            BtnSize::Sm,
                            BtnShape::Default,
                            BtnState::Default,
                        )
                        .attr("type", "button")
                        .text("重新读取"),
                    )
                    .child(
                        btn(
                            BtnTone::Ghost,
                            BtnSize::Sm,
                            BtnShape::Default,
                            BtnState::Default,
                        )
                        .attr("type", "button")
                        .text("查看说明"),
                    ),
            ),
        el(
            "div",
            &["f-empty"],
            &[],
            vec![
                el(
                    "div",
                    &["f-empty__icon"],
                    &[],
                    vec![el(
                        "svg",
                        &[],
                        &[
                            ("viewBox", "0 0 24 24"),
                            ("fill", "none"),
                            ("stroke", "currentColor"),
                            ("stroke-width", "2"),
                            ("stroke-linecap", "round"),
                        ],
                        vec![
                            el("circle", &[], &[("cx", "11"), ("cy", "11"), ("r", "7")], vec![]),
                            el("path", &[], &[("d", "M20 20l-3.2-3.2")], vec![]),
                        ],
                    )],
                ),
                el("div", &["f-empty__title"], &[], vec![text("还没有适配器")]),
                el(
                    "p",
                    &["f-empty__desc"],
                    &[],
                    vec![text("点击下方按钮重新读取网络适配器。")],
                ),
                el(
                    "ul",
                    &[],
                    &[],
                    vec![
                        el("li", &[], &[], vec![text("首次使用需要以管理员身份运行")]),
                        el("li", &[], &[], vec![text("列表会自动记住上次的排序方式")]),
                    ],
                ),
                el(
                    "div",
                    &["f-empty__actions"],
                    &[],
                    vec![
                        el(
                            "button",
                            &["f-btn", "f-btn--primary", "f-btn--sm"],
                            &[("type", "button")],
                            vec![text("重新读取")],
                        ),
                        el(
                            "button",
                            &["f-btn", "f-btn--ghost", "f-btn--sm"],
                            &[("type", "button")],
                            vec![text("查看说明")],
                        ),
                    ],
                ),
            ],
        ),
    );

    // 骨架屏
    assert_demo_instance(skeleton(false), el("div", &["f-skeleton"], &[], vec![]));
    assert_demo_instance(
        skeleton(true),
        el("div", &["f-skeleton", "f-skeleton--circle"], &[], vec![]),
    );
}

// ---------------------------------------------------------------------------
// demo `#utils`
// ---------------------------------------------------------------------------

#[test]
fn utils_section_components_match_demo() {
    assert_demo_instance(
        row()
            .class("f-between")
            .child(strong("两端对齐（f-row f-between）"))
            .child(muted("次要文字")),
        el(
            "div",
            &["f-row", "f-between"],
            &[],
            vec![
                el(
                    "span",
                    &["f-strong"],
                    &[],
                    vec![text("两端对齐（f-row f-between）")],
                ),
                el("span", &["f-muted"], &[], vec![text("次要文字")]),
            ],
        ),
    );
    assert_demo_instance(divider(), el("div", &["f-divider"], &[], vec![]));
    assert_demo_instance(
        row()
            .class("f-between")
            .child(ellipsis("很长的文字会被省略号截断，不会把布局撑破").style("max-width:220px"))
            .child(num("1,234,567.89").class("f-strong")),
        el(
            "div",
            &["f-row", "f-between"],
            &[],
            vec![
                el(
                    "span",
                    &["f-ellipsis"],
                    &[],
                    vec![text("很长的文字会被省略号截断，不会把布局撑破")],
                )
                .with_style(&["max-width"]),
                el(
                    "span",
                    &["f-num", "f-strong"],
                    &[],
                    vec![text("1,234,567.89")],
                ),
            ],
        ),
    );
    assert_demo_instance(body(), el("body", &["f-body"], &[], vec![]));
    assert_demo_instance(
        mono("is-loading"),
        el("span", &["f-mono"], &[], vec![text("is-loading")]),
    );
    assert_demo_instance(grow(), el("div", &["f-grow"], &[], vec![]));
    assert_demo_instance(
        form_row()
            .child(label("总流量"))
            .child(Element::new("input").class("f-input").attr("value", "100 GB")),
        el(
            "div",
            &["f-form-row"],
            &[],
            vec![
                el("label", &["f-label"], &[], vec![text("总流量")]),
                el("input", &["f-input"], &[("value", "100 GB")], vec![]),
            ],
        ),
    );
}

// ---------------------------------------------------------------------------
// demo `#shell` / `#workspace` 里的底栏与面板组件
// ---------------------------------------------------------------------------

#[test]
fn shell_and_workspace_p7_components_match_demo() {
    assert_demo_instance(
        workspace(PaneSide::Right),
        el("div", &["f-workspace"], &[], vec![]),
    );
    assert_demo_instance(pane(), el("aside", &["f-pane"], &[], vec![]));
    assert_demo_instance(
        pane_bare(),
        el("section", &["f-pane", "f-pane--bare"], &[], vec![]),
    );
    assert_demo_instance(
        pane_head("适配器设置"),
        el("div", &["f-pane__head"], &[], vec![text("适配器设置")]),
    );
    assert_demo_instance(pane_body(), el("div", &["f-pane__body"], &[], vec![]));
    assert_demo_instance(
        pane_foot().child(
            btn(
                BtnTone::Primary,
                BtnSize::Default,
                BtnShape::Block,
                BtnState::Default,
            )
            .attr("type", "button")
            .text("应用设置"),
        ),
        el(
            "div",
            &["f-pane__foot"],
            &[],
            vec![el(
                "button",
                &["f-btn", "f-btn--primary", "f-btn--block"],
                &[("type", "button")],
                vec![text("应用设置")],
            )],
        ),
    );
    assert_demo_instance(
        amount_row().child(amount("¥ 1,234.56")),
        el(
            "div",
            &["f-amount-row"],
            &[],
            vec![el("span", &["f-amount"], &[], vec![text("¥ 1,234.56")])],
        ),
    );
    assert_demo_instance(
        detail("现金 ¥1,000.00 · 券 ¥234.56 · 12:30 更新", StatTone::Default),
        el(
            "div",
            &["f-detail"],
            &[],
            vec![text("现金 ¥1,000.00 · 券 ¥234.56 · 12:30 更新")],
        ),
    );
    assert_demo_instance(actions(), el("div", &["f-actions"], &[], vec![]));
    assert_demo_instance(spinner_sm(), el("span", &["f-spinner--sm"], &[], vec![]));
    assert_demo_instance(dot_ver(), el("span", &["f-dot-ver"], &[], vec![]));
}

