//! `LayoutEngine`：taffy 计算 + IFC 排版 + 绝对坐标累加 + 滚动内容尺寸。
//!
//! 一次布局分四步：
//!
//! 1. **原子行内盒固有尺寸**：按 id 降序（内层先算）用 taffy 子树布局求 max / min-content；
//! 2. **主 taffy 布局**：IFC 根是带 measure 上下文的叶子，回调里排整段行内内容；
//! 3. **IFC 最终排版**：按最终内容盒宽度重排，原子行内盒在此定稿并落位，片段追加到 `nodes`；
//! 4. **几何 / 滚动 / 文本**：把相对坐标累加成绝对坐标。
//!
//! 内部只持有一份可复用的 [`Scratch`]（taffy 树、id 映射、标记位、IFC 描述），
//! 每次布局只 `clear()`，不重新分配。

use folio_style::{StyledNode, Tree};
use folio_text::TextEngine;
use taffy::{
    AvailableSpace, LayoutInput, LayoutOutput, NodeId as TaffyNodeId, Size, Style, TaffyTree,
};

use crate::inline::{layout_ifc, AtomicInfo, Emitter, Ifc, IfcInput, InlineItem, InlinePos};
use crate::measure::{final_text, measure_node};
use crate::style_map::MapCtx;
use crate::table::{CellInfo, TableData};
use crate::tree::{
    Builder, Scratch, FLAG_ATOMIC, FLAG_BARE, FLAG_FIXED, FLAG_IFC, FLAG_MANUAL, FLAG_OOF,
    FLAG_POSITIONED,
};
use crate::{LayoutId, LayoutKind, LayoutNode, LayoutOptions, LayoutTree};

/// 布局引擎：持有可复用的 taffy 树与映射表。
pub struct LayoutEngine {
    scratch: Scratch,
}

impl Default for LayoutEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl LayoutEngine {
    pub fn new() -> Self {
        Self {
            scratch: Scratch::new(),
        }
    }

