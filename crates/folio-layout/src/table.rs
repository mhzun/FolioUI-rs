//! 表格布局：`display: table*` 的列宽分配、行高、单元格对齐与几何落位。
//!
//! ## 结构
//!
//! [`TableSpec`] 在盒子树构建期（[`crate::tree`]）产出：行组按「表头 → 表体 → 表尾」
//! 排好序，每个单元格带上 `col` / `colspan` / `rowspan`。表格根是 taffy 叶子（带
//! measure 上下文），行组 / 行 / 单元格 / 标题的 taffy 节点都**不挂**到父节点上：
//! 单元格子树由本模块用 [`compute_subtree`] 独立布局，几何由本模块直接写入
//! （`FLAG_MANUAL` + `inline_pos`，与 IFC 片段同一套「相对表格内容盒原点」的落位机制）。
//!
//! ## 列宽（auto，Blink 口径，已用 `xtask probe` 校准）
//!
//! 1. 单列单元格：列的 min / max 取各单元格 min-content / max-content 宽度的最大值；
//!    单元格上的 `width` 是确定长度时按**内容盒**计入（`100px` + 内边距 + 边框），
//!    是百分比时按**边框盒**（`50%` × 表格内容宽）。
//! 2. 跨列单元格：若其 max-content 大于所跨列 max 之和，就按各列 max 的比例把列撑开
//!    （min 同理）。
//! 3. 表格宽度 ≥ 各列 max 之和：各列取 max，余量按 **max 宽度比例**分配（实测 T1 / T2）。
//! 4. 表格宽度 ≤ 各列 min 之和：各列取 min（表格溢出）。
//! 5. 介于两者之间：不可伸缩列（min == max）取 max，其余列在 min 之上按
//!    **(max − min) 比例**分配余量（实测 T3）。
//! 6. 有确定宽度 / 百分比的列不参与余量分配（实测 T10）。
//!
//! ## 行高
//!
//! 行高 = 各单元格（边框盒高、指定高度）最大值；`vertical-align: baseline` 的单元格
//! 先求出行基线（各基线单元格「边框 + 内边距 + 首行基线」的最大值），再按
//! `行基线 − 自身基线偏移 + 自身高度` 撑高。跨行单元格的缺口平均分给所跨的行。
//!
//! ## 已知简化
//!
//! - `border-collapse: collapse` 按 `separate` + `border-spacing: 0` 处理（相邻边框不合并）；
//! - `<col>` / `<colgroup>` 上的宽度不参与列宽计算；
//! - 嵌套表格靠「pin 迭代」收敛（外层单元格高度可能多迭代一次）；
//! - 匿名行组 / 匿名行不生成布局盒（只生成匿名单元格）。

use folio_css::to_text;
use folio_style::{ComputedStyle, NodeId, StyledNode, Tree};
use folio_text::TextEngine;
use folio_values::{parse_length, Length, LengthCtx};
use taffy::{
    compute_leaf_layout, AvailableSpace, BoxSizing as TBoxSizing, Dimension, LayoutInput,
    LayoutOutput, LengthPercentageAuto, NodeId as TaffyNodeId, Size, Style, TaffyTree,
};

use crate::engine::{compute_subtree, metrics_of, rel_offset, shift_subtree, Metrics};
use crate::inline::{box_edges, layout_ifc, AtomicInfo, FlattenCtx, Ifc, IfcInput, InlinePos};
use crate::tree::{FLAG_IFC, FLAG_MANUAL, FLAG_TABLE};
use crate::{default_style, LayoutId, LayoutNode};

// —— 规格 ——

/// 一个单元格。
#[derive(Debug, Clone)]
pub(crate) struct CellSpec {
    pub node: LayoutId,
    pub source: NodeId,
    /// 起始列。
    pub col: usize,
    pub colspan: usize,
    pub rowspan: usize,
    /// 构建期解析好的 `vertical-align`（匿名单元格从父元素继承）。
    pub valign: CellVAlign,
}

/// 一行；`node` 为 `None` 表示匿名行（不生成布局盒）。
#[derive(Debug, Clone)]
pub(crate) struct RowSpec {
    pub node: Option<LayoutId>,
    pub cells: Vec<CellSpec>,
}

/// 一个行组；`node` 为 `None` 表示匿名行组（不生成布局盒）。
#[derive(Debug, Clone)]
pub(crate) struct GroupSpec {
    pub node: Option<LayoutId>,
    pub rows: Vec<RowSpec>,
}

/// 一张表格的静态结构。
#[derive(Debug, Clone)]
pub(crate) struct TableSpec {
    /// 表格根布局节点。
    pub root: LayoutId,
    /// 表格元素的源节点（读 `border-collapse` / `border-spacing` / `table-layout`）。
    pub source: NodeId,
    /// 列数。
    pub columns: usize,
    /// 行组（表头 → 表体 → 表尾）。
    pub groups: Vec<GroupSpec>,
    /// `caption-side: top` 的标题。
    pub captions_top: Vec<LayoutId>,
    /// `caption-side: bottom` 的标题。
    pub captions_bottom: Vec<LayoutId>,
}

impl TableSpec {
    /// 展平所有行（文档顺序）。
    pub(crate) fn rows(&self) -> Vec<&RowSpec> {
        self.groups.iter().flat_map(|group| group.rows.iter()).collect()
    }

    /// 展平所有单元格（文档顺序）。
    pub(crate) fn cells(&self) -> Vec<&CellSpec> {
        self.groups
            .iter()
            .flat_map(|group| group.rows.iter())
            .flat_map(|row| row.cells.iter())
            .collect()
    }
}

