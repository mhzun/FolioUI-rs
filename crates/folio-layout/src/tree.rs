//! 盒子树构建：源树 → 布局节点 + taffy 节点。
//!
//! 遍历用递归（带深度上限），节点按**先序**编号，所以「父节点 id < 子节点 id」恒成立，
//! 后续按 id 顺序累加绝对坐标、按逆序累加滚动尺寸都不需要额外的拓扑排序。
//!
//! 块容器在进入前先做一次只读分类（[`crate::inline::plan`]）：
//!
//! - 纯行内内容 → 容器自身建立 IFC，taffy 节点退化成带 measure 上下文的叶子；
//! - 块级与行内混排 → 连续的行内内容各包一个匿名块盒，匿名块盒各自建立 IFC；
//! - 整段行内内容都是可折叠空白 → 不生成任何行盒与文本盒子；
//! - 其余（flex / grid 容器、行内盒里出现块级盒、脱离文档流的盒子）→ 按块级化处理，
//!   其中只含可折叠空白的文本节点完全不参与布局。
//!
//! 复用：taffy 树、id 映射、标记位、IFC 描述都由 [`Scratch`] 持有，每次布局只 `clear()` 不重新分配。

use folio_style::computed::{Display, Position};
use folio_style::{ComputedStyle, NodeId, StyledNode, Tree};
use taffy::{NodeId as TaffyNodeId, TaffyTree};

use crate::inline::{box_style, plan, Ifc, InlineItem, Plan, PlanItem, Segment};
use crate::style_map::{map_style, MapCtx};
use crate::table::{CellSpec, GroupSpec, RowSpec, TableSpec};
use crate::{default_style, LayoutId, LayoutKind, LayoutNode};

/// 节点标记位。
pub(crate) const FLAG_POSITIONED: u16 = 1;
/// 脱离文档流（`absolute` / `fixed`）。
pub(crate) const FLAG_OOF: u16 = 2;
/// `position: fixed`，包含块是视口（taffy 的根定位通道）。
pub(crate) const FLAG_FIXED: u16 = 4;
/// IFC 根（块容器自身或匿名块盒）：taffy 叶子，尺寸由 IFC 测量给出。
pub(crate) const FLAG_IFC: u16 = 8;
/// 原子行内盒：位置由 IFC 决定，taffy 子树独立布局。
pub(crate) const FLAG_ATOMIC: u16 = 16;
/// 几何完全由 IFC / 表格算法写入，`resolve_geometry` 只做平移。
pub(crate) const FLAG_MANUAL: u16 = 32;
/// 匿名块盒。
pub(crate) const FLAG_ANONYMOUS: u16 = 64;
/// 匿名块盒且行内段里没有文本节点可借样式：几何归零，绘制层因此不产生任何装饰。
pub(crate) const FLAG_BARE: u16 = 128;
/// `display: table` 根：taffy 叶子，尺寸由表格 measure 给出。
pub(crate) const FLAG_TABLE: u16 = 256;

/// 递归深度上限：超过后不再展开，避免异常深的树把栈打爆。
const MAX_DEPTH: u32 = 256;

/// 表格子节点的分类结果（[`Builder::collect_table_items`]）。
enum TableItem {
    Caption { src: NodeId, bottom: bool },
    Group { src: NodeId },
    Row { src: NodeId },
    Cell { src: NodeId },
    /// 不属于表格内部显示类型的内容（文本 / 块 / 行内）：包进匿名单元格。
    Stray { src: NodeId },
}

/// `colspan` / `rowspan` 属性（非法值按 1 处理）。
fn span_attr(tree: &Tree, src: NodeId, name: &str) -> usize {
    tree.attr(src, name)
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|value| (1..=1000).contains(value))
        .unwrap_or(1)
}

/// 给每个单元格分配起始列（考虑 `rowspan` 占位），返回列数。
fn assign_grid(groups: &mut [GroupSpec]) -> usize {
    let mut occupied: Vec<Vec<bool>> = Vec::new();
    let mut row_index = 0usize;
    let mut columns = 0usize;
    for group in groups.iter_mut() {
        for row in group.rows.iter_mut() {
            while occupied.len() <= row_index {
                occupied.push(Vec::new());
            }
            for cell in row.cells.iter_mut() {
                let mut col = 0usize;
                while occupied[row_index].get(col).copied().unwrap_or(false) {
                    col += 1;
                }
                cell.col = col;
                let last_row = row_index + cell.rowspan.max(1);
                let last_col = col + cell.colspan.max(1);
                while occupied.len() <= last_row {
                    occupied.push(Vec::new());
                }
                for row_occupied in &mut occupied[row_index..last_row] {
                    if row_occupied.len() < last_col {
                        row_occupied.resize(last_col, false);
                    }
                    for slot in &mut row_occupied[col..last_col] {
                        *slot = true;
                    }
                }
                columns = columns.max(last_col);
            }
            row_index += 1;
        }
    }
    columns
}

