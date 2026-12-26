//! 进度条：`f-progress` 全变体（细条 / 语义色 / 条纹 / 不确定 / 分段配额）。
//!
//! 构造器照抄 `reference/demo-index.html` 的「进度」一节；控制器函数等价原版
//! `Folio.progress.*`（`set` / `segment` / `segments` / `indeterminate`），
//! 写的是同一组自定义属性：`--f-progress-value`、`--f-seg-from`、`--f-seg-w`。

use folio_style::{NodeId, Tree};

use crate::element::Element;
use crate::format::to_fixed;

/// 进度条语义色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressTone {
    /// 品牌渐变（默认，不加修饰类）
    Default,
    /// 成功：`f-progress--success`
    Success,
    /// 信息：`f-progress--info`
    Info,
    /// 警示：`f-progress--warn`
    Warn,
    /// 危险：`f-progress--danger`
    Danger,
}

impl ProgressTone {
    /// 全部语义色。
    pub const ALL: [Self; 5] = [
        Self::Default,
        Self::Success,
        Self::Info,
        Self::Warn,
        Self::Danger,
    ];

    /// 追加在 `f-progress` 之后的语义类。
    pub(crate) fn class(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Success => Some("f-progress--success"),
            Self::Info => Some("f-progress--info"),
            Self::Warn => Some("f-progress--warn"),
            Self::Danger => Some("f-progress--danger"),
        }
    }
}

/// 进度条形态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressMode {
    /// 普通细条（默认，不加修饰类）
    Bar,
    /// 条纹流动：`f-progress--striped`
    Striped,
    /// 不确定进度：`f-progress--indeterminate`
    Indeterminate,
    /// 分段配额条：`f-progress--seg`
    Seg,
    /// 紧凑分段配额条：`f-progress--seg f-progress--compact`
    SegCompact,
}

impl ProgressMode {
    /// 全部形态。
    pub const ALL: [Self; 5] = [
        Self::Bar,
        Self::Striped,
        Self::Indeterminate,
        Self::Seg,
        Self::SegCompact,
    ];

    /// 追加在语义类之后的形态类。
    pub(crate) fn classes(self) -> &'static [&'static str] {
        match self {
            Self::Bar => &[],
            Self::Striped => &["f-progress--striped"],
            Self::Indeterminate => &["f-progress--indeterminate"],
            Self::Seg => &["f-progress--seg"],
            Self::SegCompact => &["f-progress--seg", "f-progress--compact"],
        }
    }
}

/// 分段配额条里一段的配色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressSegColor {
    /// 绿：`f-progress__seg--green`
    Green,
    /// 蓝：`f-progress__seg--blue`
    Blue,
    /// 琥珀：`f-progress__seg--amber`
    Amber,
    /// 紫：`f-progress__seg--violet`
    Violet,
    /// 灰：`f-progress__seg--gray`
    Gray,
}

impl ProgressSegColor {
    /// 全部配色。
    pub const ALL: [Self; 5] = [
        Self::Green,
        Self::Blue,
        Self::Amber,
        Self::Violet,
        Self::Gray,
    ];

    /// 追加在 `f-progress__seg` 之后的配色类。
    pub(crate) fn class(self) -> &'static str {
        match self {
            Self::Green => "f-progress__seg--green",
            Self::Blue => "f-progress__seg--blue",
            Self::Amber => "f-progress__seg--amber",
            Self::Violet => "f-progress__seg--violet",
            Self::Gray => "f-progress__seg--gray",
        }
    }
}

/// 进度条：`<div class="f-progress f-progress--warn f-progress--striped">…</div>`。
///
/// class 顺序固定为 `f-progress` → 语义 → 形态，与 demo 一致。
pub fn progress(tone: ProgressTone, mode: ProgressMode) -> Element {
    let mut element = Element::new("div").class("f-progress");
    if let Some(class) = tone.class() {
        element = element.class(class);
    }
    element.classes(mode.classes())
}

/// 进度条头部信息行：`<div class="f-progress__meta">`（左标签 + 右数值）。
pub fn progress_meta() -> Element {
    Element::new("div").class("f-progress__meta")
}

/// 进度条标签：`<span class="f-progress__label">模型目录加载</span>`。
pub fn progress_label(text: &str) -> Element {
    Element::new("span").class("f-progress__label").text(text)
}