/// 单元格的固有尺寸（构建期之后的第一次独立布局得出）。
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CellInfo {
    /// min-content 边框盒宽。
    pub min_width: f32,
    /// max-content 边框盒宽。
    pub max_width: f32,
    /// max-content 宽下的边框盒高。
    pub max_height: f32,
}

/// 表格 pass 只读上下文。
pub(crate) struct TableData<'a> {
    pub specs: &'a [Option<TableSpec>],
    pub cells: &'a [Option<CellInfo>],
    /// 钉住的 `(内容宽, 内容高)`：measure 命中后直接返回精确高度。
    pub pins: &'a [Option<(f32, f32)>],
}

// —— 样式 ——

/// 表格自身与单元格对齐相关的未建模属性。
#[derive(Debug, Clone, Copy)]
pub(crate) struct TableStyle {
    pub spacing_h: f32,
    pub spacing_v: f32,
    pub fixed_layout: bool,
}

/// 单元格的 `vertical-align`（表格单元格只认这四个值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CellVAlign {
    Top,
    Middle,
    Bottom,
    Baseline,
}

fn extra_text(style: &ComputedStyle, name: &str) -> Option<String> {
    style
        .extra
        .iter()
        .find(|(property, _)| property == name)
        .map(|(_, tokens)| to_text(tokens))
}

fn length_ctx(style: &ComputedStyle, ctx: &FlattenCtx) -> LengthCtx {
    LengthCtx::new(
        None,
        crate::inline::finite_font(style),
        ctx.root_font,
        ctx.viewport_width,
        ctx.viewport_height,
    )
}

fn resolve_px(length: &Length, style: &ComputedStyle, ctx: &FlattenCtx) -> Option<f32> {
    length
        .resolve(&length_ctx(style, ctx))
        .filter(|value| value.is_finite())
}

/// 表格自身的 `border-collapse` / `border-spacing` / `table-layout`。
pub(crate) fn table_style(style: &ComputedStyle, ctx: &FlattenCtx) -> TableStyle {
    let collapse = extra_text(style, "border-collapse")
        .is_some_and(|text| text.trim().eq_ignore_ascii_case("collapse"));
    let spacing = if collapse {
        (0.0, 0.0)
    } else {
        match extra_text(style, "border-spacing") {
            Some(text) => {
                let values: Vec<f32> = text
                    .split_whitespace()
                    .filter_map(|part| {
                        parse_length(part)
                            .and_then(|length| resolve_px(&length, style, ctx))
                            .filter(|value| *value >= 0.0)
                    })
                    .collect();
                match values.len() {
                    0 => (2.0, 2.0),
                    1 => (values[0], values[0]),
                    _ => (values[0], values[1]),
                }
            }
            None => (2.0, 2.0),
        }
    };
    TableStyle {
        spacing_h: spacing.0,
        spacing_v: spacing.1,
        fixed_layout: extra_text(style, "table-layout")
            .is_some_and(|text| text.trim().eq_ignore_ascii_case("fixed")),
    }
}

/// 单元格的 `vertical-align`；其它取值（`sub` / `super` / 长度）按 `baseline` 处理。
pub(crate) fn cell_valign(style: &ComputedStyle) -> CellVAlign {
    match extra_text(style, "vertical-align")
        .map(|text| text.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("top") => CellVAlign::Top,
        Some("middle") => CellVAlign::Middle,
        Some("bottom") => CellVAlign::Bottom,
        _ => CellVAlign::Baseline,
    }
}

/// `caption-side`（默认 `top`）。
pub(crate) fn caption_is_bottom(style: &ComputedStyle) -> bool {
    extra_text(style, "caption-side")
        .is_some_and(|text| text.trim().eq_ignore_ascii_case("bottom"))
}

fn style_of(styled: &[StyledNode], source: NodeId) -> &ComputedStyle {
    styled
        .get(source)
        .map(|entry| &entry.style)
        .unwrap_or_else(|| default_style())
}

fn flatten_ctx(input: &IfcInput<'_>) -> FlattenCtx {
    FlattenCtx {
        basis: None,
        root_font: input.root_font,
        viewport_width: input.viewport_width,
        viewport_height: input.viewport_height,
        device_scale: input.device_scale,
    }
}

// —— 列宽 ——

/// 每列的宽度约束。
#[derive(Debug, Clone)]
struct Columns {
    min: Vec<f32>,
    max: Vec<f32>,
    /// 单元格上的确定长度（含内边距与边框）。
    fixed: Vec<Option<f32>>,
    /// 单元格上的百分比（0..1，按边框盒）。
    percent: Vec<Option<f32>>,
}

impl Columns {
    fn new(count: usize) -> Self {
        Self {
            min: vec![0.0; count],
            max: vec![0.0; count],
            fixed: vec![None; count],
            percent: vec![None; count],
        }
    }
}

/// 单元格指定的宽度：`(确定长度, 百分比)`。
fn cell_specified_width(
    style: &ComputedStyle,
    ctx: &FlattenCtx,
) -> (Option<f32>, Option<f32>) {
    let (_, border, padding) = box_edges(style, ctx);
    let horizontal = border[1] + border[3] + padding[1] + padding[3];
    match &style.width {
        Length::Auto | Length::Fr(_) => (None, None),
        Length::Percent(percent) if percent.is_finite() => (None, Some(percent / 100.0)),
        length => match resolve_px(length, style, ctx) {
            Some(px) if px >= 0.0 => (Some(px + horizontal), None),
            _ => (None, None),
        },
    }
}

