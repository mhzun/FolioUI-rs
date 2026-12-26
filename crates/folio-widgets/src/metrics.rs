//! 数值网格：`f-metrics` 容器与 `f-metric` 三列（标签 / 数值 / 标记）。

use crate::badge::{tag_pill_classes, TagPillTone};
use crate::element::Element;

/// 数值网格排布。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetricsLayout {
    /// 多列网格：`f-metrics`
    Grid,
    /// 单列堆叠：`f-metrics f-metrics--stack`
    Stack,
}

impl MetricsLayout {
    /// 全部排布。
    pub const ALL: [Self; 2] = [Self::Grid, Self::Stack];

    /// 排布修饰类名。
    pub(crate) fn class(self) -> Option<&'static str> {
        match self {
            Self::Grid => None,
            Self::Stack => Some("f-metrics--stack"),
        }
    }
}

/// 数值网格：`<div class="f-metrics">…</div>`（demo `#metrics`）。
///
/// 堆叠：`<div class="f-metrics f-metrics--stack">…</div>`（demo `#workspace`）。
pub fn metrics(layout: MetricsLayout) -> Element {
    let element = Element::new("div").class("f-metrics");
    match layout.class() {
        Some(class) => element.class(class),
        None => element,
    }
}

/// 单条数值：
/// `<div class="f-metric"><span class="f-metric__label">IPv4</span><span class="f-metric__value">35</span><span class="f-metric__tag f-tag-pill f-tag-pill--auto">自动</span></div>`
/// （demo `#workspace`）。
///
/// `tag` 为 `Some((语义, 文本))` 时第三列是 `f-metric__tag` + 标签胶囊；`None` 时只有前两列。
pub fn metric(label: &str, value: &str, tag: Option<(TagPillTone, &str)>) -> Element {
    let element = Element::new("div")
        .class("f-metric")
        .child(Element::new("span").class("f-metric__label").text(label))
        .child(Element::new("span").class("f-metric__value").text(value));
    match tag {
        Some((tone, text)) => element.child(
            Element::new("span")
                .class("f-metric__tag")
                .classes(&tag_pill_classes(tone))
                .text(text),
        ),
        None => element,
    }
}