/// 进度条数值：`<span class="f-progress__value">62%</span>`。
pub fn progress_value(text: &str) -> Element {
    Element::new("span").class("f-progress__value").text(text)
}

/// 进度条轨道：`<div class="f-progress__track">`。
pub fn progress_track() -> Element {
    Element::new("div").class("f-progress__track")
}

/// 进度条填充：`<div class="f-progress__fill" style="--f-progress-value:62%"></div>`。
///
/// 宽度由自定义属性 `--f-progress-value` 决定，用 [`set_progress`] 或 `.style()` 写。
pub fn progress_fill() -> Element {
    Element::new("div").class("f-progress__fill")
}

/// 分段配额条的一段：`<div class="f-progress__seg f-progress__seg--green" style="--f-seg-w:12%"></div>`。
pub fn progress_seg(color: ProgressSegColor) -> Element {
    Element::new("div")
        .class("f-progress__seg")
        .class(color.class())
}

/// 分段配额条的中心文案：`<div class="f-progress__center">65%</div>`。
pub fn progress_center(text: &str) -> Element {
    Element::new("div").class("f-progress__center").text(text)
}

/// 等价 `Folio.progress.set(el, value, max = 100)`：写 `--f-progress-value` 与 `aria-valuenow`，
/// 返回实际百分比。
///
/// `max <= 0` 时百分比为 0；百分比夹在 `[0, 100]`；`--f-progress-value` 保留 2 位小数，
/// `aria-valuenow` 取四舍五入（并列进位，与 `Math.round` 一致）。
pub fn set_progress(tree: &mut Tree, node: NodeId, value: f64, max: f64) -> f64 {
    if node >= tree.len() {
        return 0.0;
    }
    let percent = if max > 0.0 {
        ((value / max) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    let percent = if percent.is_nan() { 0.0 } else { percent };
    tree.set_inline_property(
        node,
        "--f-progress-value",
        &format!("{}%", to_fixed(percent, 2)),
    );
    tree.set_attr(node, "aria-valuenow", &format!("{}", (percent + 0.5).floor()));
    percent
}

/// 等价 `Folio.progress.segment(el, from, width)`：写 `--f-seg-from` / `--f-seg-w`（3 位小数）。
pub fn set_segment(tree: &mut Tree, node: NodeId, from: f64, width: f64) {
    if node >= tree.len() {
        return;
    }
    let from = sanitize(from);
    let width = sanitize(width);
    tree.set_inline_property(node, "--f-seg-from", &format!("{}%", to_fixed(from, 3)));
    tree.set_inline_property(node, "--f-seg-w", &format!("{}%", to_fixed(width, 3)));
}

/// `Number(x) || 0` 再夹到非负。
fn sanitize(value: f64) -> f64 {
    if value.is_nan() || value < 0.0 {
        0.0
    } else {
        value
    }
}

/// `Folio.progress.segments` 里的一项：某一段的宽度（百分比）与可选起点。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    /// 宽度（百分比）
    pub value: f64,
    /// 起点（百分比）；`None` 时首尾相接
    pub from: Option<f64>,
}

impl Segment {
    /// 只给宽度、起点自动首尾相接的一段。
    pub fn new(value: f64) -> Self {
        Self { value, from: None }
    }

    /// 显式给起点的一段。
    pub fn at(from: f64, value: f64) -> Self {
        Self {
            value,
            from: Some(from),
        }
    }
}

/// 等价 `Folio.progress.segments(container, items)`：给容器里所有 `.f-progress__seg`
/// 依次写起点与宽度，缺省起点时首尾相接。
pub fn set_segments(tree: &mut Tree, container: NodeId, items: &[Segment]) {
    if container >= tree.len() {
        return;
    }
    let segs = descendants_with_class(tree, container, "f-progress__seg");
    let mut cursor = 0.0f64;
    for (index, node) in segs.into_iter().enumerate() {
        let item = items.get(index).copied().unwrap_or(Segment {
            value: 0.0,
            from: None,
        });
        let width = sanitize(item.value);
        let from = item.from.map_or(cursor, sanitize);
        set_segment(tree, node, from, width);
        cursor += width;
    }
}

/// 等价 `Folio.progress.indeterminate(el, on = true)`：切 `f-progress--indeterminate`。
pub fn set_indeterminate(tree: &mut Tree, node: NodeId, on: bool) {
    if node >= tree.len() || !tree.is_element(node) {
        return;
    }
    let classes = &mut tree.node_mut(node).classes;
    let exists = classes.iter().any(|class| class == "f-progress--indeterminate");
    if on && !exists {
        classes.push("f-progress--indeterminate".to_string());
    } else if !on && exists {
        classes.retain(|class| class != "f-progress--indeterminate");
    }
}

/// 元素下所有带指定 class 的后代（不含自身，按文档顺序）。
fn descendants_with_class(tree: &Tree, root: NodeId, class: &str) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack: Vec<NodeId> = tree.children(root).iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        if tree.is_element(id) && tree.has_class(id, class) {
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
    use crate::element::mount;

    /// 读回节点的内联自定义属性值（token 串）。
    fn inline_value(tree: &Tree, node: NodeId, property: &str) -> Option<String> {
        tree.node(node)
            .inline_style
            .iter()
            .find(|declaration| declaration.property == property)
            .map(|declaration| folio_css::to_text(&declaration.value))
    }

    /// 读回内联百分比属性的数值（token 串会被词法器规范化，数值不变）。
    fn inline_percent(tree: &Tree, node: NodeId, property: &str) -> Option<f64> {
        inline_value(tree, node, property)?
            .trim_end_matches('%')
            .parse::<f64>()
            .ok()
    }

    #[test]
    fn set_progress_writes_value_and_aria() {
        let mut tree = Tree::new();
        let root = mount(&mut tree, progress(ProgressTone::Default, ProgressMode::Bar));
        let percent = set_progress(&mut tree, root, 62.0, 100.0);
        assert!((percent - 62.0).abs() < 1e-9);
        let written = inline_percent(&tree, root, "--f-progress-value").unwrap_or_default();
        assert!((written - 62.0).abs() < 1e-9);
        assert_eq!(tree.attr(root, "aria-valuenow"), Some("62"));
    }

    #[test]
    fn set_progress_clamps_and_rounds_like_javascript() {
        let mut tree = Tree::new();
        let root = mount(&mut tree, progress(ProgressTone::Default, ProgressMode::Bar));
        assert_eq!(set_progress(&mut tree, root, 500.0, 100.0), 100.0);
        assert_eq!(set_progress(&mut tree, root, -5.0, 100.0), 0.0);
        assert_eq!(set_progress(&mut tree, root, 1.0, 0.0), 0.0);
        set_progress(&mut tree, root, 62.5, 100.0);
        assert_eq!(tree.attr(root, "aria-valuenow"), Some("63"));
    }

    #[test]
    fn segments_chain_from_cursor() {
        let mut tree = Tree::new();
        let track = progress_track()
            .child(progress_seg(ProgressSegColor::Green))
            .child(progress_seg(ProgressSegColor::Blue))
            .child(progress_seg(ProgressSegColor::Amber));
        let root = mount(&mut tree, track);
        set_segments(
            &mut tree,
            root,
            &[Segment::new(12.0), Segment::new(38.0), Segment::at(50.0, 15.0)],
        );
        let segs = descendants_with_class(&tree, root, "f-progress__seg");
        let value = |node: NodeId, property: &str| {
            inline_percent(&tree, node, property).unwrap_or_default()
        };
        assert!((value(segs[0], "--f-seg-from") - 0.0).abs() < 1e-9);
        assert!((value(segs[0], "--f-seg-w") - 12.0).abs() < 1e-9);
        assert!((value(segs[1], "--f-seg-from") - 12.0).abs() < 1e-9);
        assert!((value(segs[1], "--f-seg-w") - 38.0).abs() < 1e-9);
        assert!((value(segs[2], "--f-seg-from") - 50.0).abs() < 1e-9);
        assert!((value(segs[2], "--f-seg-w") - 15.0).abs() < 1e-9);
    }

    #[test]
    fn indeterminate_toggles_class() {
        let mut tree = Tree::new();
        let root = mount(&mut tree, progress(ProgressTone::Default, ProgressMode::Bar));
        set_indeterminate(&mut tree, root, true);
        assert!(tree.has_class(root, "f-progress--indeterminate"));
        set_indeterminate(&mut tree, root, true);
        assert_eq!(
            tree.node(root)
                .classes
                .iter()
                .filter(|class| class.as_str() == "f-progress--indeterminate")
                .count(),
            1
        );
        set_indeterminate(&mut tree, root, false);
        assert!(!tree.has_class(root, "f-progress--indeterminate"));
    }
}