/// 汇总列约束：单列单元格直接贡献，跨列单元格按 max 比例撑开所跨的列。
fn column_constraints(spec: &TableSpec, data: &TableData<'_>, input: &IfcInput<'_>) -> Columns {
    let ctx = flatten_ctx(input);
    let mut columns = Columns::new(spec.columns);
    let mut spanning: Vec<&CellSpec> = Vec::new();
    for cell in spec.cells() {
        let Some(Some(info)) = data.cells.get(cell.node).copied() else {
            continue;
        };
        let style = style_of(input.styled, cell.source);
        if cell.colspan <= 1 {
            let column = cell.col.min(spec.columns.saturating_sub(1));
            columns.min[column] = columns.min[column].max(info.min_width);
            columns.max[column] = columns.max[column].max(info.max_width);
            let (fixed, percent) = cell_specified_width(style, &ctx);
            if let Some(fixed) = fixed {
                columns.fixed[column] = Some(columns.fixed[column].map_or(fixed, |old| old.max(fixed)));
                columns.min[column] = columns.min[column].max(fixed);
                columns.max[column] = columns.max[column].max(fixed);
            }
            if let Some(percent) = percent {
                columns.percent[column] =
                    Some(columns.percent[column].map_or(percent, |old| old.max(percent)));
            }
        } else {
            spanning.push(cell);
        }
    }
    for cell in spanning {
        let Some(Some(info)) = data.cells.get(cell.node).copied() else {
            continue;
        };
        let last = (cell.col + cell.colspan).min(spec.columns);
        if cell.col >= last {
            continue;
        }
        let range = cell.col..last;
        let group_min: f32 = range.clone().map(|c| columns.min[c]).sum();
        let group_max: f32 = range.clone().map(|c| columns.max[c]).sum();
        if info.max_width > group_max && group_max > 0.0 {
            let scale = info.max_width / group_max;
            for c in range.clone() {
                columns.max[c] *= scale;
            }
        }
        if info.min_width > group_min && group_max > 0.0 {
            let deficit = info.min_width - group_min;
            for c in range.clone() {
                columns.min[c] += deficit * columns.max[c] / group_max;
            }
        }
        for c in range {
            if columns.min[c] > columns.max[c] {
                columns.max[c] = columns.min[c];
            }
        }
    }
    for column in 0..spec.columns {
        if columns.min[column] > columns.max[column] {
            columns.max[column] = columns.min[column];
        }
    }
    columns
}

/// 按权重把 `extra` 分给 `targets`；权重全为 0 时平均分配。
fn distribute(extra: f32, targets: &[usize], weight: impl Fn(usize) -> f32, widths: &mut [f32]) {
    if extra <= 0.0 || targets.is_empty() {
        return;
    }
    let total: f32 = targets.iter().map(|&c| weight(c)).sum();
    if total > 0.0 {
        for &c in targets {
            widths[c] += extra * weight(c) / total;
        }
    } else {
        let each = extra / targets.len() as f32;
        for &c in targets {
            widths[c] += each;
        }
    }
}

/// 分配列宽。`width` 是表格内容盒宽度。
fn distribute_columns(
    columns: &Columns,
    width: f32,
    spacing_h: f32,
    fixed_layout: bool,
    first_row: Option<&RowSpec>,
    input: &IfcInput<'_>,
) -> Vec<f32> {
    let count = columns.min.len();
    let mut widths = vec![0.0f32; count];
    if count == 0 {
        return widths;
    }
    let spacing_total = spacing_h * (count as f32 + 1.0);
    let grid = (width - spacing_total).max(0.0);

    if fixed_layout {
        // 固定布局：只看第一行；没有指定宽度的列平分余量。
        let ctx = flatten_ctx(input);
        let mut auto: Vec<usize> = Vec::new();
        let mut used = 0.0f32;
        for (column, slot) in widths.iter_mut().enumerate() {
            let cell = first_row.and_then(|row| {
                row.cells
                    .iter()
                    .find(|cell| cell.col <= column && column < cell.col + cell.colspan.max(1))
            });
            let style = cell.map(|cell| style_of(input.styled, cell.source));
            let (fixed, percent) = style.map_or((None, None), |style| cell_specified_width(style, &ctx));
            if let Some(percent) = percent {
                let value = (percent * width).max(0.0);
                *slot = value;
                used += value;
            } else if let Some(fixed) = fixed {
                *slot = fixed;
                used += fixed;
            } else {
                auto.push(column);
            }
        }
        if !auto.is_empty() {
            let each = ((grid - used) / auto.len() as f32).max(0.0);
            for &column in &auto {
                widths[column] = each;
            }
        } else {
            distribute(
                (grid - used).max(0.0),
                &(0..count).collect::<Vec<_>>(),
                |c| columns.max[c],
                &mut widths,
            );
        }
        return widths;
    }

    let mut auto: Vec<usize> = Vec::new();
    let mut used = 0.0f32;
    for column in 0..count {
        if let Some(percent) = columns.percent[column] {
            let value = (percent * width).max(columns.min[column]);
            widths[column] = value;
            used += value;
        } else if let Some(fixed) = columns.fixed[column] {
            let value = fixed.max(columns.min[column]);
            widths[column] = value;
            used += value;
        } else {
            auto.push(column);
        }
    }
    let remaining = grid - used;
    if auto.is_empty() {
        // 没有自动列：余量按 max 比例给全部列（表格宽度必须被填满）。
        distribute(
            remaining.max(0.0),
            &(0..count).collect::<Vec<_>>(),
            |c| columns.max[c],
            &mut widths,
        );
        return widths;
    }
    let auto_min: f32 = auto.iter().map(|&c| columns.min[c]).sum();
    let auto_max: f32 = auto.iter().map(|&c| columns.max[c]).sum();
    if remaining >= auto_max {
        for &c in &auto {
            widths[c] = columns.max[c];
        }
        distribute(remaining - auto_max, &auto, |c| columns.max[c], &mut widths);
    } else if remaining <= auto_min {
        for &c in &auto {
            widths[c] = columns.min[c];
        }
    } else {
        for &c in &auto {
            widths[c] = columns.min[c];
        }
        let flex: f32 = auto.iter().map(|&c| columns.max[c] - columns.min[c]).sum();
        let extra = remaining - auto_min;
        if flex > 0.0 {
            for &c in &auto {
                widths[c] += extra * (columns.max[c] - columns.min[c]) / flex;
            }
        }
    }
    widths
}