/// 元素内部需要生成的阴影 DOM 内容。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shadow {
    None,
    /// `::placeholder` 文本。
    Placeholder,
    /// `::-webkit-color-swatch-wrapper` + `::-webkit-color-swatch`。
    ColorSwatch,
}

/// 跨多次布局复用的工作区。
pub(crate) struct Scratch {
    pub taffy: TaffyTree<LayoutId>,
    /// 布局节点 → taffy 节点；创建失败（正常不会发生）时为 `None`。
    pub taffy_ids: Vec<Option<TaffyNodeId>>,
    /// 布局节点标记位。
    pub flags: Vec<u16>,
    /// 顶层布局节点（源根不生成盒子时可能多于一个）。
    pub tops: Vec<LayoutId>,
    /// 偏移父节点（绝对坐标累加用）。
    pub offset_parents: Vec<Option<LayoutId>>,
    /// 子树最右 / 最下边界（滚动尺寸用）。
    pub reach: Vec<(f32, f32)>,
    /// 布局节点 → IFC 描述（仅 IFC 根有值）。
    pub ifcs: Vec<Option<Ifc>>,
    /// 片段相对 IFC 根内容盒原点的偏移。
    pub inline_pos: Vec<Option<crate::inline::InlinePos>>,
    /// 原子行内盒的布局节点（升序）。
    pub atomics: Vec<LayoutId>,
    /// 布局节点 → 表格规格（仅 `display: table` 根有值）。
    pub tables: Vec<Option<crate::table::TableSpec>>,
    /// 单元格的固有尺寸（第一次独立布局得出）。
    pub cells: Vec<Option<crate::table::CellInfo>>,
    /// 表格根钉住的 `(内容宽, 内容高)`：measure 命中后直接返回精确高度。
    pub pins: Vec<Option<(f32, f32)>>,
    /// 表格根的精确边框盒高度（pin 未生效时兜底）。
    pub table_heights: Vec<Option<f32>>,
    /// 单元格内容的垂直对齐偏移（`resolve_geometry` 之后应用到子树上）。
    pub cell_align: Vec<f32>,
}

impl Scratch {
    pub(crate) fn new() -> Self {
        let mut taffy = TaffyTree::with_capacity(256);
        // 保持分数精度，与浏览器（Chromium LayoutUnit）一致，绘制期再吸附。
        taffy.disable_rounding();
        Self {
            taffy,
            taffy_ids: Vec::new(),
            flags: Vec::new(),
            tops: Vec::new(),
            offset_parents: Vec::new(),
            reach: Vec::new(),
            ifcs: Vec::new(),
            inline_pos: Vec::new(),
            atomics: Vec::new(),
            tables: Vec::new(),
            cells: Vec::new(),
            pins: Vec::new(),
            table_heights: Vec::new(),
            cell_align: Vec::new(),
        }
    }

    /// 复位到可复用的空状态（保留容量）。
    pub(crate) fn reset(&mut self) {
        self.taffy.clear();
        self.taffy_ids.clear();
        self.flags.clear();
        self.tops.clear();
        self.offset_parents.clear();
        self.reach.clear();
        self.ifcs.clear();
        self.inline_pos.clear();
        self.atomics.clear();
        self.tables.clear();
        self.cells.clear();
        self.pins.clear();
        self.table_heights.clear();
        self.cell_align.clear();
    }
}

fn flags_of(position: Position) -> u16 {
    match position {
        Position::Static => 0,
        Position::Relative | Position::Sticky => FLAG_POSITIONED,
        Position::Absolute => FLAG_POSITIONED | FLAG_OOF,
        Position::Fixed => FLAG_POSITIONED | FLAG_OOF | FLAG_FIXED,
    }
}

/// `<select>` 是否为闭合的 menulist（没有 `multiple` 且 `size` ≤ 1）。
pub(crate) fn is_closed_select(tree: &Tree, src: NodeId) -> bool {
    if src >= tree.len() || !tree.is_element(src) || tree.node(src).tag != "select" {
        return false;
    }
    if tree.attr(src, "multiple").is_some() {
        return false;
    }
    tree.attr(src, "size")
        .and_then(|value| value.trim().parse::<u32>().ok())
        .unwrap_or(1)
        <= 1
}

