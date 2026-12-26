//! 文本测量与最终排版。
//!
//! 测量与最终排版走同一个 [`TextEngine`] 实例（它内部带 LRU 缓存）。
//!
//! - **测量**：文本节点是 taffy 叶子，在 `compute_layout_with_measure` 的回调里按
//!   `known_dimensions` / `available_space` 决定可用宽度（`Definite(w)` → `Some(w)`，
//!   `MinContent` / `MaxContent` → `None` 表示不换行）。
//! - **最终排版**：taffy 布局完成后用最终内容盒宽度与 `text-align` 再排一次，
//!   结果存进 [`LayoutNode::text`]，文本块原点取内容盒原点（对齐偏移在 `TextLayout` 内部）。
//!
//! 文本样式取自**父元素**的计算样式（继承链上的 DOM 父节点）；伪元素的文本取自它自己的
//! `content`。`white-space: nowrap | pre` 不换行；`text-overflow: ellipsis` + `nowrap` 截成一行。

use folio_style::computed::{LineHeight as StyleLineHeight, TextAlign, TextOverflow, WhiteSpace};
use folio_style::{ComputedStyle, NodeId, StyledNode, Tree};
use folio_text::{
    LineHeight as TextLineHeight, TextAlign as TextTextAlign, TextEngine, TextStyleSpec,
};
use taffy::{
    compute_leaf_layout, AvailableSpace, Baselines, LayoutInput, LayoutOutput, ResolveOrZero, Size,
    Style,
};

use crate::inline::{layout_ifc, AtomicInfo, Ifc, IfcInput};
use crate::tree::FLAG_IFC;
use crate::{default_style, LayoutId, LayoutKind, LayoutNode};

/// 节点的文本内容与它对应的计算样式；不带文本的节点返回 `None`。
pub(crate) fn text_source<'a>(
    kind: LayoutKind,
    source: NodeId,
    tree: &'a Tree,
    styled: &'a [StyledNode],
) -> Option<(&'a str, &'a ComputedStyle)> {
    match kind {
        LayoutKind::Text => {
            if source >= tree.len() {
                return None;
            }
            let text = tree.node(source).text.as_str();
            // 继承链：DOM 父元素的样式（`display: contents` 的中间元素也参与继承）。
            let style = tree
                .parent(source)
                .and_then(|parent| styled.get(parent))
                .map(|entry| &entry.style)
                .or_else(|| styled.get(source).map(|entry| &entry.style))
                .unwrap_or_else(|| default_style());
            Some((text, style))
        }
        LayoutKind::Before | LayoutKind::After => {
            let entry = styled.get(source)?;
            let style = match kind {
                LayoutKind::Before => entry.before.as_deref(),
                _ => entry.after.as_deref(),
            }?;
            let content = style.content.as_deref()?;
            // 空 content 不产生行盒（与浏览器一致），盒子仍然生成。
            if content.is_empty() {
                return None;
            }
            Some((content, style))
        }
        LayoutKind::Placeholder => {
            let style = styled.get(source)?.placeholder.as_deref()?;
            let text = folio_style::form::placeholder_text(tree, source)?;
            Some((text, style))
        }
        LayoutKind::SwatchWrapper | LayoutKind::Swatch | LayoutKind::Element => None,
    }
}

/// 计算样式 → 文本引擎的样式规格。
pub(crate) fn text_spec(style: &ComputedStyle) -> TextStyleSpec {
    TextStyleSpec {
        families: style.font_families.clone(),
        size: style.font_size,
        weight: style.font_weight,
        italic: style.font_italic,
        color: style.color,
        letter_spacing: style.letter_spacing,
        line_height: match style.line_height {
            StyleLineHeight::Normal => TextLineHeight::Normal,
            StyleLineHeight::Multiplier(multiplier) => TextLineHeight::Multiplier(multiplier),
            StyleLineHeight::Px(px) => TextLineHeight::Px(px),
        },
        tabular_nums: style.font_tabular,
    }
}

/// 不换行（`nowrap` / `pre`）。
fn no_wrap(style: &ComputedStyle) -> bool {
    matches!(style.white_space, WhiteSpace::NoWrap | WhiteSpace::Pre)
}

/// 单行省略号截断。
fn max_lines(style: &ComputedStyle) -> Option<usize> {
    if style.text_overflow == TextOverflow::Ellipsis && style.white_space == WhiteSpace::NoWrap {
        Some(1)
    } else {
        None
    }
}

fn align(style: &ComputedStyle) -> TextTextAlign {
    match style.text_align {
        TextAlign::Center => TextTextAlign::Center,
        TextAlign::End | TextAlign::Right => TextTextAlign::Right,
        TextAlign::Start | TextAlign::Left | TextAlign::Justify => TextTextAlign::Left,
    }
}