/// 表格的固有内容宽（`(min-content, max-content)`，含 `border-spacing`）。
fn intrinsic_widths(columns: &Columns, spacing_h: f32) -> (f32, f32) {
    let spacing_total = spacing_h * (columns.min.len() as f32 + 1.0);
    (
        columns.min.iter().sum::<f32>() + spacing_total,
        columns.max.iter().sum::<f32>() + spacing_total,
    )
}

// —— 行高 ——

/// 一个单元格参与行高计算的量。
#[derive(Debug, Clone, Copy, Default)]
struct CellMetrics {
    /// 边框盒高（最终宽度下的自然高度）。
    natural: f32,
    /// 指定高度 + 内边距 + 边框。
    required: f32,
    /// 首行基线相对单元格顶边；`None` 表示没有行盒。
    baseline: Option<f32>,
}

fn cell_required_height(style: &ComputedStyle, ctx: &FlattenCtx) -> f32 {
    let (_, border, padding) = box_edges(style, ctx);
    match &style.height {
        Length::Auto | Length::Fr(_) => 0.0,
        length => resolve_px(length, style, ctx)
            .filter(|value| *value >= 0.0)
            .map_or(0.0, |px| px + border[0] + border[2] + padding[0] + padding[2]),
    }
}

/// 行高与行基线。
struct Rows {
    heights: Vec<f32>,
    baselines: Vec<Option<f32>>,
}

fn compute_rows(
    spec: &TableSpec,
    spacing_v: f32,
    metrics: &dyn Fn(&CellSpec) -> CellMetrics,
) -> Rows {
    let rows = spec.rows();
    let mut heights = vec![0.0f32; rows.len()];
    let mut baselines: Vec<Option<f32>> = vec![None; rows.len()];
    let mut spanning: Vec<(usize, &CellSpec)> = Vec::new();
    // 第一遍：单行单元格。
    for (index, row) in rows.iter().enumerate() {
        let mut row_baseline: Option<f32> = None;
        for cell in &row.cells {
            if cell.rowspan > 1 {
                spanning.push((index, cell));
                continue;
            }
            if cell.valign == CellVAlign::Baseline {
                if let Some(baseline) = metrics(cell).baseline {
                    row_baseline = Some(row_baseline.map_or(baseline, |old: f32| old.max(baseline)));
                }
            }
        }
        baselines[index] = row_baseline;
        for cell in &row.cells {
            if cell.rowspan > 1 {
                continue;
            }
            let cell_metrics = metrics(cell);
            let mut height = cell_metrics.natural.max(cell_metrics.required);
            if cell.valign == CellVAlign::Baseline {
                if let (Some(row_baseline), Some(baseline)) = (row_baseline, cell_metrics.baseline) {
                    height = height.max(row_baseline - baseline + cell_metrics.natural);
                }
            }
            heights[index] = heights[index].max(height);
        }
    }
    // 第二遍：跨行单元格的缺口平均分给所跨的行。
    for (first, cell) in spanning {
        let last = (first + cell.rowspan).min(rows.len());
        if first >= last {
            continue;
        }
        let cell_metrics = metrics(cell);
        let need = cell_metrics.natural.max(cell_metrics.required);
        let span = last - first;
        let total: f32 =
            heights[first..last].iter().sum::<f32>() + spacing_v * (span as f32 - 1.0);
        if need > total {
            let each = (need - total) / span as f32;
            for height in &mut heights[first..last] {
                *height += each;
            }
        }
    }
    Rows { heights, baselines }
}

// —— measure ——

/// 表格根的 taffy measure 回调：只给出内容尺寸，精确高度靠 pin 迭代收敛。
pub(crate) fn measure_table(
    inputs: LayoutInput,
    taffy_style: &Style,
    spec: &TableSpec,
    style: &ComputedStyle,
    data: &TableData<'_>,
    input: &IfcInput<'_>,
) -> LayoutOutput {
    let ctx = flatten_ctx(input);
    let table = table_style(style, &ctx);
    let columns = column_constraints(spec, data, input);
    let (min_width, max_width) = intrinsic_widths(&columns, table.spacing_h);
    let width_is_auto = matches!(style.width, Length::Auto | Length::Fr(_));
    let pin = data.pins.get(spec.root).copied().flatten();
    compute_leaf_layout(inputs, taffy_style, |_, _| 0.0, |_known, available| {
        let used = match available.width {
            AvailableSpace::MinContent => min_width,
            AvailableSpace::MaxContent => max_width,
            AvailableSpace::Definite(width) => {
                let width = if width.is_finite() { width.max(0.0) } else { 0.0 };
                if width_is_auto {
                    width.max(min_width).min(max_width)
                } else {
                    width.max(min_width)
                }
            }
        };
        let height = match pin {
            Some((pinned_width, pinned_height)) if (pinned_width - used).abs() < 0.01 => {
                pinned_height
            }
            _ => approximate_height(spec, data, input, &table),
        };
        Size {
            width: used,
            height,
        }
    })
}