/// 闭合 menulist 的标签：第一个带 `selected` 的 `<option>`，否则第一个未禁用的，再否则第一个。
///
/// 只按树序扫描一层层后代（`optgroup` 会展开），深度有上限以防环。
pub(crate) fn selected_option(tree: &Tree, select: NodeId) -> Option<NodeId> {
    let mut first = None;
    let mut first_enabled = None;
    let mut stack = vec![(select, 0u32)];
    while let Some((node, depth)) = stack.pop() {
        if depth > 32 {
            continue;
        }
        for &child in tree.children(node) {
            if !tree.is_element(child) {
                continue;
            }
            match tree.node(child).tag.as_str() {
                "option" => {
                    first.get_or_insert(child);
                    let disabled = tree.attr(child, "disabled").is_some();
                    if !disabled {
                        first_enabled.get_or_insert(child);
                    }
                    if tree.attr(child, "selected").is_some() {
                        return Some(child);
                    }
                }
                "optgroup" => stack.push((child, depth + 1)),
                _ => {}
            }
        }
    }
    first_enabled.or(first)
}

pub(crate) struct Builder<'a> {
    scratch: &'a mut Scratch,
    tree: &'a Tree,
    styled: &'a [StyledNode],
    ctx: MapCtx,
    nodes: Vec<LayoutNode>,
    index: Vec<Option<LayoutId>>,
    /// 当前路径上的源节点：出现环时不再展开。
    path: Vec<NodeId>,
    /// 正在生成闭合 `<select>` 的选中项标签（此时 `<option>` 不再被丢弃）。
    label: bool,
}

impl<'a> Builder<'a> {
    pub(crate) fn new(
        scratch: &'a mut Scratch,
        tree: &'a Tree,
        styled: &'a [StyledNode],
        ctx: MapCtx,
    ) -> Self {
        Self {
            scratch,
            tree,
            styled,
            ctx,
            nodes: Vec::new(),
            index: Vec::new(),
            path: Vec::new(),
            label: false,
        }
    }

    /// 构建盒子树，返回布局节点数组与 `源 NodeId → 布局节点` 索引。
    pub(crate) fn build(mut self) -> (Vec<LayoutNode>, Vec<Option<LayoutId>>) {
        self.nodes.reserve(self.tree.len());
        self.index = vec![None; self.tree.len()];
        if let Some(root) = self.tree.root() {
            self.enter(root, None, 0);
        }
        (self.nodes, self.index)
    }