    /// 计算整棵树的布局。`styled` 与 `tree` 长度不一致时缺项退化为默认样式，不会 panic。
    pub fn layout(
        &mut self,
        tree: &Tree,
        styled: &[StyledNode],
        options: &LayoutOptions,
        text: &mut TextEngine,
    ) -> LayoutTree {
        self.scratch.reset();

        let viewport_width = sanitize_viewport(options.viewport_width);
        let viewport_height = sanitize_viewport(options.viewport_height);
        let device_scale = sanitize_scale(options.device_scale);
        let root_font = root_font_size(tree, styled);
        let ctx = MapCtx {
            root_font_size: root_font,
            viewport_width,
            viewport_height,
            device_scale,
        };

        let (mut nodes, mut index) = Builder::new(&mut self.scratch, tree, styled, ctx).build();
        let mut atomic_info: Vec<Option<AtomicInfo>> = vec![None; nodes.len()];

        let input = IfcInput {
            tree,
            styled,
            root_font,
            viewport_width,
            viewport_height,
            device_scale,
        };

        // 阶段 1：原子行内盒的固有尺寸（id 降序 → 内层先算）。
        let atomic_ids: Vec<LayoutId> = self.scratch.atomics.iter().rev().copied().collect();
        for &id in &atomic_ids {
            let Some(taffy_id) = self.scratch.taffy_ids.get(id).copied().flatten() else {
                continue;
            };
            let (max_size, min_size, baseline, margin);
            {
                let Scratch {
                    taffy,
                    taffy_ids,
                    ifcs,
                    flags,
                    tables,
                    cells,
                    pins,
                    ..
                } = &mut self.scratch;
                let table_data = TableData {
                    specs: &*tables,
                    cells: &*cells,
                    pins: &*pins,
                };
                compute_subtree(
                    taffy,
                    taffy_id,
                    Size {
                        width: AvailableSpace::MaxContent,
                        height: AvailableSpace::MaxContent,
                    },
                    &nodes,
                    ifcs,
                    flags,
                    &input,
                    &atomic_info,
                    &table_data,
                    text,
                );
                max_size = read_size(taffy, taffy_id);
                baseline = atomic_baseline(
                    id,
                    &nodes,
                    taffy,
                    taffy_ids,
                    ifcs,
                    flags,
                    &input,
                    &atomic_info,
                    text,
                );
                compute_subtree(
                    taffy,
                    taffy_id,
                    Size {
                        width: AvailableSpace::MinContent,
                        height: AvailableSpace::MaxContent,
                    },
                    &nodes,
                    ifcs,
                    flags,
                    &input,
                    &atomic_info,
                    &table_data,
                    text,
                );
                min_size = read_size(taffy, taffy_id);
                margin = read_margin(id, &nodes, styled, &input);
            }
            atomic_info[id] = Some(AtomicInfo {
                max_width: max_size.0,
                min_width: min_size.0,
                width: max_size.0,
                height: max_size.1,
                margin,
                baseline,
            });
        }

        // 阶段 1b：表格单元格的固有尺寸（表格 id 降序 → 内层表格先算）。
        let table_ids: Vec<LayoutId> = (0..nodes.len())
            .filter(|&id| self.scratch.tables.get(id).is_some_and(|spec| spec.is_some()))
            .rev()
            .collect();
        for id in table_ids {
            let Some(spec) = self.scratch.tables[id].clone() else {
                continue;
            };
            for cell in spec.cells() {
                let Some(taffy_id) = self.scratch.taffy_ids.get(cell.node).copied().flatten() else {
                    continue;
                };
                let (max_size, min_size);
                {
                    let Scratch {
                        taffy,
                        ifcs,
                        flags,
                        tables,
                        cells,
                        pins,
                        ..
                    } = &mut self.scratch;
                    let table_data = TableData {
                        specs: &*tables,
                        cells: &*cells,
                        pins: &*pins,
                    };
                    compute_subtree(
                        taffy,
                        taffy_id,
                        Size {
                            width: AvailableSpace::MaxContent,
                            height: AvailableSpace::MaxContent,
                        },
                        &nodes,
                        ifcs,
                        flags,
                        &input,
                        &atomic_info,
                        &table_data,
                        text,
                    );
                    max_size = read_size(taffy, taffy_id);
                    compute_subtree(
                        taffy,
                        taffy_id,
                        Size {
                            width: AvailableSpace::MinContent,
                            height: AvailableSpace::MaxContent,
                        },
                        &nodes,
                        ifcs,
                        flags,
                        &input,
                        &atomic_info,
                        &table_data,
                        text,
                    );
                    min_size = read_size(taffy, taffy_id);
                }
                if let Some(slot) = self.scratch.cells.get_mut(cell.node) {
                    *slot = Some(CellInfo {
                        min_width: min_size.0,
                        max_width: max_size.0,
                        max_height: max_size.1,
                    });
                }
            }
        }

        // 阶段 2：主 taffy 布局（表格 pin 变化时重跑，最多 4 轮收敛）。
        let has_tables = self.scratch.tables.iter().any(|spec| spec.is_some());
        let mut round = 0u32;
        loop {
            if !self.scratch.tops.is_empty() {
                let available = Size {
                    width: AvailableSpace::Definite(viewport_width),
                    height: AvailableSpace::Definite(viewport_height),
                };
                let Scratch {
                    taffy,
                    taffy_ids,
                    tops,
                    ifcs,
                    flags,
                    tables,
                    cells,
                    pins,
                    ..
                } = &mut self.scratch;
                let table_data = TableData {
                    specs: &*tables,
                    cells: &*cells,
                    pins: &*pins,
                };
                let mut measure = |inputs: LayoutInput,
                                   _node: TaffyNodeId,
                                   context: Option<&mut LayoutId>,
                                   style: &Style|
                 -> LayoutOutput {
                    measure_node(
                        inputs,
                        style,
                        context,
                        &nodes,
                        ifcs,
                        flags,
                        &input,
                        &atomic_info,
                        &table_data,
                        text,
                    )
                };
                for &top in tops.iter() {
                    if let Some(taffy_id) = taffy_ids.get(top).copied().flatten() {
                        let _ = taffy.compute_layout_with_measure(taffy_id, available, &mut measure);
                    }
                }
            }
            if !has_tables {
                break;
            }
            let changed = crate::table::layout_tables(
                &mut self.scratch,
                &mut nodes,
                &input,
                &atomic_info,
                text,
            );
            round += 1;
            if !changed || round >= 4 {
                break;
            }
        }

        // 阶段 3：IFC 最终排版（片段追加到 `nodes` 末尾）。
        {
            let Scratch {
                taffy,
                taffy_ids,
                ifcs,
                flags,
                inline_pos,
                tables,
                cells,
                pins,
                ..
            } = &mut self.scratch;
            let table_data = TableData {
                specs: &*tables,
                cells: &*cells,
                pins: &*pins,
            };
            let mut final_ctx = FinalCtx {
                tree,
                styled,
                taffy,
                taffy_ids,
                ifcs,
                flags,
                inline_pos,
                atomic_info: &mut atomic_info,
                tables: table_data,
                nodes: &mut nodes,
                index: &mut index,
                baselines: Vec::new(),
                done: Vec::new(),
                root_font,
                viewport_width,
                viewport_height,
                device_scale,
            };
            final_ctx.run(text);
        }

        // 阶段 4：几何 / 滚动 / 文本。
        resolve_geometry(&mut self.scratch, &mut nodes);
        crate::table::align_cells(&self.scratch, &mut nodes);
        crate::table::apply_table_heights(&self.scratch, &mut nodes);
        center_form_controls(tree, styled, &mut nodes);
        resolve_scroll(&mut self.scratch, &mut nodes);
        final_text(&mut nodes, &self.scratch.flags, tree, styled, text);

        LayoutTree {
            nodes,
            root: self.scratch.tops.first().copied(),
            index,
        }
    }
}

fn sanitize_viewport(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

/// 设备像素比：非法值退化为 1。
fn sanitize_scale(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        1.0
    }
}