/// 用固有尺寸估一个内容高度（第一次迭代用；随后被 pin 覆盖）。
fn approximate_height(
    spec: &TableSpec,
    data: &TableData<'_>,
    input: &IfcInput<'_>,
    table: &TableStyle,
) -> f32 {
    let ctx = flatten_ctx(input);
    let rows = compute_rows(spec, table.spacing_v, &|cell| {
        let info = data.cells.get(cell.node).copied().flatten().unwrap_or_default();
        let style = style_of(input.styled, cell.source);
        CellMetrics {
            natural: info.max_height,
            required: cell_required_height(style, &ctx),
            baseline: None,
        }
    });
    rows.heights.iter().sum::<f32>() + table.spacing_v * (rows.heights.len() as f32 + 1.0)
}

// —— 最终布局 ——

/// 一个表格部件的落位结果（相对表格内容盒原点）。
struct PartGeom {
    node: LayoutId,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    padding: [f32; 4],
    border: [f32; 4],
    /// 单元格内容的垂直对齐偏移（后置 pass 应用到子树上）。
    align: f32,
}

/// 表格最终布局：列宽 → 单元格独立布局 → 行高 → 几何落位。
///
/// 返回 `true` 表示有表格的 `(内容宽, 内容高)` 发生变化（需要再跑一次主布局）。
pub(crate) fn layout_tables(
    scratch: &mut crate::tree::Scratch,
    nodes: &mut [LayoutNode],
    input: &IfcInput<'_>,
    atomics: &[Option<AtomicInfo>],
    text: &mut TextEngine,
) -> bool {
    let table_ids: Vec<LayoutId> = (0..nodes.len())
        .filter(|&id| scratch.tables.get(id).is_some_and(|spec| spec.is_some()))
        .collect();
    let mut changed = false;
    for id in table_ids {
        let Some(spec) = scratch.tables[id].clone() else {
            continue;
        };
        let style = style_of(input.styled, spec.source);
        let ctx = flatten_ctx(input);
        let table = table_style(style, &ctx);
        let table_metrics = {
            let taffy_id = scratch.taffy_ids.get(id).copied().flatten();
            taffy_id.map_or(Metrics::ZERO, |taffy_id| metrics_of(&scratch.taffy, taffy_id))
        };
        let content_width =
            (table_metrics.width - horizontal(table_metrics.border) - horizontal(table_metrics.padding))
                .max(0.0);

        let data = TableData {
            specs: &scratch.tables,
            cells: &scratch.cells,
            pins: &scratch.pins,
        };
        let columns = column_constraints(&spec, &data, input);
        let first_row = spec.groups.first().and_then(|group| group.rows.first());
        let widths = distribute_columns(
            &columns,
            content_width,
            table.spacing_h,
            table.fixed_layout,
            first_row,
            input,
        );

        // 阶段 A：按列宽独立布局每个单元格。
        let mut measured: Vec<(LayoutId, Metrics, Option<f32>)> = Vec::new();
        {
            let crate::tree::Scratch {
                taffy,
                taffy_ids,
                ifcs,
                flags,
                tables,
                cells,
                pins,
                ..
            } = &mut *scratch;
            let table_data = TableData {
                specs: &*tables,
                cells: &*cells,
                pins: &*pins,
            };
            for cell in spec.cells() {
                let Some(taffy_id) = taffy_ids.get(cell.node).copied().flatten() else {
                    continue;
                };
                let last = (cell.col + cell.colspan).min(widths.len());
                let span_width: f32 = if cell.col < last {
                    widths[cell.col..last].iter().sum::<f32>()
                        + table.spacing_h * (last - cell.col).saturating_sub(1) as f32
                } else {
                    0.0
                };
                if let Ok(cell_style) = taffy.style(taffy_id) {
                    let mut cell_style = cell_style.clone();
                    cell_style.box_sizing = TBoxSizing::BorderBox;
                    cell_style.size.width = Dimension::length(span_width);
                    cell_style.min_size.width = LengthPercentageAuto::auto();
                    cell_style.max_size.width = LengthPercentageAuto::auto();
                    let _ = taffy.set_style(taffy_id, cell_style);
                }
                compute_subtree(
                    taffy,
                    taffy_id,
                    Size {
                        width: AvailableSpace::Definite(span_width),
                        height: AvailableSpace::MaxContent,
                    },
                    nodes,
                    ifcs,
                    flags,
                    input,
                    atomics,
                    &table_data,
                    text,
                );
                let cell_metrics = metrics_of(taffy, taffy_id);
                let baseline = first_baseline_of(
                    cell.node, nodes, flags, ifcs, taffy, taffy_ids, input, atomics, text,
                );
                measured.push((cell.node, cell_metrics, baseline));
            }
        }

        let metrics_of_cell = |cell: &CellSpec| -> (Metrics, Option<f32>) {
            measured
                .iter()
                .find(|(node, _, _)| *node == cell.node)
                .map(|(_, metrics, baseline)| (*metrics, *baseline))
                .unwrap_or((Metrics::ZERO, None))
        };
        let rows = compute_rows(&spec, table.spacing_v, &|cell| {
            let (metrics, baseline) = metrics_of_cell(cell);
            let cell_style = style_of(input.styled, cell.source);
            CellMetrics {
                natural: metrics.height,
                required: cell_required_height(cell_style, &ctx),
                baseline,
            }
        });
        let row_list = spec.rows();

        // 阶段 B：几何落位。
        let mut parts: Vec<PartGeom> = Vec::new();
        let mut column_x = Vec::with_capacity(widths.len());
        let mut cursor = table.spacing_h;
        for width in &widths {
            column_x.push(cursor);
            cursor += width + table.spacing_h;
        }
        let grid_width: f32 = widths.iter().sum::<f32>()
            + table.spacing_h * (widths.len().saturating_sub(1)) as f32;

        let mut captions_top_height = 0.0f32;
        let mut captions_bottom_height = 0.0f32;
        for &caption in spec.captions_top.iter().chain(spec.captions_bottom.iter()) {
            let taffy_id = scratch.taffy_ids.get(caption).copied().flatten();
            let Some(taffy_id) = taffy_id else { continue };
            {
                let crate::tree::Scratch {
                    taffy,
                    ifcs,
                    flags,
                    tables,
                    cells,
                    pins,
                    ..
                } = &mut *scratch;
                let table_data = TableData {
                    specs: &*tables,
                    cells: &*cells,
                    pins: &*pins,
                };
                if let Ok(caption_style) = taffy.style(taffy_id) {
                    let mut caption_style = caption_style.clone();
                    caption_style.box_sizing = TBoxSizing::BorderBox;
                    caption_style.size.width = Dimension::length(content_width);
                    caption_style.min_size.width = LengthPercentageAuto::auto();
                    caption_style.max_size.width = LengthPercentageAuto::auto();
                    let _ = taffy.set_style(taffy_id, caption_style);
                }
                compute_subtree(
                    taffy,
                    taffy_id,
                    Size {
                        width: AvailableSpace::Definite(content_width),
                        height: AvailableSpace::MaxContent,
                    },
                    nodes,
                    ifcs,
                    flags,
                    input,
                    atomics,
                    &table_data,
                    text,
                );
            }
            let metrics = metrics_of(&scratch.taffy, taffy_id);
            if spec.captions_top.contains(&caption) {
                parts.push(PartGeom {
                    node: caption,
                    x: 0.0,
                    y: captions_top_height,
                    width: content_width,
                    height: metrics.height,
                    padding: metrics.padding,
                    border: metrics.border,
                    align: 0.0,
                });
                captions_top_height += metrics.height;
            } else {
                parts.push(PartGeom {
                    node: caption,
                    x: 0.0,
                    y: -1.0,
                    width: content_width,
                    height: metrics.height,
                    padding: metrics.padding,
                    border: metrics.border,
                    align: 0.0,
                });
                captions_bottom_height += metrics.height;
            }
        }

        let mut row_y = Vec::with_capacity(row_list.len());
        let mut y = captions_top_height + table.spacing_v;
        for height in &rows.heights {
            row_y.push(y);
            y += height + table.spacing_v;
        }
        let grid_height: f32 = rows.heights.iter().sum::<f32>()
            + table.spacing_v * (rows.heights.len() as f32 + 1.0);
        let content_height = captions_top_height + grid_height + captions_bottom_height;

        for part in parts.iter_mut() {
            if part.y < 0.0 {
                part.y = captions_top_height + grid_height;
            }
        }

        let mut row_index = 0usize;
        for group in &spec.groups {
            let group_first = row_index;
            let group_rows = group.rows.len();
            let group_top = row_y.get(group_first).copied().unwrap_or(0.0);
            let group_height: f32 = rows
                .heights
                .get(group_first..group_first + group_rows)
                .map(|slice| slice.iter().sum::<f32>() + table.spacing_v * (slice.len().saturating_sub(1)) as f32)
                .unwrap_or(0.0);
            if let Some(node) = group.node {
                parts.push(PartGeom {
                    node,
                    x: table.spacing_h,
                    y: group_top,
                    width: grid_width,
                    height: group_height,
                    padding: [0.0; 4],
                    border: [0.0; 4],
                    align: 0.0,
                });
            }
            for row in &group.rows {
                let index = row_index;
                row_index += 1;
                let top = row_y.get(index).copied().unwrap_or(0.0);
                let height = rows.heights.get(index).copied().unwrap_or(0.0);
                if let Some(node) = row.node {
                    parts.push(PartGeom {
                        node,
                        x: table.spacing_h,
                        y: top,
                        width: grid_width,
                        height,
                        padding: [0.0; 4],
                        border: [0.0; 4],
                        align: 0.0,
                    });
                }
                for cell in &row.cells {
                    let last = (cell.col + cell.colspan).min(widths.len());
                    let x = column_x.get(cell.col).copied().unwrap_or(table.spacing_h);
                    let width = if cell.col < last {
                        widths[cell.col..last].iter().sum::<f32>()
                            + table.spacing_h * (last - cell.col).saturating_sub(1) as f32
                    } else {
                        0.0
                    };
                    let span_last = (index + cell.rowspan).min(rows.heights.len());
                    let height = if index < span_last {
                        rows.heights[index..span_last].iter().sum::<f32>()
                            + table.spacing_v * (span_last - index).saturating_sub(1) as f32
                    } else {
                        0.0
                    };
                    let (metrics, baseline) = metrics_of_cell(cell);
                    let align = match cell.valign {
                        CellVAlign::Top => 0.0,
                        CellVAlign::Middle => (height - metrics.height) / 2.0,
                        CellVAlign::Bottom => height - metrics.height,
                        CellVAlign::Baseline => match (rows.baselines.get(index).copied().flatten(), baseline) {
                            (Some(row_baseline), Some(cell_baseline)) => row_baseline - cell_baseline,
                            _ => 0.0,
                        },
                    };
                    parts.push(PartGeom {
                        node: cell.node,
                        x,
                        y: top,
                        width,
                        height,
                        padding: metrics.padding,
                        border: metrics.border,
                        align: if align.is_finite() { align } else { 0.0 },
                    });
                }
            }
        }

        let previous = scratch.pins.get(id).copied().flatten();
        if previous.is_none_or(|(width, height)| {
            (width - content_width).abs() > 0.01 || (height - content_height).abs() > 0.01
        }) {
            changed = true;
        }
        if let Some(slot) = scratch.pins.get_mut(id) {
            *slot = Some((content_width, content_height));
        }
        if let Some(slot) = scratch.table_heights.get_mut(id) {
            *slot = Some(content_height + vertical(table_metrics.border) + vertical(table_metrics.padding));
        }

        for part in &parts {
            let Some(node) = nodes.get_mut(part.node) else {
                continue;
            };
            node.x = part.x;
            node.y = part.y;
            node.width = part.width;
            node.height = part.height;
            node.padding = part.padding;
            node.border = part.border;
            if let Some(slot) = scratch.inline_pos.get_mut(part.node) {
                *slot = Some(InlinePos {
                    root: id,
                    x: part.x,
                    y: part.y,
                });
            }
            if let Some(flag) = scratch.flags.get_mut(part.node) {
                *flag |= FLAG_MANUAL;
            }
            if let Some(slot) = scratch.cell_align.get_mut(part.node) {
                *slot = part.align;
            }
        }
    }
    changed
}