/// 测量阶段的可用宽度：已知尺寸优先，其次是确定的可用空间；固有尺寸（min / max-content）不换行。
fn measure_width(
    known: Option<f32>,
    available: AvailableSpace,
    style: &ComputedStyle,
) -> Option<f32> {
    if no_wrap(style) {
        return None;
    }
    let width = known.or(match available {
        AvailableSpace::Definite(width) => Some(width),
        AvailableSpace::MinContent | AvailableSpace::MaxContent => None,
    })?;
    width.is_finite().then(|| width.max(0.0))
}

/// 最终排版阶段的对齐盒宽 / 省略号上限：始终给出内容盒宽度。
///
/// 不换行的文本走 [`TextEngine::layout_nowrap`]，盒宽只用于对齐与省略号，不会触发换行。
fn final_width(content_width: f32) -> Option<f32> {
    content_width.is_finite().then(|| content_width.max(0.0))
}

/// 文本节点的首行基线（相对节点边框盒顶部）。
///
/// IFC 最终排版期（phase 3）文本尚未定稿，原子行内盒推导基线时按 taffy 度量现算；
/// 与 [`crate::engine::final_text`] 用同一套参数，结果一致。
pub(crate) fn text_baseline(
    kind: LayoutKind,
    source: NodeId,
    content_width: f32,
    inset_top: f32,
    tree: &Tree,
    styled: &[StyledNode],
    engine: &mut TextEngine,
) -> Option<f32> {
    let (text, css) = text_source(kind, source, tree, styled)?;
    let spec = text_spec(css);
    let width = final_width(content_width);
    let lines = max_lines(css);
    let layout = if no_wrap(css) {
        engine.layout_nowrap(text, &spec, width, align(css), lines)
    } else {
        engine.layout(text, &spec, width, align(css), lines)
    };
    Some(inset_top + layout.baseline())
}

/// taffy 的 measure 回调：叶子节点的全部盒模型计算交给 [`compute_leaf_layout`]，
/// 这里只负责给出内容尺寸并回填首行 / 末行基线。
pub(crate) fn measure_leaf(
    inputs: LayoutInput,
    taffy_style: &Style,
    source: Option<(&str, &ComputedStyle)>,
    engine: &mut TextEngine,
) -> LayoutOutput {
    let Some((text, css)) = source else {
        return compute_leaf_layout(inputs, taffy_style, |_, _| 0.0, |_, _| Size::ZERO);
    };
    let spec = text_spec(css);
    let lines = max_lines(css);
    let mut first_baseline = None;
    let mut last_baseline = None;
    let mut output = compute_leaf_layout(inputs, taffy_style, |_, _| 0.0, |known, available| {
        let width = measure_width(known.width, available.width, css);
        let layout = if no_wrap(css) {
            engine.layout_nowrap(text, &spec, None, TextTextAlign::Left, lines)
        } else {
            engine.layout(text, &spec, width, TextTextAlign::Left, lines)
        };
        first_baseline = Some(layout.baseline());
        last_baseline = layout.lines().last().map(|line| line.baseline);
        Size {
            width: layout.width(),
            height: layout.height(),
        }
    });
    if let Some(first) = first_baseline {
        let basis = inputs.parent_size.width;
        let inset = taffy_style.padding.top.resolve_or_zero(basis, |_, _| 0.0)
            + taffy_style.border.top.resolve_or_zero(basis, |_, _| 0.0);
        output.baselines = Baselines {
            first: Some(inset + first),
            last: last_baseline.map(|baseline| inset + baseline),
        };
    }
    output
}

/// 最终排版：按最终内容盒宽度与 `text-align` 再排一次，写回 [`LayoutNode`]。
///
/// IFC 产出的片段（`FLAG_MANUAL`）已经有自己的排版结果，直接跳过。
pub(crate) fn final_text(
    nodes: &mut [LayoutNode],
    flags: &[u16],
    tree: &Tree,
    styled: &[StyledNode],
    engine: &mut TextEngine,
) {
    for (index, node) in nodes.iter_mut().enumerate() {
        if flags.get(index).copied().unwrap_or(0) & crate::tree::FLAG_MANUAL != 0 {
            continue;
        }
        let Some((text, css)) = text_source(node.kind, node.source, tree, styled) else {
            continue;
        };
        let spec = text_spec(css);
        let box_width = final_width(node.content_width);
        let layout = if no_wrap(css) {
            engine.layout_nowrap(text, &spec, box_width, align(css), max_lines(css))
        } else {
            engine.layout(text, &spec, box_width, align(css), max_lines(css))
        };
        node.baseline = Some(layout.baseline() + (node.content_y - node.y));
        node.text = Some(layout);
        node.text_x = node.content_x;
        node.text_y = node.content_y;
    }
}