/// `rem` 基准：根元素的计算字号。
fn root_font_size(tree: &Tree, styled: &[StyledNode]) -> f32 {
    tree.root()
        .and_then(|root| styled.get(root))
        .map(|entry| entry.style.font_size)
        .filter(|size| size.is_finite() && *size > 0.0)
        .unwrap_or(16.0)
}

/// taffy 读回的盒模型数据（已消毒）。
#[derive(Debug, Clone, Copy)]
pub(crate) struct Metrics {
    pub(crate) location_x: f32,
    pub(crate) location_y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) border: [f32; 4],
    pub(crate) padding: [f32; 4],
}

impl Metrics {
    pub(crate) const ZERO: Self = Self {
        location_x: 0.0,
        location_y: 0.0,
        width: 0.0,
        height: 0.0,
        border: [0.0; 4],
        padding: [0.0; 4],
    };
}

fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

pub(crate) fn metrics_of(taffy: &TaffyTree<LayoutId>, taffy_id: TaffyNodeId) -> Metrics {
    let Ok(layout) = taffy.layout(taffy_id) else {
        return Metrics::ZERO;
    };
    Metrics {
        location_x: finite_or_zero(layout.location.x),
        location_y: finite_or_zero(layout.location.y),
        width: finite_or_zero(layout.size.width),
        height: finite_or_zero(layout.size.height),
        border: [
            finite_or_zero(layout.border.top),
            finite_or_zero(layout.border.right),
            finite_or_zero(layout.border.bottom),
            finite_or_zero(layout.border.left),
        ],
        padding: [
            finite_or_zero(layout.padding.top),
            finite_or_zero(layout.padding.right),
            finite_or_zero(layout.padding.bottom),
            finite_or_zero(layout.padding.left),
        ],
    }
}

fn read_metrics(scratch: &Scratch, index: usize) -> Metrics {
    let Some(taffy_id) = scratch.taffy_ids.get(index).copied().flatten() else {
        return Metrics::ZERO;
    };
    metrics_of(&scratch.taffy, taffy_id)
}

fn read_size(taffy: &TaffyTree<LayoutId>, taffy_id: TaffyNodeId) -> (f32, f32) {
    let metrics = metrics_of(taffy, taffy_id);
    (metrics.width, metrics.height)
}

/// 原子行内盒的外边距 `[上, 右, 下, 左]`。
fn read_margin(
    id: LayoutId,
    nodes: &[LayoutNode],
    styled: &[StyledNode],
    input: &IfcInput<'_>,
) -> [f32; 4] {
    let Some(node) = nodes.get(id) else {
        return [0.0; 4];
    };
    let style = crate::inline::box_style(styled, node.source, node.kind);
    let basis = None;
    let ctx = folio_values::LengthCtx::new(
        basis,
        crate::inline::finite_font(style),
        input.root_font,
        input.viewport_width,
        input.viewport_height,
    );
    let side = |length: &folio_values::Length| {
        length
            .resolve(&ctx)
            .filter(|value| value.is_finite())
            .unwrap_or(0.0)
    };
    [
        side(&style.margin.top),
        side(&style.margin.right),
        side(&style.margin.bottom),
        side(&style.margin.left),
    ]
}

/// 独立布局一棵 taffy 子树（原子行内盒 / 表格单元格 / 顶层）。
#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_subtree(
    taffy: &mut TaffyTree<LayoutId>,
    taffy_id: TaffyNodeId,
    available: Size<AvailableSpace>,
    nodes: &[LayoutNode],
    ifcs: &[Option<Ifc>],
    flags: &[u16],
    input: &IfcInput<'_>,
    atomics: &[Option<AtomicInfo>],
    tables: &TableData<'_>,
    text: &mut TextEngine,
) {
    let mut measure = |inputs: LayoutInput,
                       _node: TaffyNodeId,
                       context: Option<&mut LayoutId>,
                       style: &Style|
     -> LayoutOutput {
        measure_node(
            inputs,
            style,
            context,
            nodes,
            ifcs,
            flags,
            input,
            atomics,
            tables,
            text,
        )
    };
    let _ = taffy.compute_layout_with_measure(taffy_id, available, &mut measure);
}

/// 子树里最后一个 IFC 根（id 最大者）。
fn last_ifc_root(nodes: &[LayoutNode], flags: &[u16], id: LayoutId) -> Option<LayoutId> {
    let mut best = None;
    let mut stack = vec![id];
    let mut guard = 0usize;
    while let Some(current) = stack.pop() {
        guard += 1;
        if guard > 100_000 {
            break;
        }
        if current != id && flags.get(current).copied().unwrap_or(0) & FLAG_IFC != 0 {
            best = Some(best.map_or(current, |existing: LayoutId| existing.max(current)));
        }
        if let Some(node) = nodes.get(current) {
            stack.extend(node.children.iter().copied());
        }
    }
    best
}