/// 单元格内容的垂直对齐（在 `resolve_geometry` 之后应用）。
pub(crate) fn align_cells(scratch: &crate::tree::Scratch, nodes: &mut [LayoutNode]) {
    for id in 0..nodes.len() {
        let offset = scratch.cell_align.get(id).copied().unwrap_or(0.0);
        if !offset.is_finite() || offset == 0.0 {
            continue;
        }
        for child in nodes[id].children.clone() {
            shift_subtree(nodes, child, offset, 0);
        }
    }
}

/// 表格根的精确高度覆盖（pin 未生效时兜底）。
pub(crate) fn apply_table_heights(scratch: &crate::tree::Scratch, nodes: &mut [LayoutNode]) {
    for (id, node) in nodes.iter_mut().enumerate() {
        if scratch.flags.get(id).copied().unwrap_or(0) & FLAG_TABLE == 0 {
            continue;
        }
        if let Some(Some(height)) = scratch.table_heights.get(id) {
            if height.is_finite() {
                node.height = *height;
                node.content_height =
                    (node.height - vertical(node.border) - vertical(node.padding)).max(0.0);
            }
        }
    }
}

/// 子树里第一个 IFC 根（文档顺序，含自身）。
fn first_ifc_root(nodes: &[LayoutNode], flags: &[u16], id: LayoutId) -> Option<LayoutId> {
    if flags.get(id).copied().unwrap_or(0) & FLAG_IFC != 0 {
        return Some(id);
    }
    let node = nodes.get(id)?;
    for &child in &node.children {
        if let Some(found) = first_ifc_root(nodes, flags, child) {
            return Some(found);
        }
    }
    None
}