/// taffy 的 measure 回调入口：表格根走表格 measure，IFC 根走 [`measure_ifc`]，
/// 其余按文本叶子 / 空叶子处理。
#[allow(clippy::too_many_arguments)]
pub(crate) fn measure_node(
    inputs: LayoutInput,
    taffy_style: &Style,
    context: Option<&mut LayoutId>,
    nodes: &[LayoutNode],
    ifcs: &[Option<Ifc>],
    flags: &[u16],
    input: &IfcInput<'_>,
    atomics: &[Option<AtomicInfo>],
    tables: &crate::table::TableData<'_>,
    engine: &mut TextEngine,
) -> LayoutOutput {
    let Some(id) = context else {
        return compute_leaf_layout(inputs, taffy_style, |_, _| 0.0, |_, _| Size::ZERO);
    };
    let id = *id;
    if flags.get(id).copied().unwrap_or(0) & crate::tree::FLAG_TABLE != 0 {
        if let Some(Some(spec)) = tables.specs.get(id) {
            let style = input
                .styled
                .get(spec.source)
                .map(|entry| &entry.style)
                .unwrap_or_else(|| crate::default_style());
            return crate::table::measure_table(inputs, taffy_style, spec, style, tables, input);
        }
    }
    if flags.get(id).copied().unwrap_or(0) & FLAG_IFC != 0 {
        if let Some(Some(spec)) = ifcs.get(id) {
            return measure_ifc(inputs, taffy_style, spec, input, atomics, engine);
        }
    }
    let source = nodes
        .get(id)
        .and_then(|node| text_source(node.kind, node.source, input.tree, input.styled));
    if source.is_none() {
        if let Some(css) = form_control(nodes.get(id), input) {
            return measure_leaf(inputs, taffy_style, Some(("", css)), engine);
        }
    }
    measure_leaf(inputs, taffy_style, source, engine)
}

/// 空的 `<input>` / `<textarea>` 内部仍有一个编辑器块：即使没有内容也有一个 strut 行盒，
/// 内容盒高度 = 该字体的行盒高度（实测 13px Segoe UI 的搜索框内容高 17 = 14 + 3，
/// 加上 UA 的 `padding: 1px 2px` 正好是浏览器的 19px）。
///
/// 取色器没有编辑器块：它的内部是色块包裹盒，高度由子盒决定。
fn form_control<'a>(node: Option<&LayoutNode>, input: &IfcInput<'a>) -> Option<&'a ComputedStyle> {
    let node = node?;
    if !matches!(node.kind, LayoutKind::Element) || node.source >= input.tree.len() {
        return None;
    }
    if !matches!(input.tree.node(node.source).tag.as_str(), "input" | "textarea") {
        return None;
    }
    if folio_style::form::is_color_input(input.tree, node.source) {
        return None;
    }
    input.styled.get(node.source).map(|entry| &entry.style)
}

/// IFC 根的 measure 回调：把整段行内内容排成行盒，返回内容尺寸与首 / 末行基线。
pub(crate) fn measure_ifc(
    inputs: LayoutInput,
    taffy_style: &Style,
    spec: &Ifc,
    input: &IfcInput<'_>,
    atomics: &[Option<AtomicInfo>],
    engine: &mut TextEngine,
) -> LayoutOutput {
    let mut first_baseline = None;
    let mut last_baseline = None;
    let mut output = compute_leaf_layout(inputs, taffy_style, |_, _| 0.0, |known, available| {
        let avail = known
            .width
            .or(match available.width {
                AvailableSpace::Definite(width) => Some(width),
                AvailableSpace::MinContent | AvailableSpace::MaxContent => None,
            })
            .filter(|width| width.is_finite())
            .map(|width| width.max(0.0));
        let result = layout_ifc(input, spec, avail, atomics, engine, None);
        first_baseline = result.first_baseline;
        last_baseline = result.last_baseline;
        Size {
            width: result.width,
            height: result.height,
        }
    });
    if let Some(first) = first_baseline {
        let basis = inputs.parent_size.width;
        let inset = taffy_style.padding.top.resolve_or_zero(basis, |_, _| 0.0)
            + taffy_style.border.top.resolve_or_zero(basis, |_, _| 0.0);
        output.baselines = Baselines {
            first: Some(inset + first),
            last: last_baseline.map(|baseline| inset + baseline),
        };
    }
    output
}