/// 节点相对 `ancestor` border box 原点的偏移（沿父链累加 taffy 的 `location`）。
pub(crate) fn rel_offset(
    nodes: &[LayoutNode],
    taffy: &TaffyTree<LayoutId>,
    taffy_ids: &[Option<TaffyNodeId>],
    from: LayoutId,
    ancestor: LayoutId,
) -> (f32, f32) {
    let mut x = 0.0f32;
    let mut y = 0.0f32;
    let mut current = from;
    let mut guard = 0usize;
    while current != ancestor && guard < 4096 {
        guard += 1;
        if let Some(taffy_id) = taffy_ids.get(current).copied().flatten() {
            let metrics = metrics_of(taffy, taffy_id);
            x += metrics.location_x;
            y += metrics.location_y;
        }
        match nodes.get(current).and_then(|node| node.parent) {
            Some(parent) => current = parent,
            None => break,
        }
    }
    (x, y)
}

/// 基线推导的共享上下文（phase 1 固有尺寸期与 phase 3 最终排版期共用）。
struct BaselineCtx<'a> {
    nodes: &'a [LayoutNode],
    taffy: &'a TaffyTree<LayoutId>,
    taffy_ids: &'a [Option<TaffyNodeId>],
    ifcs: &'a [Option<Ifc>],
    flags: &'a [u16],
    input: &'a IfcInput<'a>,
    atomics: &'a [Option<AtomicInfo>],
    /// phase 3 已有定稿基线；phase 1 为 `None`（现算）。
    baselines: Option<&'a [Option<f32>]>,
}

impl BaselineCtx<'_> {
    fn metrics(&self, id: LayoutId) -> Metrics {
        self.taffy_ids
            .get(id)
            .copied()
            .flatten()
            .map_or(Metrics::ZERO, |taffy_id| metrics_of(self.taffy, taffy_id))
    }

    fn content_width(&self, id: LayoutId) -> f32 {
        let metrics = self.metrics(id);
        (metrics.width - horizontal(metrics.border) - horizontal(metrics.padding)).max(0.0)
    }

    /// IFC 根的末行基线（相对它的内容盒顶部）。
    fn ifc_last_baseline(&self, id: LayoutId, text: &mut TextEngine) -> Option<f32> {
        if let Some(baselines) = self.baselines {
            return baselines.get(id).copied().flatten();
        }
        let spec = self.ifcs.get(id)?.as_ref()?;
        let result = layout_ifc(
            self.input,
            spec,
            Some(self.content_width(id)),
            self.atomics,
            text,
            None,
        );
        result.last_baseline
    }

    /// 弹性 / 网格容器的基线（相对容器边框盒顶部）：文档顺序里第一个带基线的子项
    /// （CSS Flexbox §8.5 / CSS Grid §11.2）。
    fn container_baseline(&self, id: LayoutId, text: &mut TextEngine) -> Option<f32> {
        let children = &self.nodes.get(id)?.children;
        for &child in children {
            if self.flags.get(child).copied().unwrap_or(0) & FLAG_OOF != 0 {
                continue;
            }
            let Some(baseline) = self.item_baseline(child, text) else {
                continue;
            };
            let (_, rel_y) = rel_offset(self.nodes, self.taffy, self.taffy_ids, child, id);
            return Some(rel_y + baseline);
        }
        None
    }

    /// 子项自身的基线（相对它的边框盒顶部）；没有行内内容时返回 `None`。
    fn item_baseline(&self, child: LayoutId, text: &mut TextEngine) -> Option<f32> {
        let node = self.nodes.get(child)?;
        if self.flags.get(child).copied().unwrap_or(0) & FLAG_IFC != 0 {
            let metrics = self.metrics(child);
            let last = self.ifc_last_baseline(child, text)?;
            return Some(metrics.border[0] + metrics.padding[0] + last);
        }
        if matches!(
            node.kind,
            LayoutKind::Text | LayoutKind::Before | LayoutKind::After | LayoutKind::Placeholder
        ) {
            // 文本叶子：按 taffy 度量现算首行基线（与 `final_text` 同一套参数）。
            let metrics = self.metrics(child);
            return crate::measure::text_baseline(
                node.kind,
                node.source,
                self.content_width(child),
                metrics.border[0] + metrics.padding[0],
                self.input.tree,
                self.input.styled,
                text,
            );
        }
        let style = crate::inline::box_style(self.input.styled, node.source, node.kind);
        if style.display.is_flex_or_grid() {
            return self.container_baseline(child, text);
        }
        let target = last_ifc_root(self.nodes, self.flags, child)?;
        let (_, rel_y) = rel_offset(self.nodes, self.taffy, self.taffy_ids, target, child);
        let metrics = self.metrics(target);
        let last = self.ifc_last_baseline(target, text)?;
        Some(rel_y + metrics.border[0] + metrics.padding[0] + last)
    }

    /// 原子行内盒的基线（相对外边距盒顶部）。
    ///
    /// - 弹性 / 网格容器（`inline-flex` / `inline-grid`）：第一个带基线的子项，
    ///   与 `overflow` 无关——CSS 2.1 的「行内块 + overflow ≠ visible → 外边距盒底边」
    ///   只约束 `inline-block`；
    /// - 其余：自身或子树里最后一个 IFC 根的末行基线；
    /// - 都没有：外边距盒底边（被替换元素 / 无行内内容的 `inline-block`）。
    fn atomic_baseline(
        &self,
        id: LayoutId,
        margin: [f32; 4],
        height: f32,
        text: &mut TextEngine,
    ) -> f32 {
        let bottom = margin[0] + height + margin[2];
        let node = self.nodes.get(id);
        let is_container = node.is_some_and(|node| {
            let style = crate::inline::box_style(self.input.styled, node.source, node.kind);
            style.display.is_flex_or_grid()
        });
        if is_container {
            if let Some(baseline) = self.container_baseline(id, text) {
                return margin[0] + baseline;
            }
            // 没有任何子项带基线：从第一个子项的边框盒底边合成。
            if let Some(&first) = node.and_then(|node| node.children.first()) {
                let (_, rel_y) = rel_offset(self.nodes, self.taffy, self.taffy_ids, first, id);
                return margin[0] + rel_y + self.metrics(first).height;
            }
            return bottom;
        }
        let target = if self.flags.get(id).copied().unwrap_or(0) & FLAG_IFC != 0 {
            Some(id)
        } else {
            last_ifc_root(self.nodes, self.flags, id)
        };
        let Some(target) = target else {
            return bottom;
        };
        let Some(last) = self.ifc_last_baseline(target, text) else {
            return bottom;
        };
        let metrics = self.metrics(target);
        let (_, rel_y) = if target == id {
            (0.0, 0.0)
        } else {
            rel_offset(self.nodes, self.taffy, self.taffy_ids, target, id)
        };
        margin[0] + rel_y + metrics.border[0] + metrics.padding[0] + last
    }
}