/// 单元格的首行基线（相对单元格顶边）。
#[allow(clippy::too_many_arguments)]
fn first_baseline_of(
    id: LayoutId,
    nodes: &[LayoutNode],
    flags: &[u16],
    ifcs: &[Option<Ifc>],
    taffy: &TaffyTree<LayoutId>,
    taffy_ids: &[Option<TaffyNodeId>],
    input: &IfcInput<'_>,
    atomics: &[Option<AtomicInfo>],
    text: &mut TextEngine,
) -> Option<f32> {
    let target = first_ifc_root(nodes, flags, id)?;
    let spec = ifcs.get(target)?.as_ref()?;
    let taffy_id = taffy_ids.get(target).copied().flatten()?;
    let metrics = metrics_of(taffy, taffy_id);
    let content_width = (metrics.width - horizontal(metrics.border) - horizontal(metrics.padding))
        .max(0.0);
    let result = layout_ifc(input, spec, Some(content_width), atomics, text, None);
    let first = result.first_baseline?;
    let (_, rel_y) = if target == id {
        (0.0, 0.0)
    } else {
        rel_offset(nodes, taffy, taffy_ids, target, id)
    };
    Some(rel_y + metrics.border[0] + metrics.padding[0] + first)
}

fn horizontal(edges: [f32; 4]) -> f32 {
    edges[1] + edges[3]
}

fn vertical(edges: [f32; 4]) -> f32 {
    edges[0] + edges[2]
}

/// 匿名单元格用的样式来源（第一个文本节点；没有则退回父元素）。
pub(crate) fn anonymous_source(tree: &Tree, items: &[NodeId], fallback: NodeId) -> NodeId {
    fn walk(tree: &Tree, id: NodeId, depth: u32) -> Option<NodeId> {
        if depth > 64 || id >= tree.len() {
            return None;
        }
        if !tree.is_element(id) {
            return Some(id);
        }
        for &child in tree.children(id) {
            if let Some(found) = walk(tree, child, depth + 1) {
                return Some(found);
            }
        }
        None
    }
    for &item in items {
        if let Some(found) = walk(tree, item, 0) {
            return found;
        }
    }
    fallback
}