    fn style_at(&self, src: NodeId) -> &'a ComputedStyle {
        self.styled
            .get(src)
            .map(|entry| &entry.style)
            .unwrap_or_else(|| default_style())
    }

    fn pseudo_at(&self, src: NodeId, after: bool) -> Option<&'a ComputedStyle> {
        let entry = self.styled.get(src)?;
        if after {
            entry.after.as_deref()
        } else {
            entry.before.as_deref()
        }
    }

    fn enter(&mut self, src: NodeId, parent: Option<LayoutId>, depth: u32) {
        if src >= self.tree.len() || depth > MAX_DEPTH || self.path.contains(&src) {
            return;
        }
        self.path.push(src);
        self.enter_inner(src, parent, depth);
        self.path.pop();
    }

    fn enter_inner(&mut self, src: NodeId, parent: Option<LayoutId>, depth: u32) {
        self.enter_with(src, parent, depth, false);
    }

    /// 进入一个源节点并生成盒子；`detached` 表示 taffy 节点不挂到父节点上
    /// （表格单元格 / 标题由表格算法独立布局）。
    fn enter_with(
        &mut self,
        src: NodeId,
        parent: Option<LayoutId>,
        depth: u32,
        detached: bool,
    ) -> Option<LayoutId> {
        if !self.tree.is_element(src) {
            // 只含可折叠空白的文本节点在块级格式化上下文里完全不参与布局：
            // 块级化（行内盒里出现块级盒）时不生成盒子，flex / grid 容器里的匿名项等同
            // `display: none`。
            if crate::inline::is_blank_text(self.tree, self.styled, src) {
                return None;
            }
            let style = self.style_at(src);
            return Some(self.push_box(LayoutKind::Text, src, parent, style, detached, false));
        }
        let style = self.style_at(src);
        // 闭合的 `<select>`（没有 `multiple` 且 `size` ≤ 1）：Chromium 的 menulist 只渲染
        // 选中项的标签，所以盒子里的唯一子节点是选中项，其余 `<option>` / `<optgroup>` 不生成。
        if let Some(id) = self.enter_closed_select(src, parent, style, detached, depth) {
            return Some(id);
        }
        // 闭合 `<select>` 里的 `<option>` / `<optgroup>` 不生成盒子（标签由上面那条分支处理）。
        if matches!(self.tree.node(src).tag.as_str(), "option" | "optgroup")
            && !self.label
            && self.in_closed_select()
        {
            return None;
        }
        match style.display {
            // 子树（含伪元素）整体不生成。
            Display::None => None,
            // 自身不生成盒子，子节点（含伪元素）按序接到父节点上。
            Display::Contents => {
                self.emit_children(src, parent, depth);
                None
            }
            // 表格：盒子与内部结构由表格构建器接管。
            Display::Table | Display::InlineTable => {
                self.enter_table(src, parent, depth, false);
                None
            }
            _ => {
                let is_block_container = !style.display.is_flex_or_grid();
                let ifc_plan = if is_block_container {
                    Some(plan(self.tree, self.styled, src))
                } else {
                    None
                };
                let shadow = self.shadow_kind(src);
                let ifc_root = matches!(ifc_plan, Some(Plan::Pure(_))) || shadow == Shadow::Placeholder;
                let id = self.push_box(LayoutKind::Element, src, parent, style, detached, ifc_root);
                self.index[src] = Some(id);
                if shadow != Shadow::None {
                    self.emit_shadow(src, id, shadow, depth);
                    return Some(id);
                }
                match ifc_plan {
                    Some(Plan::Pure(items)) => {
                        self.establish_ifc(src, LayoutKind::Element, id, &items, depth);
                    }
                    Some(Plan::Mixed(segments)) => self.emit_mixed(id, &segments, depth),
                    // 整段行内内容都是可折叠空白：不生成任何行盒与文本盒子。
                    Some(Plan::Blank) => {}
                    _ => self.emit_children(src, Some(id), depth),
                }
                Some(id)
            }
        }
    }

    /// 闭合 `<select>`（menulist）：盒子里的唯一子节点是选中项标签。
    ///
    /// 非闭合的 `<select>`（`multiple` / `size > 1`）返回 `None`，走常规路径。
    fn enter_closed_select(
        &mut self,
        src: NodeId,
        parent: Option<LayoutId>,
        style: &'a ComputedStyle,
        detached: bool,
        depth: u32,
    ) -> Option<LayoutId> {
        if self.tree.node(src).tag != "select" || !is_closed_select(self.tree, src) {
            return None;
        }
        let id = self.push_box(LayoutKind::Element, src, parent, style, detached, false);
        self.index[src] = Some(id);
        if let Some(option) = selected_option(self.tree, src) {
            let previous = std::mem::replace(&mut self.label, true);
            self.enter(option, Some(id), depth + 1);
            self.label = previous;
        }
        Some(id)
    }

    /// 收集表格子节点的分类结果（`display: contents` 就地展开，`none` 丢弃）。
    fn collect_table_items(&mut self, src: NodeId, out: &mut Vec<TableItem>, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        let tree = self.tree;
        for &child in tree.children(src) {
            if !tree.is_element(child) {
                if !crate::inline::is_blank_text(tree, self.styled, child) {
                    out.push(TableItem::Stray { src: child });
                }
                continue;
            }
            let style = self.style_at(child);
            match style.display {
                Display::None => {}
                Display::Contents => self.collect_table_items(child, out, depth + 1),
                Display::TableCaption => out.push(TableItem::Caption {
                    src: child,
                    bottom: crate::table::caption_is_bottom(style),
                }),
                // 列 / 列组不生成盒子。
                Display::TableColumn | Display::TableColumnGroup => {}
                Display::TableHeaderGroup
                | Display::TableRowGroup
                | Display::TableFooterGroup => out.push(TableItem::Group { src: child }),
                Display::TableRow => out.push(TableItem::Row { src: child }),
                Display::TableCell => out.push(TableItem::Cell { src: child }),
                _ => out.push(TableItem::Stray { src: child }),
            }
        }
    }

    /// 构建一张表格：表格根 + 行组 / 行 / 单元格（行组顺序：表头 → 表体 → 表尾）。
    ///
    /// `atomic` 为真时表格根是 IFC 里的原子行内盒（`display: inline-table`）。
    fn enter_table(&mut self, src: NodeId, parent: Option<LayoutId>, depth: u32, atomic: bool) {
        if depth > MAX_DEPTH {
            return;
        }
        let style = self.style_at(src);
        // 表格根：taffy 叶子 + measure 上下文（不是 IFC 根）。
        let id = self.push_box(LayoutKind::Element, src, parent, style, atomic, true);
        self.index[src] = Some(id);
        self.scratch.flags[id] |= FLAG_TABLE;
        if atomic {
            self.scratch.flags[id] |= FLAG_ATOMIC;
            self.scratch.atomics.push(id);
        }

        let mut items = Vec::new();
        self.collect_table_items(src, &mut items, depth + 1);

        let mut header: Vec<GroupSpec> = Vec::new();
        let mut body: Vec<GroupSpec> = Vec::new();
        let mut footer: Vec<GroupSpec> = Vec::new();
        let mut captions_top: Vec<LayoutId> = Vec::new();
        let mut captions_bottom: Vec<LayoutId> = Vec::new();
        let mut anonymous: Vec<RowSpec> = Vec::new();
        let mut pending: Vec<NodeId> = Vec::new();

        for item in items {
            match item {
                TableItem::Caption { src, bottom } => {
                    if let Some(caption) = self.enter_with(src, Some(id), depth + 1, true) {
                        if bottom {
                            captions_bottom.push(caption);
                        } else {
                            captions_top.push(caption);
                        }
                    }
                }
                TableItem::Group { src } => {
                    let group = self.build_group(src, id, depth + 1);
                    match self.style_at(src).display {
                        Display::TableHeaderGroup => header.push(group),
                        Display::TableFooterGroup => footer.push(group),
                        _ => body.push(group),
                    }
                }
                TableItem::Row { src } => {
                    if let Some(row) = self.flush_strays(&mut pending, id, depth + 1) {
                        anonymous.push(row);
                    }
                    anonymous.push(self.build_row(src, id, depth + 1));
                }
                TableItem::Cell { src } => {
                    if let Some(row) = self.flush_strays(&mut pending, id, depth + 1) {
                        anonymous.push(row);
                    }
                    if let Some(cell) = self.enter_with(src, Some(id), depth + 1, true) {
                        let spec = self.cell_spec(cell, src, src);
                        anonymous.push(RowSpec {
                            node: None,
                            cells: vec![spec],
                        });
                    }
                }
                TableItem::Stray { src } => pending.push(src),
            }
        }
        if let Some(row) = self.flush_strays(&mut pending, id, depth + 1) {
            anonymous.push(row);
        }
        if !anonymous.is_empty() {
            body.push(GroupSpec {
                node: None,
                rows: anonymous,
            });
        }

        let mut groups = Vec::with_capacity(header.len() + body.len() + footer.len());
        groups.extend(header);
        groups.extend(body);
        groups.extend(footer);
        let columns = assign_grid(&mut groups);
        self.scratch.tables[id] = Some(TableSpec {
            root: id,
            source: src,
            columns,
            groups,
            captions_top,
            captions_bottom,
        });
    }

    /// 构建一个行组：行组盒（不挂 taffy）+ 它的行。
    fn build_group(&mut self, src: NodeId, table_id: LayoutId, depth: u32) -> GroupSpec {
        let style = self.style_at(src);
        let node = self.push_box(LayoutKind::Element, src, Some(table_id), style, true, false);
        self.index[src] = Some(node);
        let mut items = Vec::new();
        self.collect_table_items(src, &mut items, depth + 1);
        let mut rows: Vec<RowSpec> = Vec::new();
        let mut pending: Vec<NodeId> = Vec::new();
        for item in items {
            match item {
                TableItem::Row { src } => {
                    if let Some(row) = self.flush_strays(&mut pending, node, depth + 1) {
                        rows.push(row);
                    }
                    rows.push(self.build_row(src, node, depth + 1));
                }
                TableItem::Cell { src } => {
                    if let Some(row) = self.flush_strays(&mut pending, node, depth + 1) {
                        rows.push(row);
                    }
                    if let Some(cell) = self.enter_with(src, Some(node), depth + 1, true) {
                        let spec = self.cell_spec(cell, src, src);
                        rows.push(RowSpec {
                            node: None,
                            cells: vec![spec],
                        });
                    }
                }
                TableItem::Stray { src } => pending.push(src),
                _ => {}
            }
        }
        if let Some(row) = self.flush_strays(&mut pending, node, depth + 1) {
            rows.push(row);
        }
        GroupSpec {
            node: Some(node),
            rows,
        }
    }

    /// 构建一行：行盒（不挂 taffy）+ 它的单元格。
    fn build_row(&mut self, src: NodeId, parent: LayoutId, depth: u32) -> RowSpec {
        let style = self.style_at(src);
        let node = self.push_box(LayoutKind::Element, src, Some(parent), style, true, false);
        self.index[src] = Some(node);
        let mut items = Vec::new();
        self.collect_table_items(src, &mut items, depth + 1);
        let mut cells: Vec<CellSpec> = Vec::new();
        let mut pending: Vec<NodeId> = Vec::new();
        for item in items {
            match item {
                TableItem::Cell { src } => {
                    if let Some(cell) = self.flush_stray_cell(&mut pending, node, src, depth + 1)
                    {
                        cells.push(cell);
                    }
                    if let Some(cell) = self.enter_with(src, Some(node), depth + 1, true) {
                        cells.push(self.cell_spec(cell, src, src));
                    }
                }
                TableItem::Stray { src } => pending.push(src),
                _ => {}
            }
        }
        if let Some(cell) = self.flush_stray_cell(&mut pending, node, src, depth + 1) {
            cells.push(cell);
        }
        RowSpec {
            node: Some(node),
            cells,
        }
    }

    /// 把累积的游离节点包进一个匿名单元格（单元格盒不挂 taffy）。
    fn flush_stray_cell(
        &mut self,
        pending: &mut Vec<NodeId>,
        parent: LayoutId,
        valign_src: NodeId,
        depth: u32,
    ) -> Option<CellSpec> {
        if pending.is_empty() {
            return None;
        }
        let parent_source = self.nodes.get(parent).map_or(0, |node| node.source);
        let source = crate::table::anonymous_source(self.tree, pending, parent_source);
        let style = crate::table::bare_style(self.style_at(parent_source));
        let id = self.push_box(LayoutKind::Element, source, Some(parent), &style, true, false);
        self.scratch.flags[id] |= FLAG_ANONYMOUS;
        let items = std::mem::take(pending);
        for item in items {
            self.enter(item, Some(id), depth + 1);
        }
        Some(self.cell_spec(id, source, valign_src))
    }

    /// 把累积的游离节点包进一个匿名行 + 匿名单元格。
    fn flush_strays(
        &mut self,
        pending: &mut Vec<NodeId>,
        parent: LayoutId,
        depth: u32,
    ) -> Option<RowSpec> {
        let parent_source = self.nodes.get(parent).map_or(0, |node| node.source);
        let cell = self.flush_stray_cell(pending, parent, parent_source, depth)?;
        Some(RowSpec {
            node: None,
            cells: vec![cell],
        })
    }

    /// 单元格规格（`col` 由 [`assign_grid`] 稍后分配）。
    fn cell_spec(&self, node: LayoutId, src: NodeId, valign_src: NodeId) -> CellSpec {
        CellSpec {
            node,
            source: src,
            col: 0,
            colspan: span_attr(self.tree, src, "colspan"),
            rowspan: span_attr(self.tree, src, "rowspan"),
            valign: crate::table::cell_valign(self.style_at(valign_src)),
        }
    }

    /// 当前路径上最近的 `<select>` 是否为闭合的 menulist（没有 `multiple` 且 `size` ≤ 1）。
    fn in_closed_select(&self) -> bool {
        for &ancestor in self.path.iter().rev() {
            if ancestor >= self.tree.len() || !self.tree.is_element(ancestor) {
                continue;
            }
            if self.tree.node(ancestor).tag != "select" {
                continue;
            }
            if self.tree.attr(ancestor, "multiple").is_some() {
                return false;
            }
            let size = self
                .tree
                .attr(ancestor, "size")
                .and_then(|value| value.trim().parse::<u32>().ok())
                .unwrap_or(1);
            return size <= 1;
        }
        false
    }

    /// 元素内部是否带阴影 DOM 内容（占位符 / 取色器色块）。
    fn shadow_kind(&self, src: NodeId) -> Shadow {        if src >= self.tree.len() || !self.tree.is_element(src) {
            return Shadow::None;
        }
        if !matches!(self.tree.node(src).tag.as_str(), "input" | "textarea") {
            return Shadow::None;
        }
        if folio_style::form::is_color_input(self.tree, src) {
            return Shadow::ColorSwatch;
        }
        if folio_style::form::placeholder_text(self.tree, src).is_some() {
            return Shadow::Placeholder;
        }
        Shadow::None
    }

    /// 生成阴影 DOM 内容：取色器的包裹盒 + 色块，或占位符所在的 IFC。
    fn emit_shadow(&mut self, src: NodeId, id: LayoutId, shadow: Shadow, depth: u32) {
        match shadow {
            Shadow::None => {}
            Shadow::Placeholder => {
                let items = [PlanItem::Text {
                    src,
                    kind: LayoutKind::Placeholder,
                }];
                self.establish_ifc(src, LayoutKind::Element, id, &items, depth);
            }
            Shadow::ColorSwatch => {
                let Some(wrapper) = self
                    .styled
                    .get(src)
                    .and_then(|entry| entry.swatch_wrapper.as_deref())
                else {
                    return;
                };
                if wrapper.display == Display::None {
                    return;
                }
                let wrapper_id =
                    self.push_box(LayoutKind::SwatchWrapper, src, Some(id), wrapper, false, false);
                let Some(swatch) = self.styled.get(src).and_then(|entry| entry.swatch.as_deref())
                else {
                    return;
                };
                if swatch.display == Display::None {
                    return;
                }
                self.push_box(
                    LayoutKind::Swatch,
                    src,
                    Some(wrapper_id),
                    swatch,
                    false,
                    false,
                );
            }
        }
    }

    /// 排入 `::before`、源子节点、`::after`（文档顺序）。
    fn emit_children(&mut self, src: NodeId, parent: Option<LayoutId>, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        let tree = self.tree;
        if self.pseudo_at(src, false).is_some() {
            self.enter_pseudo(src, parent, false, depth);
        }
        for &child in tree.children(src) {
            self.enter(child, parent, depth + 1);
        }
        if self.pseudo_at(src, true).is_some() {
            self.enter_pseudo(src, parent, true, depth);
        }
    }

    fn enter_pseudo(&mut self, src: NodeId, parent: Option<LayoutId>, after: bool, depth: u32) {
        let Some(style) = self.pseudo_at(src, after) else {
            return;
        };
        if style.display == Display::None {
            return;
        }
        let kind = if after {
            LayoutKind::After
        } else {
            LayoutKind::Before
        };
        let content = style.content.as_deref().unwrap_or("");
        let ifc_root = !content.is_empty() && !style.display.is_flex_or_grid();
        let id = self.push_box(kind, src, parent, style, false, ifc_root);
        if ifc_root {
            let items = [PlanItem::Text { src, kind }];
            self.establish_ifc(src, kind, id, &items, depth);
        }
    }

    /// 块级与行内混排：行内段包进匿名块盒，块级子节点照常递归。
    fn emit_mixed(&mut self, parent: LayoutId, segments: &[Segment], depth: u32) {
        for segment in segments {
            match segment {
                Segment::Inline(items) => {
                    let (source, bare) = self.anonymous_source(items, parent);
                    let style = box_style(self.styled, source, LayoutKind::Element);
                    let id = self.push_box(LayoutKind::Element, source, Some(parent), style, false, true);
                    self.scratch.flags[id] |= FLAG_ANONYMOUS;
                    if bare {
                        self.scratch.flags[id] |= FLAG_BARE;
                    }
                    self.establish_ifc(source, LayoutKind::Element, id, items, depth);
                }
                Segment::Block { src, kind } => match kind {
                    LayoutKind::Before => self.enter_pseudo(*src, Some(parent), false, depth),
                    LayoutKind::After => self.enter_pseudo(*src, Some(parent), true, depth),
                    _ => self.enter(*src, Some(parent), depth + 1),
                },
            }
        }
    }

    /// 匿名块盒的样式来源：行内段里第一个文本节点（它的样式只含继承属性，
    /// 因此不产生背景 / 边框 / 内边距）；找不到时退回容器并标记为「裸」匿名盒。
    fn anonymous_source(&self, items: &[PlanItem], container: LayoutId) -> (NodeId, bool) {
        fn find(items: &[PlanItem]) -> Option<NodeId> {
            for item in items {
                match item {
                    PlanItem::Text { src, .. } => return Some(*src),
                    PlanItem::Inline { children, .. } => {
                        if let Some(found) = find(children) {
                            return Some(found);
                        }
                    }
                    PlanItem::Atomic { .. } => {}
                }
            }
            None
        }
        match find(items) {
            Some(src) => (src, false),
            None => (
                self.nodes
                    .get(container)
                    .map_or(0, |node| node.source),
                true,
            ),
        }
    }

    /// 建立一个 IFC：把分类结果落成行内内容树，原子行内盒在此创建布局节点。
    fn establish_ifc(
        &mut self,
        root_src: NodeId,
        root_kind: LayoutKind,
        root_id: LayoutId,
        items: &[PlanItem],
        depth: u32,
    ) {
        self.scratch.flags[root_id] |= FLAG_IFC;
        let built = self.build_items(items, root_id, depth);
        self.scratch.ifcs[root_id] = Some(Ifc {
            root_src,
            root_kind,
            items: built,
        });
    }

    fn build_items(&mut self, items: &[PlanItem], root: LayoutId, depth: u32) -> Vec<InlineItem> {
        let mut out = Vec::with_capacity(items.len());
        if depth > MAX_DEPTH {
            return out;
        }
        for item in items {
            match item {
                PlanItem::Text { src, kind } => out.push(InlineItem::Text { src: *src, kind: *kind }),
                PlanItem::Inline { src, kind, children } => {
                    let inner = self.build_items(children, root, depth + 1);
                    out.push(InlineItem::Inline { src: *src, kind: *kind, children: inner });
                }
                PlanItem::Atomic { src, kind } => {
                    let style = box_style(self.styled, *src, *kind);
                    // 原子行内表格：盒子与内部结构都由表格构建器接管。
                    if *kind == LayoutKind::Element && style.display.is_table() {
                        self.enter_table(*src, Some(root), depth + 1, true);
                        let id = self.index[*src].expect("表格根应已登记");
                        out.push(InlineItem::Atomic { src: *src, kind: *kind, layout: id });
                        continue;
                    }
                    // 闭合 `<select>` 的 menulist：只生成选中项标签。
                    if *kind == LayoutKind::Element {
                        if let Some(id) = self.enter_closed_select(*src, Some(root), style, true, depth) {
                            self.scratch.flags[id] |= FLAG_ATOMIC;
                            self.scratch.atomics.push(id);
                            out.push(InlineItem::Atomic { src: *src, kind: *kind, layout: id });
                            continue;
                        }
                    }
                    let shadow = if *kind == LayoutKind::Element {
                        self.shadow_kind(*src)
                    } else {
                        Shadow::None
                    };
                    // 先算出内容分类：原子盒若自身建立 IFC，它的 taffy 节点必须是
                    // 带 measure 上下文的叶子，否则固有尺寸会退化成 0。
                    let ifc_plan = if shadow == Shadow::None
                        && !matches!(*kind, LayoutKind::Before | LayoutKind::After)
                        && style.display != Display::Contents
                        && !style.display.is_flex_or_grid()
                    {
                        Some(plan(self.tree, self.styled, *src))
                    } else {
                        None
                    };
                    let ifc_root =
                        matches!(ifc_plan, Some(Plan::Pure(_))) || shadow == Shadow::Placeholder;
                    let id = self.push_box(*kind, *src, Some(root), style, true, ifc_root);
                    self.scratch.flags[id] |= FLAG_ATOMIC;
                    self.scratch.atomics.push(id);
                    if *kind == LayoutKind::Element {
                        self.index[*src] = Some(id);
                    }
                    // 原子行内盒内部是块容器：照常递归（可能再建嵌套 IFC）。
                    if shadow != Shadow::None {
                        self.emit_shadow(*src, id, shadow, depth + 1);
                    } else if matches!(*kind, LayoutKind::Before | LayoutKind::After) {
                        // 伪元素原子盒没有源子节点。
                    } else if style.display == Display::Contents {
                        self.emit_children(*src, Some(id), depth + 1);
                    } else {
                        match ifc_plan {
                            Some(Plan::Pure(inner)) => {
                                self.establish_ifc(*src, *kind, id, &inner, depth + 1);
                            }
                            Some(Plan::Mixed(segments)) => {
                                self.emit_mixed(id, &segments, depth + 1);
                            }
                            Some(Plan::Blank) => {}
                            _ => self.emit_children(*src, Some(id), depth + 1),
                        }
                    }
                    out.push(InlineItem::Atomic { src: *src, kind: *kind, layout: id });
                }
            }
        }
        out
    }

    /// 生成一个盒子节点，并在 taffy 里建对应的节点。
    ///
    /// - `detached`：原子行内盒，taffy 节点不挂到父节点上（独立子树布局）；
    /// - `ifc_root`：IFC 根，taffy 节点是带 measure 上下文的叶子。
    fn push_box(
        &mut self,
        kind: LayoutKind,
        src: NodeId,
        parent: Option<LayoutId>,
        style: &ComputedStyle,
        detached: bool,
        ifc_root: bool,
    ) -> LayoutId {
        let id = self.nodes.len();
        // 空 content 的伪元素不产生行盒（与浏览器一致）。
        let text_bearing = match kind {
            LayoutKind::Text => true,
            LayoutKind::Before | LayoutKind::After => style
                .content
                .as_deref()
                .is_some_and(|content| !content.is_empty()),
            LayoutKind::Element | LayoutKind::Placeholder => false,
            LayoutKind::SwatchWrapper | LayoutKind::Swatch => false,
        };
        // 空的 `<input>` / `<textarea>` 内部仍有一个编辑器块，需要 measure 回调给出 strut 行盒。
        let form_control = matches!(kind, LayoutKind::Element)
            && src < self.tree.len()
            && matches!(self.tree.node(src).tag.as_str(), "input" | "textarea")
            && !folio_style::form::is_color_input(self.tree, src);
        let taffy_style = map_style(style, &self.ctx);
        let created = if text_bearing || ifc_root || form_control {
            self.scratch.taffy.new_leaf_with_context(taffy_style, id)
        } else {
            self.scratch.taffy.new_leaf(taffy_style)
        };
        let taffy_id = created.ok();
        if !detached {
            let parent_taffy = parent
                .and_then(|parent| self.scratch.taffy_ids.get(parent).copied().flatten());
            if let (Some(parent_taffy), Some(taffy_id)) = (parent_taffy, taffy_id) {
                let _ = self.scratch.taffy.add_child(parent_taffy, taffy_id);
            }
        }
        self.scratch.taffy_ids.push(taffy_id);
        self.scratch.flags.push(flags_of(style.position));
        self.scratch.ifcs.push(None);
        self.scratch.inline_pos.push(None);
        self.scratch.tables.push(None);
        self.scratch.cells.push(None);
        self.scratch.pins.push(None);
        self.scratch.table_heights.push(None);
        self.scratch.cell_align.push(0.0);
        if let Some(parent) = parent {
            if let Some(parent_node) = self.nodes.get_mut(parent) {
                parent_node.children.push(id);
            }
        } else {
            self.scratch.tops.push(id);
        }
        self.nodes.push(LayoutNode {
            kind,
            source: src,
            parent,
            children: Vec::new(),
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
            content_x: 0.0,
            content_y: 0.0,
            content_width: 0.0,
            content_height: 0.0,
            padding: [0.0; 4],
            border: [0.0; 4],
            scroll_width: 0.0,
            scroll_height: 0.0,
            text: None,
            text_x: 0.0,
            text_y: 0.0,
            baseline: None,
        });
        id
    }
}