/// 原子行内盒的基线（相对外边距盒顶部），phase 1 固有尺寸期。
#[allow(clippy::too_many_arguments)]
fn atomic_baseline(
    id: LayoutId,
    nodes: &[LayoutNode],
    taffy: &TaffyTree<LayoutId>,
    taffy_ids: &[Option<TaffyNodeId>],
    ifcs: &[Option<Ifc>],
    flags: &[u16],
    input: &IfcInput<'_>,
    atomics: &[Option<AtomicInfo>],
    text: &mut TextEngine,
) -> f32 {
    let margin = read_margin(id, nodes, input.styled, input);
    let Some(taffy_id) = taffy_ids.get(id).copied().flatten() else {
        return 0.0;
    };
    let metrics = metrics_of(taffy, taffy_id);
    let ctx = BaselineCtx {
        nodes,
        taffy,
        taffy_ids,
        ifcs,
        flags,
        input,
        atomics,
        baselines: None,
    };
    ctx.atomic_baseline(id, margin, metrics.height, text)
}

/// IFC 最终排版期的工作上下文。
struct FinalCtx<'a> {
    tree: &'a Tree,
    styled: &'a [StyledNode],
    taffy: &'a mut TaffyTree<LayoutId>,
    taffy_ids: &'a [Option<TaffyNodeId>],
    ifcs: &'a [Option<Ifc>],
    flags: &'a mut Vec<u16>,
    inline_pos: &'a mut Vec<Option<InlinePos>>,
    atomic_info: &'a mut Vec<Option<AtomicInfo>>,
    tables: TableData<'a>,
    nodes: &'a mut Vec<LayoutNode>,
    index: &'a mut [Option<LayoutId>],
    /// IFC 根 → 末行基线（相对其内容盒原点）。
    baselines: Vec<Option<f32>>,
    done: Vec<bool>,
    root_font: f32,
    viewport_width: f32,
    viewport_height: f32,
    device_scale: f32,
}