/// 匿名盒的样式：只继承，不带任何装饰。
pub(crate) fn bare_style(parent: &ComputedStyle) -> ComputedStyle {
    ComputedStyle::from_parent(Some(parent))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 期望值来自 `xtask probe fixtures/table-calib.html`（Chromium 实测）。
    fn input() -> IfcInput<'static> {
        static TREE: std::sync::OnceLock<Tree> = std::sync::OnceLock::new();
        let tree = TREE.get_or_init(Tree::new);
        IfcInput {
            tree,
            styled: &[],
            root_font: 16.0,
            viewport_width: 700.0,
            viewport_height: 1200.0,
            device_scale: 1.0,
        }
    }

    fn columns(min: &[f32], max: &[f32]) -> Columns {
        Columns {
            min: min.to_vec(),
            max: max.to_vec(),
            fixed: vec![None; min.len()],
            percent: vec![None; min.len()],
        }
    }

    fn close(actual: f32, expected: f32) -> bool {
        (actual - expected).abs() < 0.1
    }

    #[test]
    fn grow_distributes_extra_by_max_width() {
        // T1：三列都不可伸缩（min == max），余量按 max 比例分配。
        let columns = columns(&[32.67, 67.36, 211.77], &[32.67, 67.36, 211.77]);
        let widths = distribute_columns(&columns, 600.0, 0.0, false, None, &input());
        assert!(close(widths[0], 62.86), "{widths:?}");
        assert!(close(widths[1], 129.61), "{widths:?}");
        assert!(close(widths[2], 407.53), "{widths:?}");
    }

    #[test]
    fn grow_with_flexible_columns_still_uses_max_ratio() {
        // T2：可伸缩列也按 max 比例分余量。
        let columns = columns(
            &[45.70, 30.50, 32.67],
            &[184.00, 40.63, 32.67],
        );
        let widths = distribute_columns(&columns, 600.0, 0.0, false, None, &input());
        assert!(close(widths[0], 429.06), "{widths:?}");
        assert!(close(widths[1], 94.73), "{widths:?}");
        assert!(close(widths[2], 76.20), "{widths:?}");
    }

    #[test]
    fn shrink_distributes_extra_by_flex() {
        // T3：表格比 max 之和小，不可伸缩列取 max，其余按 (max − min) 比例分余量。
        let columns = columns(
            &[45.70, 30.50, 32.67],
            &[184.00, 40.63, 32.67],
        );
        let widths = distribute_columns(&columns, 200.0, 0.0, false, None, &input());
        assert!(close(widths[0], 130.61), "{widths:?}");
        assert!(close(widths[1], 36.70), "{widths:?}");
        assert!(close(widths[2], 32.67), "{widths:?}");
    }

    #[test]
    fn constrained_columns_keep_their_width() {
        // T10：50% 列取 300，100px（内容盒）列取 124，自动列吃掉余量。
        let mut columns = columns(&[51.47, 51.47, 27.47], &[51.47, 51.47, 27.47]);
        columns.percent[0] = Some(0.5);
        columns.fixed[1] = Some(124.0);
        let widths = distribute_columns(&columns, 600.0, 0.0, false, None, &input());
        assert!(close(widths[0], 300.0), "{widths:?}");
        assert!(close(widths[1], 124.0), "{widths:?}");
        assert!(close(widths[2], 176.0), "{widths:?}");
    }

    #[test]
    fn border_spacing_is_part_of_the_grid() {
        // T5：spacing 2px 时表格内容宽 = 列宽 + 3 × 2。
        let columns = columns(&[42.78, 67.36], &[42.78, 67.36]);
        let (min, max) = intrinsic_widths(&columns, 2.0);
        assert!(close(min, 116.14), "{min}");
        assert!(close(max, 116.14), "{max}");
    }

    #[test]
    fn fixed_layout_splits_remaining_width_evenly() {
        // T6：三列都没有指定宽度 → 平分 600。
        let columns = columns(&[32.67, 67.36, 211.77], &[32.67, 67.36, 211.77]);
        let widths = distribute_columns(&columns, 600.0, 0.0, true, None, &input());
        for width in &widths {
            assert!(close(*width, 200.0), "{widths:?}");
        }
    }

    #[test]
    fn row_height_is_the_tallest_cell() {
        let spec = TableSpec {
            root: 0,
            source: 0,
            columns: 2,
            groups: vec![GroupSpec {
                node: None,
                rows: vec![RowSpec {
                    node: None,
                    cells: vec![
                        CellSpec {
                            node: 1,
                            source: 0,
                            col: 0,
                            colspan: 1,
                            rowspan: 1,
                            valign: CellVAlign::Middle,
                        },
                        CellSpec {
                            node: 2,
                            source: 0,
                            col: 1,
                            colspan: 1,
                            rowspan: 1,
                            valign: CellVAlign::Middle,
                        },
                    ],
                }],
            }],
            captions_top: Vec::new(),
            captions_bottom: Vec::new(),
        };
        let rows = compute_rows(&spec, 0.0, &|cell| CellMetrics {
            natural: if cell.node == 1 { 36.0 } else { 76.0 },
            required: 0.0,
            baseline: None,
        });
        assert!(close(rows.heights[0], 76.0));
    }
}