impl FinalCtx<'_> {
    fn run(&mut self, text: &mut TextEngine) {
        let count = self.nodes.len();
        self.baselines = vec![None; count];
        self.done = vec![false; count];
        let roots: Vec<LayoutId> = (0..count)
            .filter(|id| self.ifcs.get(*id).is_some_and(|ifc| ifc.is_some()))
            .collect();
        for root in roots {
            if self.done.get(root).copied().unwrap_or(false) {
                continue;
            }
            self.finalize_root(root, text);
        }
    }

    /// 排一个 IFC 根：先把它的原子行内盒定稿，再排本 IFC。
    fn finalize_root(&mut self, root: LayoutId, text: &mut TextEngine) {
        self.done[root] = true;
        let Some(Some(spec)) = self.ifcs.get(root) else {
            return;
        };
        let spec = spec.clone();
        let metrics = self.metrics_of(root);
        let content_width = (metrics.width - horizontal(metrics.border) - horizontal(metrics.padding))
            .max(0.0);

        let mut atomics = Vec::new();
        collect_atomics(&spec.items, &mut atomics);
        for atomic in atomics {
            self.finalize_atomic(atomic, content_width, text);
        }

        let input = IfcInput {
            tree: self.tree,
            styled: self.styled,
            root_font: self.root_font,
            viewport_width: self.viewport_width,
            viewport_height: self.viewport_height,
            device_scale: self.device_scale,
        };
        let mut emitter = Emitter {
            nodes: self.nodes,
            index: self.index,
            flags: self.flags,
            inline_pos: self.inline_pos,
        };
        let result = layout_ifc(
            &input,
            &spec,
            Some(content_width),
            self.atomic_info,
            text,
            Some((&mut emitter, root)),
        );
        self.baselines[root] = result.last_baseline;
    }

    fn metrics_of(&self, id: LayoutId) -> Metrics {
        let Some(taffy_id) = self.taffy_ids.get(id).copied().flatten() else {
            return Metrics::ZERO;
        };
        metrics_of(self.taffy, taffy_id)
    }

    /// 原子行内盒定稿：shrink-to-fit 宽度 → taffy 子树布局 → 嵌套 IFC 最终排版 → 基线。
    fn finalize_atomic(&mut self, id: LayoutId, avail: f32, text: &mut TextEngine) {
        let Some(taffy_id) = self.taffy_ids.get(id).copied().flatten() else {
            return;
        };
        let Some(info) = self.atomic_info.get(id).copied().flatten() else {
            return;
        };
        // 指定了确定宽度的原子盒按 CSS 解析（百分比相对包含块内容宽），不再 shrink-to-fit。
        let definite = self.nodes.get(id).is_some_and(|node| {
            let style = crate::inline::box_style(self.styled, node.source, node.kind);
            let ctx = folio_values::LengthCtx::new(
                None,
                crate::inline::finite_font(style),
                self.root_font,
                self.viewport_width,
                self.viewport_height,
            );
            crate::style_map::is_definite_size(&style.width, &ctx)
        });
        let used = info.min_width.max(avail.min(info.max_width)).max(0.0);
        let available = if definite {
            Size {
                width: AvailableSpace::Definite(avail),
                height: AvailableSpace::MaxContent,
            }
        } else if used >= info.max_width {
            Size {
                width: AvailableSpace::MaxContent,
                height: AvailableSpace::MaxContent,
            }
        } else {
            Size {
                width: AvailableSpace::Definite(used),
                height: AvailableSpace::MaxContent,
            }
        };
        {
            let input = IfcInput {
                tree: self.tree,
                styled: self.styled,
                root_font: self.root_font,
                viewport_width: self.viewport_width,
                viewport_height: self.viewport_height,
                device_scale: self.device_scale,
            };
            compute_subtree(
                self.taffy,
                taffy_id,
                available,
                self.nodes,
                self.ifcs,
                self.flags,
                &input,
                self.atomic_info,
                &self.tables,
                text,
            );
        }
        let size = read_size(self.taffy, taffy_id);

        // 嵌套 IFC 最终排版（按 id 升序，外层先）。
        let mut nested = Vec::new();
        collect_ifc_roots(self.nodes, self.flags, id, &mut nested);
        for root in nested {
            if self.done.get(root).copied().unwrap_or(false) {
                continue;
            }
            self.finalize_root(root, text);
        }

        let margin = read_margin(
            id,
            self.nodes,
            self.styled,
            &IfcInput {
                tree: self.tree,
                styled: self.styled,
                root_font: self.root_font,
                viewport_width: self.viewport_width,
                viewport_height: self.viewport_height,
                device_scale: self.device_scale,
            },
        );
        let baseline = self.atomic_baseline_final(id, margin, size.1, text);
        self.atomic_info[id] = Some(AtomicInfo {
            max_width: info.max_width,
            min_width: info.min_width,
            width: size.0,
            height: size.1,
            margin,
            baseline,
        });
    }

    fn atomic_baseline_final(
        &self,
        id: LayoutId,
        margin: [f32; 4],
        height: f32,
        text: &mut TextEngine,
    ) -> f32 {
        let input = IfcInput {
            tree: self.tree,
            styled: self.styled,
            root_font: self.root_font,
            viewport_width: self.viewport_width,
            viewport_height: self.viewport_height,
            device_scale: self.device_scale,
        };
        let ctx = BaselineCtx {
            nodes: self.nodes,
            taffy: self.taffy,
            taffy_ids: self.taffy_ids,
            ifcs: self.ifcs,
            flags: self.flags,
            input: &input,
            atomics: self.atomic_info,
            baselines: Some(&self.baselines),
        };
        ctx.atomic_baseline(id, margin, height, text)
    }
}

fn collect_atomics(items: &[InlineItem], out: &mut Vec<LayoutId>) {
    for item in items {
        match item {
            InlineItem::Atomic { layout, .. } => out.push(*layout),
            InlineItem::Inline { children, .. } => collect_atomics(children, out),
            InlineItem::Text { .. } => {}
        }
    }
}

fn collect_ifc_roots(nodes: &[LayoutNode], flags: &[u16], id: LayoutId, out: &mut Vec<LayoutId>) {
    let mut stack = vec![id];
    let mut guard = 0usize;
    while let Some(current) = stack.pop() {
        guard += 1;
        if guard > 100_000 {
            break;
        }
        if current != id && flags.get(current).copied().unwrap_or(0) & FLAG_IFC != 0 {
            out.push(current);
        }
        if let Some(node) = nodes.get(current) {
            stack.extend(node.children.iter().copied());
        }
    }
    out.sort_unstable();
    out.dedup();
}

/// 顶层祖先；自身就是顶层时返回 `None`（`location` 相对初始包含块）。
fn top_level(nodes: &[LayoutNode], index: usize) -> Option<LayoutId> {
    let mut current = index;
    while let Some(parent) = nodes.get(current).and_then(|node| node.parent) {
        current = parent;
    }
    (current != index).then_some(current)
}

/// 偏移父节点：taffy 的 `location` 相对谁。
///
/// - 流内盒子：父节点（taffy 的 `location` 相对父节点 **border box** 原点）；
/// - `absolute`：最近的 positioned 祖先（其 padding box），没有则由 taffy 根定位通道以视口为包含块；
/// - `fixed`：始终由根定位通道以视口为包含块。
fn offset_parent(flags: &[u16], nodes: &[LayoutNode], index: usize) -> Option<LayoutId> {
    let flag = flags.get(index).copied().unwrap_or(0);
    let parent = nodes.get(index)?.parent;
    if flag & FLAG_OOF == 0 {
        return parent;
    }
    if flag & FLAG_FIXED != 0 {
        return top_level(nodes, index);
    }
    let mut current = parent;
    while let Some(ancestor) = current {
        if flags.get(ancestor).copied().unwrap_or(0) & FLAG_POSITIONED != 0 {
            return Some(ancestor);
        }
        current = nodes.get(ancestor).and_then(|node| node.parent);
    }
    top_level(nodes, index)
}

/// 把 taffy 的相对坐标累加成视口绝对坐标，并填好盒模型字段。
fn resolve_geometry(scratch: &mut Scratch, nodes: &mut [LayoutNode]) {
    scratch.offset_parents.clear();
    scratch.offset_parents.reserve(nodes.len());
    for (index, _) in nodes.iter().enumerate() {
        let parent = offset_parent(&scratch.flags, nodes, index);
        scratch.offset_parents.push(parent);
    }

    let mut index = 0;
    while index < nodes.len() {
        let flag = scratch.flags.get(index).copied().unwrap_or(0);
        let (head, tail) = nodes.split_at_mut(index);
        let node = &mut tail[0];

        if flag & FLAG_MANUAL != 0 {
            // 片段几何已由 IFC 写入（相对 IFC 根内容盒原点），这里只做平移。
            let Some(pos) = scratch.inline_pos.get(index).copied().flatten() else {
                index += 1;
                continue;
            };
            let Some(root) = head.get(pos.root) else {
                index += 1;
                continue;
            };
            let dx = root.content_x;
            let dy = root.content_y;
            node.x += dx;
            node.y += dy;
            node.text_x += dx;
            node.text_y += dy;
            node.content_x = node.x + node.border[3] + node.padding[3];
            node.content_y = node.y + node.border[0] + node.padding[0];
            node.content_width = (node.width - horizontal(node.border) - horizontal(node.padding))
                .max(0.0);
            node.content_height =
                (node.height - vertical(node.border) - vertical(node.padding)).max(0.0);
            index += 1;
            continue;
        }

        let metrics = read_metrics(scratch, index);
        if flag & FLAG_ATOMIC != 0 {
            // 原子行内盒：位置由 IFC 决定，尺寸 / 盒模型来自独立布局的 taffy 子树。
            if let Some(pos) = scratch.inline_pos.get(index).copied().flatten() {
                if let Some(root) = head.get(pos.root) {
                    node.x = root.content_x + pos.x;
                    node.y = root.content_y + pos.y;
                }
            }
        } else {
            // 偏移父节点恒为祖先（id 更小），所以在 `split_at_mut` 的前半段里读。
            let parent = scratch
                .offset_parents
                .get(index)
                .copied()
                .flatten()
                .filter(|parent| *parent < index);
            let origin = parent.map_or((0.0, 0.0), |parent| (head[parent].x, head[parent].y));
            node.x = origin.0 + metrics.location_x;
            node.y = origin.1 + metrics.location_y;
        }
        node.width = metrics.width;
        node.height = metrics.height;
        node.border = metrics.border;
        node.padding = metrics.padding;
        if flag & FLAG_BARE != 0 {
            // 裸匿名块盒：几何归零，绘制层因此不产生任何装饰。
            node.width = 0.0;
            node.height = 0.0;
        }
        node.content_x = node.x + metrics.border[3] + metrics.padding[3];
        node.content_y = node.y + metrics.border[0] + metrics.padding[0];
        node.content_width =
            (node.width - horizontal(metrics.border) - horizontal(metrics.padding)).max(0.0);
        node.content_height =
            (node.height - vertical(metrics.border) - vertical(metrics.padding)).max(0.0);
        index += 1;
    }
}

/// 表单按钮的内容在内容盒里垂直居中。
///
/// Blink 的 `LayoutButton` 把内容当成一个匿名块，在内容盒里上下居中；普通块级盒
/// 没有这个行为。偏移量是 `(内容高 − 子内容高) / 2`，子内容高取「内容盒顶边到最靠下
/// 的流内子盒底边」，与 Blink 用匿名块高度算居中一致。
///
/// 只处理 `<button>` 与 `<input type="button|submit|reset">` 且 `display` 为块级 /
/// 行内块级的情形：`display: flex` / `grid` 的按钮在 Blink 里走的是弹性 / 网格盒，
/// 自身的 `align-items` 已经负责居中，再叠一层就重复了。
fn center_form_controls(tree: &Tree, styled: &[StyledNode], nodes: &mut [LayoutNode]) {
    for index in 0..nodes.len() {
        if nodes[index].children.is_empty()
            || !(is_button_like(tree, styled, &nodes[index])
                || is_menulist(tree, styled, &nodes[index]))
        {
            continue;
        }
        let (top, content_height) = (nodes[index].content_y, nodes[index].content_height);
        let mut bottom = top;
        for &child in &nodes[index].children {
            if let Some(node) = nodes.get(child) {
                bottom = bottom.max(node.y + node.height);
            }
        }
        let offset = (content_height - (bottom - top).max(0.0)) / 2.0;
        if !offset.is_finite() || offset == 0.0 {
            continue;
        }
        for child in nodes[index].children.clone() {
            shift_subtree(nodes, child, offset, 0);
        }
    }
}

/// 布局盒是否为闭合 `<select>`（menulist）：Chromium 把选中项标签在内容盒里垂直居中。
fn is_menulist(tree: &Tree, styled: &[StyledNode], node: &LayoutNode) -> bool {
    if !crate::tree::is_closed_select(tree, node.source) {
        return false;
    }
    styled.get(node.source).is_none_or(|entry| {
        matches!(
            entry.style.display,
            folio_style::computed::Display::Block | folio_style::computed::Display::InlineBlock
        )
    })
}

/// 布局盒是否为「内容垂直居中」的表单按钮。
fn is_button_like(tree: &Tree, styled: &[StyledNode], node: &LayoutNode) -> bool {
    let source = node.source;
    if source >= tree.len() || !tree.is_element(source) {
        return false;
    }
    let button_like = match tree.node(source).tag.as_str() {
        "button" => true,
        "input" => matches!(
            tree.attr(source, "type"),
            Some("button" | "submit" | "reset")
        ),
        _ => false,
    };
    if !button_like {
        return false;
    }
    styled.get(source).is_none_or(|entry| {
        matches!(
            entry.style.display,
            folio_style::computed::Display::Block | folio_style::computed::Display::InlineBlock
        )
    })
}

/// 把一棵子树整体下移 `dy`。
pub(crate) fn shift_subtree(nodes: &mut [LayoutNode], id: LayoutId, dy: f32, depth: u32) {
    if depth >= MAX_SHIFT_DEPTH {
        return;
    }
    let Some(node) = nodes.get_mut(id) else {
        return;
    };
    node.y += dy;
    node.content_y += dy;
    node.text_y += dy;
    for child in node.children.clone() {
        shift_subtree(nodes, child, dy, depth + 1);
    }
}

/// `shift_subtree` 的递归深度上限（`children` 成环时防止栈溢出）。
const MAX_SHIFT_DEPTH: u32 = 512;

fn horizontal(edges: [f32; 4]) -> f32 {
    edges[1] + edges[3]
}
fn vertical(edges: [f32; 4]) -> f32 {
    edges[0] + edges[2]
}

/// 滚动内容尺寸（CSS `scrollWidth` / `scrollHeight`）。
///
/// 从 padding box 原点量到「自身 padding box 边界」与「后代 border box 边界 + 末尾内边距」
/// 的较大者：没有溢出时等于 padding box 尺寸（不画滚动条），溢出时把末尾内边距算进去，
/// 与浏览器可滚动范围一致。
fn resolve_scroll(scratch: &mut Scratch, nodes: &mut [LayoutNode]) {
    scratch.reach.clear();
    scratch.reach.resize(nodes.len(), (0.0, 0.0));
    // 子节点 id 恒大于父节点，逆序遍历即「先子后父」。
    for (index, node) in nodes.iter().enumerate().rev() {
        let mut right = node.x + node.width;
        let mut bottom = node.y + node.height;
        for &child in &node.children {
            if let Some(&(child_right, child_bottom)) = scratch.reach.get(child) {
                right = right.max(child_right);
                bottom = bottom.max(child_bottom);
            }
        }
        scratch.reach[index] = (right, bottom);
    }
    for node in nodes.iter_mut() {
        let mut desc_right = f32::NEG_INFINITY;
        let mut desc_bottom = f32::NEG_INFINITY;
        for &child in &node.children {
            if let Some(&(child_right, child_bottom)) = scratch.reach.get(child) {
                desc_right = desc_right.max(child_right);
                desc_bottom = desc_bottom.max(child_bottom);
            }
        }
        let (padding_x, padding_y, padding_width, padding_height) = node.padding_rect();
        node.scroll_width = (desc_right - padding_x + node.padding[1]).max(padding_width);
        node.scroll_height = (desc_bottom - padding_y + node.padding[2]).max(padding_height);
    }
}
