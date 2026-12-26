//! folio-paint：把 folio-layout 的布局结果用 Skia 画出来。
//!
//! ## 单个盒子的绘制顺序
//!
//! 1. `opacity < 1` 时开一个图层（bounds 取 border box 外扩阴影与轮廓后的矩形，
//!    有变换时再并上变换后的包围盒）；`opacity <= 0` 时整棵子树跳过；
//! 2. `transform` 非 identity 时以 border box 中心为原点（CSS 默认 `transform-origin: 50% 50%`）；
//! 3. 外阴影（逆序，CSS 第一个阴影在最上层）；
//! 4. 背景色 → 渐变图层（逆序）；
//! 5. 边框；
//! 6. 内阴影（逆序）；
//! 7. 轮廓；
//! 8. `overflow` 非 `visible` 时裁剪到 padding box；
//! 9. 文本；`<svg>` 元素则改由 `svg` 模块按源树渲染图标内容，并跳过其子树；
//! 10. 子节点。
//!
//! 外阴影、背景、边框、内阴影与轮廓都画在 `overflow` 裁剪之前：按 CSS 语义
//! `overflow` 只裁剪元素的内容，不裁剪自身的背景、边框与阴影。
//!
//! ## 层叠（CSS 2.1 Appendix E）
//!
//! 每个层叠上下文先画自身装饰，再按下列顺序画它的后代：
//!
//! 1. `z-index < 0` 的定位后代（`z-index` 升序，同值按树序）；
//! 2. 普通流内、非定位的后代（树序）；
//! 3. `z-index: auto` / `0` 的定位后代（树序）；
//! 4. `z-index > 0` 的定位后代（`z-index` 升序，同值按树序）。
//!
//! 「定位后代」指 `position != static` 的元素；`z-index` 对弹性/网格容器的直接子项
//! 同样生效（即使没有定位）。层叠上下文由 `position != static` 且 `z-index != auto`、
//! `opacity < 1`、`transform != none` 与 `backdrop-filter` 建立；这些元素连同其内部
//! 分层作为一个整体参与父上下文。`z-index: auto` 的定位元素本身不是层叠上下文，
//! 它内部的定位后代仍然归外层上下文。
//!
//! 实现上分三步：先只读遍历收集延迟条目（连同祖先的 `overflow` 裁剪链），再画流内
//! 内容，最后按层序回放延迟条目。这样 `z-index < 0` 的后代才能画在流内内容之下，
//! 同时仍然带着祖先的裁剪。
//!
//! ## 健壮性
//!
//! 非法盒子（`width` / `height <= 0`、`NaN` / `inf`、尺寸过大）只跳过自身的绘制，
//! 子节点照常遍历；`display: none` 与 `opacity <= 0` 跳过整棵子树；
//! `children` 指向不存在的 id、`layout.root` 为 `None`、`styled` 长度不足都不会 panic；
//! 递归深度有上限，`children` 成环也不会栈溢出。

mod background;
mod border;
mod geometry;
mod shadow;
mod svg;

use std::collections::HashMap;

use folio_layout::scrollbar::{horizontal_scrollbar, scrollbar_axes, vertical_scrollbar, ScrollbarGeom};
use folio_layout::{sticky_offsets, LayoutId, LayoutKind, LayoutNode, LayoutTree};
use folio_style::computed::{Display, Overflow, Position};
use folio_style::{ComputedStyle, StyledNode, Tree};
use folio_values::{Color, ColorValue, Transform};
use skia_safe::{Canvas, ClipOp, Color4f, Matrix, Paint, PaintStyle, Point, Rect, RRect, Vector};

use crate::geometry::{
    clamp_non_negative, finite, inset_rect, resolve_length, resolve_radii, rrect, snap_rect, BoxGeom,
};
use crate::shadow::ShadowCache;

/// 递归深度上限：`children` 成环时防止栈溢出。
const MAX_DEPTH: u32 = 512;
/// 盒子单边尺寸上限，超过视为非法盒子（避免天量图层分配）。
const MAX_BOX_SIDE: f32 = 1.0e6;

/// 覆盖式滚动条的绘制参数。
#[derive(Debug, Clone, Copy)]
pub struct ScrollbarPaint {
    /// 拇指悬停色（`::-webkit-scrollbar-thumb:hover`）。
    pub hover_thumb: Color,
    /// 元素没有声明 `scrollbar-color` 时的拇指色。
    pub fallback_thumb: Color,
    /// 当前悬停的滚动容器（源节点 id）。
    pub hovered: Option<usize>,
}

/// 绘制选项。
#[derive(Debug, Clone, Copy)]
pub struct PaintOptions {
    /// 设备像素比（画布已按它缩放时传 1.0；需要绘制层自己缩放时用它）。
    pub device_scale_factor: f32,
    /// 调试：画出每个盒子的 border box 轮廓。
    pub debug_boxes: bool,
    /// 覆盖式滚动条；`None` 表示不画（回归渲染与静态截图用）。
    pub scrollbars: Option<ScrollbarPaint>,
}

impl Default for PaintOptions {
    fn default() -> Self {
        Self {
            device_scale_factor: 1.0,
            debug_boxes: false,
            scrollbars: None,
        }
    }
}

/// `ColorValue` → 具体颜色（`currentColor` 用宿主 `color` 解析）。
pub fn resolve_color(value: &ColorValue, current: Color) -> Color {
    value.resolve(current)
}

/// 绘制器：持有可复用的 [`Paint`]、外阴影精灵缓存与层叠收集用的暂存区。
#[derive(Default)]
pub struct Painter {
    shadows: ShadowCache,
    paint: Paint,
    /// 延迟绘制条目栈：每个层叠上下文用完即截断，嵌套时互不干扰。
    deferred: Vec<Deferred>,
    /// 延迟条目引用的祖先裁剪（扁平存放，按 `clip_start` / `clip_len` 取用）。
    clip_arena: Vec<RRect>,
    /// 收集遍历时的祖先裁剪栈。
    clip_stack: Vec<RRect>,
}

impl Painter {
    pub fn new() -> Self {
        Self::default()
    }

    /// 把整棵布局树画到画布上（视口坐标即画布坐标，不含滚动偏移）。
    pub fn paint(
        &mut self,
        canvas: &Canvas,
        tree: &Tree,
        styled: &[StyledNode],
        layout: &LayoutTree,
        options: &PaintOptions,
    ) {
        self.paint_with_scroll(canvas, tree, styled, layout, options, &|_| (0.0, 0.0));
    }

    /// 带滚动偏移的绘制：`scroll_of` 返回每个源节点的滚动偏移。
    ///
    /// 布局坐标不含滚动偏移，绘制时把滚动容器**自身的内容**（文本与子节点）按偏移平移，
    /// 容器自己的背景、边框、阴影与覆盖式滚动条不动；延迟条目与祖先裁剪都换算到视口坐标。
    /// `position: sticky` 的盒子整棵子树按 [`sticky_offsets`] 的结果平移。
    pub fn paint_with_scroll(
        &mut self,
        canvas: &Canvas,
        tree: &Tree,
        styled: &[StyledNode],
        layout: &LayoutTree,
        options: &PaintOptions,
        scroll_of: &dyn Fn(usize) -> (f32, f32),
    ) {
        let Some(root) = layout.root else {
            return;
        };
        let scale = sanitize_scale(options.device_scale_factor);
        let sticky = sticky_offsets(layout, styled, scroll_of);
        let ctx = Ctx {
            tree,
            styled,
            layout,
            options,
            scale,
            scroll_of,
            sticky: &sticky,
        };
        let base = canvas.save_count();
        if scale != 1.0 {
            canvas.save();
            canvas.scale((scale, scale));
        }
        // 根元素按规范是一个层叠上下文。
        self.paint_context(canvas, &ctx, root, 0);
        canvas.restore_to_count(base);
    }

    /// 清空阴影精灵缓存。
    pub fn clear_cache(&mut self) {
        self.shadows.clear();
    }

    /// 当前缓存的阴影精灵数量。
    pub fn cache_len(&self) -> usize {
        self.shadows.len()
    }

    /// 画一个层叠上下文：自身装饰 + Appendix E 的四层后代。
    fn paint_context(&mut self, canvas: &Canvas, ctx: &Ctx<'_>, id: LayoutId, depth: u32) {
        if depth >= MAX_DEPTH {
            return;
        }
        let Some(node) = ctx.layout.nodes.get(id) else {
            return;
        };
        if !is_paintable(node, ctx.styled) {
            return;
        }
        let base = canvas.save_count();
        let shift = sticky_of(ctx, id);
        if shift.0 != 0.0 || shift.1 != 0.0 {
            canvas.translate(shift);
        }
        if self.paint_own(canvas, ctx, id) {
            let parent_flex = is_flex_or_grid_container(node, ctx.styled);
            let (deferred_start, arena_start) = (self.deferred.len(), self.clip_arena.len());
            let mut order = 0usize;
            // 本节点自己的滚动与 sticky 偏移已经叠在画布上，延迟条目只累积**下层**的偏移。
            self.collect(ctx, node, depth, parent_flex, &mut order, (0.0, 0.0), (0.0, 0.0));
            self.paint_inflow(canvas, ctx, node, depth, parent_flex);
            self.flush(canvas, ctx, depth, deferred_start, arena_start);
        }
        canvas.restore_to_count(base);
        self.paint_scrollbar(canvas, ctx, id);
    }

    /// 画一个「非层叠上下文」的盒子：自身装饰 + 流内子节点。
    ///
    /// 它内部的定位后代归外层上下文管辖，由外层的 [`Self::flush`] 负责画。
    fn paint_unit(&mut self, canvas: &Canvas, ctx: &Ctx<'_>, id: LayoutId, depth: u32) {
        if depth >= MAX_DEPTH {
            return;
        }
        let Some(node) = ctx.layout.nodes.get(id) else {
            return;
        };
        if !is_paintable(node, ctx.styled) {
            return;
        }
        let base = canvas.save_count();
        let shift = sticky_of(ctx, id);
        if shift.0 != 0.0 || shift.1 != 0.0 {
            canvas.translate(shift);
        }
        if self.paint_own(canvas, ctx, id) {
            let parent_flex = is_flex_or_grid_container(node, ctx.styled);
            self.paint_inflow(canvas, ctx, node, depth, parent_flex);
        }
        canvas.restore_to_count(base);
        self.paint_scrollbar(canvas, ctx, id);
    }

    /// 画节点自身的装饰与内容（不含子节点）；返回 `false` 表示子节点不必再画。
    fn paint_own(&mut self, canvas: &Canvas, ctx: &Ctx<'_>, id: LayoutId) -> bool {
        let Some(node) = ctx.layout.nodes.get(id) else {
            return false;
        };
        let style = style_for(node, ctx.styled);
        let geom = geometry_of(node, style, ctx.scale);
        // `visibility: hidden` 的盒子仍占位、仍裁剪与变换后代，只是不画自身。
        let hidden = style.is_some_and(|style| style.visibility.hides_paint());

        // 1. 不透明度图层
        if let (Some(geom), Some(style)) = (geom.as_ref(), style) {
            if style.opacity < 1.0 {
                canvas.save_layer_alpha_f(layer_bounds(geom, style, ctx.scale), style.opacity);
            }
            // 2. 变换（原点 = border box 中心）
            if !style.transform.is_identity() {
                if let Some(matrix) = transform_matrix(&style.transform, geom) {
                    canvas.save();
                    canvas.concat(&matrix);
                }
            }
            if !hidden {
                // 3. 外阴影：不受自身 overflow 裁剪
                shadow::paint_outer_shadows(
                    canvas,
                    &mut self.shadows,
                    &mut self.paint,
                    geom,
                    style,
                    ctx.scale,
                );
                // 4 + 5 + 6. 背景、边框、内阴影、轮廓：同样不受自身 overflow 裁剪
                // （CSS 的 overflow 只裁剪元素的内容，不裁剪自身的背景与边框）
                background::paint_background(canvas, &mut self.paint, geom, node, style);
                border::paint_border(canvas, &mut self.paint, geom, style);
                shadow::paint_inset_shadows(canvas, &mut self.paint, geom, style);
                border::paint_outline(canvas, &mut self.paint, geom, style, ctx.scale);
            }
            // 7. overflow 裁剪到 padding box：只作用于本节点的文本与子节点
            if clips_content(style) {
                canvas.save();
                canvas.clip_rrect(geom.padding_rrect(), ClipOp::Intersect, true);
            }
        }

        // 8. SVG：内容按源树渲染，不走 CSS 盒子遍历（<path> 等子元素在 CSS 里没有盒子）
        if !hidden && node.kind == LayoutKind::Element && is_svg_element(ctx.tree, node.source) {
            if let (Some(geom), Some(style)) = (geom.as_ref(), style) {
                // 视口取**吸附后**的内容盒：Chromium 的替换内容同样按设备像素吸附。
                let viewport = inset_rect(
                    geom.padding_rect(),
                    node.padding[0],
                    node.padding[1],
                    node.padding[2],
                    node.padding[3],
                );
                svg::paint_svg(canvas, ctx.tree, node.source, viewport, style);
            }
            return false;
        }

        // 9. 自身滚动：内容（文本与子节点）按偏移平移；自身装饰与裁剪区域不动
        let (scroll_x, scroll_y) = own_scroll(ctx, node);
        if scroll_x != 0.0 || scroll_y != 0.0 {
            canvas.save();
            canvas.translate((-scroll_x, -scroll_y));
        }

        // 10. 文本
        if !hidden {
            if let Some(text) = node.text.as_ref() {
                if node.text_x.is_finite() && node.text_y.is_finite() {
                    text.paint(canvas, node.text_x, node.text_y);
                }
            }
        }

        if ctx.options.debug_boxes {
            if let Some(geom) = geom.as_ref() {
                paint_debug_box(canvas, &mut self.paint, geom.border);
            }
        }
        true
    }

    /// 画普通流内、非定位的子节点（树序）。定位后代交给外层上下文的 [`Self::flush`]。
    fn paint_inflow(
        &mut self,
        canvas: &Canvas,
        ctx: &Ctx<'_>,
        node: &LayoutNode,
        depth: u32,
        parent_flex: bool,
    ) {
        if depth >= MAX_DEPTH {
            return;
        }
        for &child in &node.children {
            let Some(child_node) = ctx.layout.nodes.get(child) else {
                continue;
            };
            if !is_paintable(child_node, ctx.styled) {
                continue;
            }
            let Some(style) = style_for(child_node, ctx.styled) else {
                continue;
            };
            if stacking_of(style, parent_flex) != Stacking::InFlow {
                continue;
            }
            if establishes_context(style) {
                self.paint_context(canvas, ctx, child, depth + 1);
            } else {
                self.paint_unit(canvas, ctx, child, depth + 1);
            }
        }
    }

    /// 只读遍历：收集本上下文里所有延迟条目，并记录它们各自遇到的祖先裁剪链、
    /// 祖先滚动偏移（`acc`）与祖先 sticky 偏移（`shift`）。
    #[allow(clippy::too_many_arguments)]
    fn collect(
        &mut self,
        ctx: &Ctx<'_>,
        node: &LayoutNode,
        depth: u32,
        parent_flex: bool,
        order: &mut usize,
        acc: (f32, f32),
        shift: (f32, f32),
    ) {
        if depth >= MAX_DEPTH {
            return;
        }
        for &child in &node.children {
            let Some(child_node) = ctx.layout.nodes.get(child) else {
                continue;
            };
            if !is_paintable(child_node, ctx.styled) {
                continue;
            }
            let Some(style) = style_for(child_node, ctx.styled) else {
                continue;
            };
            if let Stacking::Deferred(layer) = stacking_of(style, parent_flex) {
                *order += 1;
                let clip_start = self.clip_arena.len();
                self.clip_arena.extend_from_slice(&self.clip_stack);
                self.deferred.push(Deferred {
                    layer,
                    z: style.z_index.unwrap_or(0),
                    order: *order,
                    id: child,
                    clip_start,
                    clip_len: self.clip_stack.len(),
                    tx: acc.0,
                    ty: acc.1,
                    sx: shift.0,
                    sy: shift.1,
                });
            }
            // 层叠上下文内部的分层由它自己负责，不必再往外层收集。
            if establishes_context(style) {
                continue;
            }
            // 盒子自己的 sticky 偏移由绘制时平移，但它自己的裁剪区域与后代都跟着它走。
            let own = sticky_of(ctx, child);
            let child_shift = (shift.0 + own.0, shift.1 + own.1);
            let pushed = self.push_clip(ctx, child_node, style, acc, child_shift);
            let child_acc = {
                let (x, y) = own_scroll(ctx, child_node);
                (acc.0 + x, acc.1 + y)
            };
            self.collect(
                ctx,
                child_node,
                depth + 1,
                is_flex_or_grid_container(child_node, ctx.styled),
                order,
                child_acc,
                child_shift,
            );
            if pushed {
                self.clip_stack.pop();
            }
        }
    }

    /// 把 `node` 的 `overflow` 裁剪压栈（换算到视口坐标）；返回是否真的压了（需要弹栈）。
    fn push_clip(
        &mut self,
        ctx: &Ctx<'_>,
        node: &LayoutNode,
        style: &ComputedStyle,
        acc: (f32, f32),
        shift: (f32, f32),
    ) -> bool {
        if !clips_content(style) {
            return false;
        }
        let Some(geom) = geometry_of(node, Some(style), ctx.scale) else {
            return false;
        };
        // 裁剪链按视口坐标记录：祖先滚动把后代盒子平移了 `-acc`，祖先 sticky 平移了 `+shift`。
        let base = geom.padding_rect();
        let rect = Rect::from_ltrb(
            base.left() - acc.0 + shift.0,
            base.top() - acc.1 + shift.1,
            base.right() - acc.0 + shift.0,
            base.bottom() - acc.1 + shift.1,
        );
        self.clip_stack.push(rrect(rect, &geom.padding_radii()));
        true
    }

    /// 画覆盖式滚动条：贴在容器自己的 padding box 上，不受自身滚动偏移影响。
    fn paint_scrollbar(&mut self, canvas: &Canvas, ctx: &Ctx<'_>, id: LayoutId) {
        let Some(appearance) = ctx.options.scrollbars else {
            return;
        };
        let Some(node) = ctx.layout.nodes.get(id) else {
            return;
        };
        if node.kind != LayoutKind::Element {
            return;
        }
        let Some(style) = style_for(node, ctx.styled) else {
            return;
        };
        if style.visibility.hides_paint() {
            return;
        }
        let (vertical, horizontal) = scrollbar_axes(node, style);
        if !vertical && !horizontal {
            return;
        }
        let (offset_x, offset_y) = (ctx.scroll_of)(node.source);
        let hovered = appearance.hovered == Some(node.source);
        let thumb_color = if hovered {
            appearance.hover_thumb
        } else {
            style
                .scrollbar_color
                .map_or(appearance.fallback_thumb, |(thumb, _)| thumb)
        };
        let track_color = style.scrollbar_color.map(|(_, track)| track);

        let mut bars: Vec<ScrollbarGeom> = Vec::with_capacity(2);
        if vertical {
            bars.extend(vertical_scrollbar(node, offset_y));
        }
        if horizontal {
            bars.extend(horizontal_scrollbar(node, offset_x));
        }
        // 粘性盒子的滚动条跟着盒子一起移动。
        let base = canvas.save_count();
        let shift = sticky_of(ctx, id);
        if shift.0 != 0.0 || shift.1 != 0.0 {
            canvas.translate(shift);
        }
        for geom in bars {
            if let Some(track) = track_color.filter(|track| track.a > 0.0) {
                self.paint.reset();
                self.paint.set_anti_alias(true);
                self.paint.set_color(track.to_argb());
                canvas.draw_rect(
                    Rect::from_xywh(geom.track[0], geom.track[1], geom.track[2], geom.track[3]),
                    &self.paint,
                );
            }
            let rect = Rect::from_xywh(
                geom.visible[0],
                geom.visible[1],
                geom.visible[2],
                geom.visible[3],
            );
            if rect.width() <= 0.0 || rect.height() <= 0.0 {
                continue;
            }
            // `--f-radius-pill`：胶囊形（半径 = 短边的一半）。
            let radius = rect.width().min(rect.height()) / 2.0;
            self.paint.reset();
            self.paint.set_anti_alias(true);
            self.paint.set_color(thumb_color.to_argb());
            canvas.draw_rrect(RRect::new_rect_xy(rect, radius, radius), &self.paint);
        }
        canvas.restore_to_count(base);
    }

    /// 按 Appendix E 的层序回放本上下文收集到的延迟条目。
    fn flush(
        &mut self,
        canvas: &Canvas,
        ctx: &Ctx<'_>,
        depth: u32,
        deferred_start: usize,
        arena_start: usize,
    ) {
        if self.deferred.len() <= deferred_start {
            return;
        }
        self.deferred[deferred_start..]
            .sort_by_key(|entry| (entry.layer.rank(), entry.z, entry.order));
        for index in deferred_start..self.deferred.len() {
            let entry = self.deferred[index];
            let context = ctx
                .layout
                .nodes
                .get(entry.id)
                .and_then(|node| style_for(node, ctx.styled))
                .is_some_and(establishes_context);
            canvas.save();
            for clip in &self.clip_arena[entry.clip_start..entry.clip_start + entry.clip_len] {
                canvas.clip_rrect(*clip, ClipOp::Intersect, true);
            }
            if entry.tx != 0.0 || entry.ty != 0.0 {
                canvas.translate((-entry.tx, -entry.ty));
            }
            if entry.sx != 0.0 || entry.sy != 0.0 {
                canvas.translate((entry.sx, entry.sy));
            }
            if context {
                self.paint_context(canvas, ctx, entry.id, depth + 1);
            } else {
                self.paint_unit(canvas, ctx, entry.id, depth + 1);
            }
            canvas.restore();
        }
        self.deferred.truncate(deferred_start);
        self.clip_arena.truncate(arena_start);
    }
}

/// 节点在父层叠上下文里的归属。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stacking {
    /// 普通流内内容：按树序画。
    InFlow,
    /// 定位元素（或带 `z-index` 的弹性/网格子项）：归入父上下文的某一层。
    Deferred(Layer),
}

/// Appendix E 的层序。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layer {
    Negative,
    Zero,
    Positive,
}

impl Layer {
    /// 层序权重：负层最先画，零层居中，正层最后。
    fn rank(self) -> u8 {
        match self {
            Layer::Negative => 0,
            Layer::Zero => 1,
            Layer::Positive => 2,
        }
    }
}

/// 延迟绘制条目。
#[derive(Debug, Clone, Copy)]
struct Deferred {
    layer: Layer,
    z: i32,
    /// 树序序号（同层同 `z-index` 时决定先后）。
    order: usize,
    id: LayoutId,
    /// 祖先裁剪在 [`Painter::clip_arena`] 里的起点与长度。
    clip_start: usize,
    clip_len: usize,
    /// 祖先滚动偏移的累加值（回放时先按它平移）。
    tx: f32,
    ty: f32,
    /// 祖先 sticky 偏移的累加值（回放时按它平移）。
    sx: f32,
    sy: f32,
}

/// 节点是否参与绘制：`display: none` 与 `opacity <= 0` 整棵子树跳过。
fn is_paintable(node: &LayoutNode, styled: &[StyledNode]) -> bool {
    let Some(style) = style_for(node, styled) else {
        return true;
    };
    style.display != Display::None && style.opacity.is_finite() && style.opacity > 0.0
}

/// `overflow` 是否裁剪内容。
fn clips_content(style: &ComputedStyle) -> bool {
    style.overflow_x != Overflow::Visible || style.overflow_y != Overflow::Visible
}

/// 元素是否建立层叠上下文（根元素由调用方直接当作上下文）。
fn establishes_context(style: &ComputedStyle) -> bool {
    (style.position != Position::Static && style.z_index.is_some())
        || style.opacity < 1.0
        || !style.transform.is_identity()
        || style.backdrop_blur.is_some()
}

/// 元素是否为弹性 / 网格容器（其直接子项的 `z-index` 无需定位也生效）。
fn is_flex_or_grid_container(node: &LayoutNode, styled: &[StyledNode]) -> bool {
    style_for(node, styled).is_some_and(|style| style.display.is_flex_or_grid())
}

/// 节点在父上下文里的层叠归属。
///
/// `z-index` 只对定位元素与弹性/网格子项生效；`position != static` 且 `z-index: auto`
/// 的元素按 Appendix E 第 6 步参与「零层」，与流内内容分开画。
fn stacking_of(style: &ComputedStyle, parent_flex: bool) -> Stacking {
    let positioned = style.position != Position::Static;
    let z_applies = positioned || parent_flex;
    if !z_applies {
        return Stacking::InFlow;
    }
    match style.z_index {
        None if !positioned => Stacking::InFlow,
        None => Stacking::Deferred(Layer::Zero),
        Some(z) if z < 0 => Stacking::Deferred(Layer::Negative),
        Some(0) => Stacking::Deferred(Layer::Zero),
        Some(_) => Stacking::Deferred(Layer::Positive),
    }
}

/// 一次 `paint` 调用的只读上下文。
struct Ctx<'a> {
    tree: &'a Tree,
    styled: &'a [StyledNode],
    layout: &'a LayoutTree,
    options: &'a PaintOptions,
    scale: f32,
    /// 每个源节点的滚动偏移。
    scroll_of: &'a dyn Fn(usize) -> (f32, f32),
    /// 每个布局节点的 sticky 偏移（只含非零项）。
    sticky: &'a HashMap<LayoutId, (f32, f32)>,
}

/// 盒子自身的 sticky 偏移。
fn sticky_of(ctx: &Ctx<'_>, id: LayoutId) -> (f32, f32) {
    ctx.sticky.get(&id).copied().unwrap_or((0.0, 0.0))
}

/// 盒子自身的内容滚动偏移（文本盒与伪元素不滚动）。
fn own_scroll(ctx: &Ctx<'_>, node: &LayoutNode) -> (f32, f32) {
    if node.kind != LayoutKind::Element {
        return (0.0, 0.0);
    }
    (ctx.scroll_of)(node.source)
}

/// 源节点是否为 `<svg>` 元素（越界 id 视为不是）。
fn is_svg_element(tree: &Tree, source: usize) -> bool {
    source < tree.len() && tree.node(source).tag == "svg"
}

/// 节点对应的计算样式；`styled` 长度不足或伪元素样式缺失时返回 `None`。
fn style_for<'a>(node: &LayoutNode, styled: &'a [StyledNode]) -> Option<&'a ComputedStyle> {
    let entry = styled.get(node.source)?;
    match node.kind {
        LayoutKind::Before => entry.before.as_deref(),
        LayoutKind::After => entry.after.as_deref(),
        LayoutKind::Placeholder => entry.placeholder.as_deref(),
        LayoutKind::SwatchWrapper => entry.swatch_wrapper.as_deref(),
        LayoutKind::Swatch => entry.swatch.as_deref(),
        LayoutKind::Element | LayoutKind::Text => Some(&entry.style),
    }
}

/// 盒子是否可画。
fn box_valid(node: &LayoutNode) -> bool {
    node.x.is_finite()
        && node.y.is_finite()
        && node.width.is_finite()
        && node.height.is_finite()
        && node.width > 0.0
        && node.height > 0.0
        && node.width <= MAX_BOX_SIDE
        && node.height <= MAX_BOX_SIDE
}

fn geometry_of(node: &LayoutNode, style: Option<&ComputedStyle>, scale: f32) -> Option<BoxGeom> {
    if !box_valid(node) {
        return None;
    }
    // 与 Chromium 一致：布局是分数精度，绘制前把 border box 的四条边吸附到设备像素。
    // 带变换的盒子也先吸附：变换原点取吸附后的 border box 中心（实测对勾的位置）。
    let rect = snap_rect(Rect::from_xywh(node.x, node.y, node.width, node.height), scale);
    let radii = style.map_or([Vector::new(0.0, 0.0); 4], |style| {
        let font_size = sanitize_font_size(style.font_size);
        resolve_radii(&style.border_radius, rect.width(), rect.height(), font_size)
    });
    Some(BoxGeom::new(rect, radii, node.border))
}

/// 不透明度图层的 bounds：border box 外扩阴影与轮廓，再并上变换后的包围盒。
fn layer_bounds(geom: &BoxGeom, style: &ComputedStyle, scale: f32) -> Option<Rect> {
    let mut grow = 0.0f32;
    for shadow in &style.box_shadow {
        let blur = clamp_non_negative(shadow.blur) * 1.5;
        let spread = finite(shadow.spread).max(0.0);
        let offset = finite(shadow.offset_x).abs().max(finite(shadow.offset_y).abs());
        grow = grow.max(blur + spread + offset);
    }
    let outline = folio_layout::used_border_width(style.outline_width, style.outline_style, scale)
        + clamp_non_negative(resolve_length(&style.outline_offset, 0.0, style.font_size));
    grow = grow.max(outline);
    let rect = inset_rect(geom.border, -grow, -grow, -grow, -grow);

    if style.transform.is_identity() {
        return Some(rect);
    }
    let matrix = transform_matrix(&style.transform, geom)?;
    let mut bounds = rect;
    for (x, y) in [
        (rect.left(), rect.top()),
        (rect.right(), rect.top()),
        (rect.right(), rect.bottom()),
        (rect.left(), rect.bottom()),
    ] {
        let point = matrix.map_point(Point::new(x, y));
        if !point.x.is_finite() || !point.y.is_finite() {
            return None;
        }
        bounds.join(Rect::from_ltrb(point.x, point.y, point.x, point.y));
    }
    Some(bounds)
}

/// CSS `transform`：以 border box 中心为原点合成矩阵。
fn transform_matrix(transform: &Transform, geom: &BoxGeom) -> Option<Matrix> {
    let rect = geom.border;
    let affine = transform.to_affine(rect.width(), rect.height());
    let (center_x, center_y) = (rect.center_x(), rect.center_y());
    let values = [
        affine.a,
        affine.c,
        center_x - affine.a * center_x - affine.c * center_y + affine.e,
        affine.b,
        affine.d,
        center_y - affine.b * center_x - affine.d * center_y + affine.f,
    ];
    if values.iter().any(|value| !value.is_finite()) {
        return None;
    }
    Some(Matrix::new_all(
        values[0], values[1], values[2], values[3], values[4], values[5], 0.0, 0.0, 1.0,
    ))
}

/// 调试：1px 半透明洋红描 border box 轮廓。
fn paint_debug_box(canvas: &Canvas, paint: &mut Paint, rect: Rect) {
    paint.reset();
    paint.set_anti_alias(true);
    paint.set_style(PaintStyle::Stroke);
    paint.set_stroke_width(1.0);
    paint.set_color(0x80FF_00FF);
    canvas.draw_rect(rect, paint);
}

/// 设备像素比：非有限值或非正数按 1.0 处理。
fn sanitize_scale(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        1.0
    }
}

fn sanitize_font_size(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        16.0
    }
}

/// 非预乘的浮点颜色（给 Skia 的渐变与着色器用）。
fn color4f(color: Color) -> Color4f {
    Color4f::new(
        f32::from(color.r) / 255.0,
        f32::from(color.g) / 255.0,
        f32::from(color.b) / 255.0,
        color.a.clamp(0.0, 1.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_layout::{LayoutKind, LayoutNode, LayoutTree};
    use folio_regress::{render_rgba, Image};
    use folio_style::computed::{BorderStyle, Corners, Edges};
    use folio_text::{LineHeight, TextAlign, TextEngine, TextStyleSpec};
    use folio_values::{parse_gradient, parse_shadow_list, parse_transform, Length};

    /// 页面背景色 `#f4f6fa`。
    const PAGE: Color = Color::rgb(0xf4, 0xf6, 0xfa);
    const WHITE: [u8; 4] = [255, 255, 255, 255];
    const PAGE_RGBA: [u8; 4] = [0xf4, 0xf6, 0xfa, 255];

    /// 一个只有背景色的盒子节点。
    fn box_node(source: usize, x: f32, y: f32, width: f32, height: f32) -> LayoutNode {
        LayoutNode {
            kind: LayoutKind::Element,
            source,
            parent: None,
            children: Vec::new(),
            x,
            y,
            width,
            height,
            content_x: x,
            content_y: y,
            content_width: width,
            content_height: height,
            padding: [0.0; 4],
            border: [0.0; 4],
            scroll_width: width,
            scroll_height: height,
            text: None,
            text_x: x,
            text_y: y,
            baseline: None,
        }
    }

    fn styled(style: ComputedStyle) -> StyledNode {
        StyledNode {
            style,
            before: None,
            after: None,
            placeholder: None,
            swatch_wrapper: None,
            swatch: None,
        }
    }

    fn tree(nodes: Vec<LayoutNode>, root: LayoutId) -> LayoutTree {
        LayoutTree {
            nodes,
            root: Some(root),
            index: Vec::new(),
        }
    }

    fn page_style() -> ComputedStyle {
        ComputedStyle {
            background_color: ColorValue::Rgba(PAGE),
            ..ComputedStyle::default()
        }
    }

    fn px(img: &Image, x: u32, y: u32) -> [u8; 4] {
        let index = (y as usize * img.width as usize + x as usize) * 4;
        [
            img.pixels[index],
            img.pixels[index + 1],
            img.pixels[index + 2],
            img.pixels[index + 3],
        ]
    }

    fn render(width: u32, height: u32, styled: &[StyledNode], layout: &LayoutTree) -> Image {
        render_with_tree(width, height, &Tree::new(), styled, layout)
    }

    fn render_with_tree(
        width: u32,
        height: u32,
        tree: &Tree,
        styled: &[StyledNode],
        layout: &LayoutTree,
    ) -> Image {
        let mut painter = Painter::new();
        let options = PaintOptions::default();
        render_rgba(width, height, |canvas| {
            painter.paint(canvas, tree, styled, layout, &options);
        })
        .unwrap()
    }

    /// 页面根节点 + 一个子节点。
    fn page_with_child(child: LayoutNode, width: u32, height: u32) -> LayoutTree {
        let mut root = box_node(0, 0.0, 0.0, width as f32, height as f32);
        root.children = vec![1];
        tree(vec![root, child], 0)
    }

    #[test]
    fn solid_card_is_clipped_by_border_radius() {
        let radius = Length::Px(12.0);
        let card = ComputedStyle {
            background_color: ColorValue::Rgba(Color::rgb(0xff, 0xff, 0xff)),
            border_radius: Corners {
                top_left: radius.clone(),
                top_right: radius.clone(),
                bottom_right: radius.clone(),
                bottom_left: radius,
            },
            ..ComputedStyle::default()
        };
        let styled = vec![styled(page_style()), styled(card)];
        let layout = page_with_child(box_node(1, 30.0, 30.0, 60.0, 40.0), 120, 120);

        let img = render(120, 120, &styled, &layout);
        assert_eq!(px(&img, 60, 50), WHITE);
        // 圆角处被裁掉，露出页面背景。
        assert_eq!(px(&img, 30, 30), PAGE_RGBA);
        assert_eq!(px(&img, 5, 5), PAGE_RGBA);
    }

    #[test]
    fn outer_shadow_darkens_below_but_not_above() {
        let card = ComputedStyle {
            background_color: ColorValue::Rgba(Color::rgb(0xff, 0xff, 0xff)),
            box_shadow: parse_shadow_list("0 8px 8px rgba(16, 24, 40, 0.5)").unwrap(),
            ..ComputedStyle::default()
        };
        let styled = vec![styled(page_style()), styled(card)];
        let layout = page_with_child(box_node(1, 30.0, 30.0, 60.0, 40.0), 120, 120);

        let img = render(120, 120, &styled, &layout);
        // 卡片下方 2px 处被阴影压暗。
        let below = px(&img, 60, 72);
        assert!(
            (100..=170).contains(&below[0]),
            "阴影应压暗下方像素，实际 {below:?}"
        );
        assert_eq!(below[3], 255);
        // 卡片正上方离阴影 4σ，不受影响。
        let above = px(&img, 60, 22);
        assert!(
            above[0] >= 243 && above[2] >= 249,
            "阴影不应影响上方像素，实际 {above:?}"
        );
        // 卡片自身仍是白色。
        assert_eq!(px(&img, 60, 50), WHITE);
    }

    #[test]
    fn linear_gradient_runs_top_to_bottom() {
        let card = ComputedStyle {
            bg_images: vec![Some(
                parse_gradient("linear-gradient(180deg, #ff0000, #0000ff)").unwrap(),
            )],
            ..ComputedStyle::default()
        };
        let styled = vec![styled(page_style()), styled(card)];
        let layout = page_with_child(box_node(1, 10.0, 10.0, 60.0, 60.0), 80, 80);

        let img = render(80, 80, &styled, &layout);
        let top = px(&img, 40, 12);
        let middle = px(&img, 40, 40);
        let bottom = px(&img, 40, 68);
        assert!(top[0] > 200 && top[2] < 60, "顶部应接近红：{top:?}");
        assert!(
            bottom[2] > 200 && bottom[0] < 60,
            "底部应接近蓝：{bottom:?}"
        );
        assert!(
            (60..200).contains(&middle[0]) && (60..200).contains(&middle[2]),
            "中间应是紫色：{middle:?}"
        );
        // 通道单调。
        assert!(top[0] > middle[0] && middle[0] > bottom[0]);
        assert!(top[2] < middle[2] && middle[2] < bottom[2]);
    }

    #[test]
    fn border_ring_is_one_pixel_wide() {
        let card = ComputedStyle {
            background_color: ColorValue::Rgba(Color::rgb(0xff, 0xff, 0xff)),
            border_width: Edges::all(1.0),
            border_style: Edges::all(BorderStyle::Solid),
            border_color: Edges::all(ColorValue::Rgba(Color::rgb(0xe3, 0xe8, 0xf0))),
            ..ComputedStyle::default()
        };
        let styled = vec![styled(page_style()), styled(card)];
        let mut child = box_node(1, 20.0, 20.0, 60.0, 40.0);
        child.border = [1.0; 4];
        let layout = page_with_child(child, 100, 80);

        let img = render(100, 80, &styled, &layout);
        assert_eq!(px(&img, 20, 40), [0xe3, 0xe8, 0xf0, 255]);
        assert_eq!(px(&img, 23, 40), WHITE);
        assert_eq!(px(&img, 19, 40), PAGE_RGBA);
    }

    #[test]
    fn overflow_hidden_clips_child() {
        let parent = ComputedStyle {
            background_color: ColorValue::Rgba(Color::rgb(0xff, 0xff, 0xff)),
            overflow_x: Overflow::Hidden,
            overflow_y: Overflow::Hidden,
            ..ComputedStyle::default()
        };
        let child = ComputedStyle {
            background_color: ColorValue::Rgba(Color::rgb(0xff, 0, 0)),
            ..ComputedStyle::default()
        };
        let styled = vec![styled(page_style()), styled(parent), styled(child)];

        let mut root = box_node(0, 0.0, 0.0, 100.0, 100.0);
        root.children = vec![1];
        let mut parent_node = box_node(1, 20.0, 20.0, 40.0, 40.0);
        parent_node.children = vec![2];
        let child_node = box_node(2, 30.0, 30.0, 60.0, 60.0);
        let layout = tree(vec![root, parent_node, child_node], 0);

        let img = render(100, 100, &styled, &layout);
        assert_eq!(px(&img, 40, 40), [255, 0, 0, 255]);
        assert_eq!(px(&img, 70, 70), PAGE_RGBA);
    }

    #[test]
    fn opacity_blends_with_background() {
        let page = ComputedStyle {
            background_color: ColorValue::Rgba(Color::rgb(0, 0, 0)),
            ..ComputedStyle::default()
        };
        let card = ComputedStyle {
            background_color: ColorValue::Rgba(Color::rgb(0xff, 0xff, 0xff)),
            opacity: 0.5,
            ..ComputedStyle::default()
        };
        let styled = vec![styled(page), styled(card)];
        let layout = page_with_child(box_node(1, 30.0, 30.0, 60.0, 40.0), 120, 120);

        let img = render(120, 120, &styled, &layout);
        let blended = px(&img, 60, 50);
        for channel in &blended[..3] {
            assert!(
                (i32::from(*channel) - 128).abs() <= 4,
                "半透明应与背景取中间值：{blended:?}"
            );
        }
    }

    #[test]
    fn text_ink_follows_text_origin() {
        let mut engine = TextEngine::new();
        let spec = TextStyleSpec {
            families: vec!["Microsoft YaHei UI".to_string()],
            size: 20.0,
            weight: 400,
            italic: false,
            color: Color::rgb(0, 0, 0),
            letter_spacing: 0.0,
            line_height: LineHeight::Normal,
            tabular_nums: false,
        };
        let text = engine.layout("中文排版测试", &spec, Some(300.0), TextAlign::Left, None);
        let styled = vec![styled(page_style()), styled(ComputedStyle::default())];

        let ink = |text_x: f32| {
            let mut child = box_node(1, 10.0, 10.0, 300.0, 60.0);
            child.text = Some(text.clone());
            child.text_x = text_x;
            child.text_y = 10.0;
            let layout = page_with_child(child, 320, 80);
            let img = render(320, 80, &styled, &layout);
            ink_bounds(&img)
        };
        let (left, top, right, bottom) = ink(10.0);
        assert!(right > left && bottom > top, "应画出墨迹：{left},{top},{right},{bottom}");
        let (shifted_left, shifted_top, shifted_right, shifted_bottom) = ink(30.0);
        assert_eq!(shifted_left, left + 20);
        assert_eq!(shifted_right, right + 20);
        assert_eq!((shifted_top, shifted_bottom), (top, bottom));
    }

    /// 非页面背景像素的包围盒。
    fn ink_bounds(img: &Image) -> (u32, u32, u32, u32) {
        let mut bounds = (u32::MAX, u32::MAX, 0u32, 0u32);
        for y in 0..img.height {
            for x in 0..img.width {
                if px(img, x, y) != PAGE_RGBA {
                    bounds = (
                        bounds.0.min(x),
                        bounds.1.min(y),
                        bounds.2.max(x),
                        bounds.3.max(y),
                    );
                }
            }
        }
        bounds
    }

    /// 原版 demo 里的刷新图标（`demo-index.html` 底栏与图标按钮）。
    const REFRESH_ICON: &str = "M20.5 12a8.5 8.5 0 1 1-2.6-6.1";

    /// 造一棵 `<div><svg viewBox><path/><path/></svg></div>`，返回 `(tree, svg 节点 id)`。
    fn icon_tree(paths: &[&str]) -> (Tree, usize) {
        let mut tree = Tree::new();
        let host = tree.element("div");
        let svg = tree.element("svg");
        tree.set_attr(svg, "viewBox", "0 0 24 24");
        tree.set_attr(svg, "fill", "none");
        tree.set_attr(svg, "stroke", "currentColor");
        tree.set_attr(svg, "stroke-width", "2.1");
        tree.set_attr(svg, "stroke-linecap", "round");
        tree.set_attr(svg, "stroke-linejoin", "round");
        for d in paths {
            let path = tree.element("path");
            tree.set_attr(path, "d", d);
            tree.append(svg, path);
        }
        tree.append(host, svg);
        tree.set_root(host);
        (tree, svg)
    }

    #[test]
    fn svg_icon_strokes_inside_its_content_box() {
        let (dom, svg) = icon_tree(&[REFRESH_ICON, "M20.5 4.2v5.2h-5.2"]);
        let ink = Color::rgb(0x1f, 0x2a, 0x44);
        let styled = vec![
            styled(page_style()),
            styled(ComputedStyle {
                color: ink,
                ..ComputedStyle::default()
            }),
        ];
        let mut root = box_node(0, 0.0, 0.0, 60.0, 60.0);
        root.children = vec![1];
        let icon = box_node(svg, 10.0, 10.0, 40.0, 40.0);
        let layout = tree(vec![root, icon], 0);

        let img = render_with_tree(60, 60, &dom, &styled, &layout);
        let (left, top, right, bottom) = ink_bounds(&img);
        assert!(
            right > left && bottom > top,
            "图标应画出墨迹：{left},{top},{right},{bottom}"
        );
        // 墨迹必须落在内容盒内（外层 <svg> 默认 overflow: hidden）。
        assert!(
            left >= 10 && top >= 10 && right <= 49 && bottom <= 49,
            "墨迹越界：{left},{top},{right},{bottom}"
        );
        let mut solid = 0u32;
        for y in 0..60 {
            for x in 0..60 {
                if px(&img, x, y) == [0x1f, 0x2a, 0x44, 255] {
                    solid += 1;
                }
            }
        }
        assert!(solid > 40, "描边像素过少：{solid}");
        assert!(solid < 1200, "描边像素过多：{solid}");
    }

    #[test]
    fn svg_subtree_is_not_painted_as_css_boxes() {
        // <svg> 的内容按源树渲染；布局树里挂在它下面的子盒子不应被画出来。
        let (dom, svg) = icon_tree(&["M2 2 L22 2 L22 22 Z"]);
        let styled = vec![
            styled(page_style()),
            styled(ComputedStyle {
                color: Color::rgb(0, 0, 0),
                ..ComputedStyle::default()
            }),
            styled(ComputedStyle {
                background_color: ColorValue::Rgba(Color::rgb(255, 0, 0)),
                ..ComputedStyle::default()
            }),
        ];
        let mut root = box_node(0, 0.0, 0.0, 60.0, 60.0);
        root.children = vec![1];
        let mut icon = box_node(svg, 10.0, 10.0, 40.0, 40.0);
        icon.children = vec![2];
        let ghost = box_node(2, 10.0, 10.0, 40.0, 40.0);
        let layout = tree(vec![root, icon, ghost], 0);

        let img = render_with_tree(60, 60, &dom, &styled, &layout);
        // 三角形（viewBox 24 → 40px）内部应是页面背景（fill="none"），而不是子盒子的红色。
        // 取 (40, 20)：在三角形内部，且离三条边都足够远。
        assert_eq!(px(&img, 40, 20), PAGE_RGBA);
    }

    #[test]
    fn shadow_cache_does_not_change_pixels() {
        let first = ComputedStyle {
            background_color: ColorValue::Rgba(Color::rgb(0xff, 0xff, 0xff)),
            box_shadow: parse_shadow_list("0 2px 4px rgba(16, 24, 40, 0.3)").unwrap(),
            ..ComputedStyle::default()
        };
        let second = ComputedStyle {
            background_color: ColorValue::Rgba(Color::rgb(0xff, 0xff, 0xff)),
            box_shadow: parse_shadow_list("0 6px 12px rgba(16, 24, 40, 0.2)").unwrap(),
            ..ComputedStyle::default()
        };
        let styled = vec![styled(page_style()), styled(first), styled(second)];

        let mut root = box_node(0, 0.0, 0.0, 120.0, 120.0);
        root.children = vec![1, 2];
        let layout = tree(
            vec![
                root,
                box_node(1, 10.0, 10.0, 40.0, 30.0),
                box_node(2, 60.0, 60.0, 40.0, 30.0),
            ],
            0,
        );

        let mut painter = Painter::new();
        let options = PaintOptions::default();
        let draw = |painter: &mut Painter| {
            render_rgba(120, 120, |canvas| {
                painter.paint(canvas, &Tree::new(), &styled, &layout, &options);
            })
            .unwrap()
        };

        let cold = draw(&mut painter);
        assert!(painter.cache_len() >= 2, "应缓存两张阴影精灵");
        let warm = draw(&mut painter);
        painter.clear_cache();
        assert_eq!(painter.cache_len(), 0);
        let rebuilt = draw(&mut painter);

        assert_eq!(cold.pixels, warm.pixels);
        assert_eq!(cold.pixels, rebuilt.pixels);
    }

    #[test]
    fn decorations_render_without_panic() {
        let card = ComputedStyle {
            background_color: ColorValue::Rgba(Color::rgb(0xff, 0xff, 0xff)),
            box_shadow: parse_shadow_list(
                "inset 0 2px 4px rgba(0, 0, 0, 0.4), 0 4px 8px rgba(0, 0, 0, 0.3)",
            )
            .unwrap(),
            border_width: Edges::all(4.0),
            border_style: Edges {
                top: BorderStyle::Dashed,
                right: BorderStyle::Solid,
                bottom: BorderStyle::Dotted,
                left: BorderStyle::Solid,
            },
            border_color: Edges::all(ColorValue::Rgba(Color::rgb(0x33, 0x66, 0x99))),
            outline_width: 2.0,
            outline_style: BorderStyle::Solid,
            outline_color: ColorValue::Rgba(Color::rgb(0xff, 0, 0)),
            outline_offset: Length::Px(2.0),
            transform: parse_transform("rotate(10deg)").unwrap(),
            z_index: Some(1),
            ..ComputedStyle::default()
        };
        let styled = vec![styled(page_style()), styled(card)];
        let mut child = box_node(1, 30.0, 30.0, 60.0, 40.0);
        child.border = [4.0; 4];
        let layout = page_with_child(child, 120, 120);

        let img = render(120, 120, &styled, &layout);
        // 内阴影只压暗边缘，中心仍是白色。
        assert_eq!(px(&img, 60, 50), WHITE);
    }

    #[test]
    fn invalid_layout_does_not_panic() {
        let mut painter = Painter::new();
        let options = PaintOptions::default();

        // 空布局树（root 为 None）。
        let empty = LayoutTree::default();
        render_rgba(8, 8, |canvas| {
            painter.paint(canvas, &Tree::new(), &[], &empty, &options);
        })
        .unwrap();

        // NaN / 无穷尺寸、children 越界且自环、styled 长度不足。
        let mut broken = box_node(0, f32::NAN, 0.0, f32::INFINITY, 10.0);
        broken.children = vec![7, 0];
        let layout = tree(vec![broken], 0);
        render_rgba(8, 8, |canvas| {
            painter.paint(canvas, &Tree::new(), &[], &layout, &options);
        })
        .unwrap();

        // 负尺寸与超大尺寸。
        let mut negative = box_node(0, 0.0, 0.0, -10.0, 0.0);
        negative.children = vec![1];
        let layout = tree(vec![negative, box_node(1, 0.0, 0.0, f32::MAX, f32::MAX)], 0);
        render_rgba(8, 8, |canvas| {
            painter.paint(canvas, &Tree::new(), &[], &layout, &options);
        })
        .unwrap();
    }

    /// 滚动容器（40×40，`overflow-y: auto`）+ 一个 40×40 的红色子盒（内容高 80）。
    fn scroll_scene() -> (Vec<StyledNode>, LayoutTree) {
        let container = ComputedStyle {
            background_color: ColorValue::Rgba(Color::rgb(0xff, 0xff, 0xff)),
            overflow_y: Overflow::Auto,
            ..ComputedStyle::default()
        };
        let child = ComputedStyle {
            background_color: ColorValue::Rgba(Color::rgb(0xff, 0, 0)),
            ..ComputedStyle::default()
        };
        let styled = vec![styled(page_style()), styled(container), styled(child)];

        let mut root = box_node(0, 0.0, 0.0, 100.0, 100.0);
        root.children = vec![1];
        let mut container_node = box_node(1, 20.0, 20.0, 40.0, 40.0);
        container_node.children = vec![2];
        container_node.scroll_height = 80.0;
        let child_node = box_node(2, 20.0, 40.0, 40.0, 40.0);
        (styled, tree(vec![root, container_node, child_node], 0))
    }

    #[test]
    fn scrolled_content_moves_up_and_stays_clipped() {
        let (styled, layout) = scroll_scene();
        let mut painter = Painter::new();
        let options = PaintOptions::default();

        let plain = render_rgba(100, 100, |canvas| {
            painter.paint_with_scroll(canvas, &Tree::new(), &styled, &layout, &options, &|_| {
                (0.0, 0.0)
            });
        })
        .unwrap();
        // 未滚动：子盒在容器下半段
        assert_eq!(px(&plain, 30, 50), [255, 0, 0, 255]);
        assert_eq!(px(&plain, 30, 30), WHITE);

        let scrolled = render_rgba(100, 100, |canvas| {
            painter.paint_with_scroll(canvas, &Tree::new(), &styled, &layout, &options, &|node| {
                if node == 1 {
                    (0.0, 40.0)
                } else {
                    (0.0, 0.0)
                }
            });
        })
        .unwrap();
        // 滚动 40px：内容上移，上半段变成红色，下半段露出容器底色
        assert_eq!(px(&scrolled, 30, 30), [255, 0, 0, 255]);
        assert_eq!(px(&scrolled, 30, 50), WHITE);
        // 裁剪仍然生效：容器之外是页面底色
        assert_eq!(px(&scrolled, 30, 70), PAGE_RGBA);
    }

    #[test]
    fn overlay_scrollbar_is_painted_on_the_right_edge() {
        let (mut styled, layout) = scroll_scene();
        styled[1].style.scrollbar_color =
            Some((Color::rgb(0, 0, 0xff), Color::rgb(0xff, 0xff, 0xff)));
        let mut painter = Painter::new();
        let appearance = ScrollbarPaint {
            hover_thumb: Color::rgb(0, 0xff, 0),
            fallback_thumb: Color::rgb(0x80, 0x80, 0x80),
            hovered: None,
        };
        let options = PaintOptions {
            scrollbars: Some(appearance),
            ..PaintOptions::default()
        };
        let image = render_rgba(100, 100, |canvas| {
            painter.paint_with_scroll(canvas, &Tree::new(), &styled, &layout, &options, &|_| {
                (0.0, 0.0)
            });
        })
        .unwrap();
        // 轨道贴容器右内侧 8px，拇指可见部分 4px 胶囊：x 54..58、y 22..42
        assert_eq!(px(&image, 55, 30), [0, 0, 255, 255]);
        // 轨道下半段没有拇指
        assert_eq!(px(&image, 55, 55), WHITE);

        // 悬停时换成悬停色
        let hovered = PaintOptions {
            scrollbars: Some(ScrollbarPaint {
                hovered: Some(1),
                ..appearance
            }),
            ..PaintOptions::default()
        };
        let image = render_rgba(100, 100, |canvas| {
            painter.paint_with_scroll(canvas, &Tree::new(), &styled, &layout, &hovered, &|_| {
                (0.0, 0.0)
            });
        })
        .unwrap();
        assert_eq!(px(&image, 55, 30), [0, 255, 0, 255]);

        // 不画滚动条时同一位置是容器底色
        let plain = render(100, 100, &styled, &layout);
        assert_eq!(px(&plain, 55, 30), WHITE);
    }

    /// 滚动容器（100×100，内容高 300）+ 粘性头（0..20）+ 内容（20..300）。
    fn sticky_scene() -> (Vec<StyledNode>, LayoutTree) {
        let container = ComputedStyle {
            background_color: ColorValue::Rgba(Color::rgb(0xff, 0xff, 0xff)),
            overflow_y: Overflow::Auto,
            ..ComputedStyle::default()
        };
        let head = ComputedStyle {
            background_color: ColorValue::Rgba(Color::rgb(0, 0, 0xff)),
            position: Position::Sticky,
            top: Length::Px(0.0),
            z_index: Some(1),
            ..ComputedStyle::default()
        };
        let content = ComputedStyle {
            background_color: ColorValue::Rgba(Color::rgb(0xff, 0, 0)),
            ..ComputedStyle::default()
        };
        let styled = vec![
            styled(page_style()),
            styled(container),
            styled(head),
            styled(content),
        ];

        let mut root = box_node(0, 0.0, 0.0, 100.0, 100.0);
        root.children = vec![1];
        let mut container_node = box_node(1, 0.0, 0.0, 100.0, 100.0);
        container_node.children = vec![2, 3];
        container_node.scroll_height = 300.0;
        let mut head_node = box_node(2, 0.0, 0.0, 100.0, 20.0);
        head_node.parent = Some(1);
        let mut content_node = box_node(3, 0.0, 20.0, 100.0, 280.0);
        content_node.parent = Some(1);
        (
            styled,
            tree(vec![root, container_node, head_node, content_node], 0),
        )
    }

    #[test]
    fn sticky_header_pins_to_the_scrollport() {
        let (styled, layout) = sticky_scene();
        let mut painter = Painter::new();
        let options = PaintOptions::default();
        let scrolled = render_rgba(100, 100, |canvas| {
            painter.paint_with_scroll(canvas, &Tree::new(), &styled, &layout, &options, &|node| {
                if node == 1 {
                    (0.0, 30.0)
                } else {
                    (0.0, 0.0)
                }
            });
        })
        .unwrap();
        // 头被吸在视口顶部（y 0..20），下面的内容滚上来
        assert_eq!(px(&scrolled, 50, 10), [0, 0, 255, 255]);
        assert_eq!(px(&scrolled, 50, 50), [255, 0, 0, 255]);
    }

    #[test]
    fn positioned_descendant_of_a_scrolling_context_moves_once() {
        // 容器自己是层叠上下文（relative + z-index）且在滚动：它的定位后代只应该被滚动平移一次。
        let container = ComputedStyle {
            background_color: ColorValue::Rgba(Color::rgb(0xff, 0xff, 0xff)),
            overflow_y: Overflow::Auto,
            position: Position::Relative,
            z_index: Some(1),
            ..ComputedStyle::default()
        };
        let content = ComputedStyle {
            background_color: ColorValue::Rgba(Color::rgb(0xff, 0, 0)),
            ..ComputedStyle::default()
        };
        let floating = ComputedStyle {
            background_color: ColorValue::Rgba(Color::rgb(0, 0xff, 0)),
            position: Position::Absolute,
            z_index: Some(2),
            ..ComputedStyle::default()
        };
        let styled = vec![
            styled(page_style()),
            styled(container),
            styled(content),
            styled(floating),
        ];

        let mut root = box_node(0, 0.0, 0.0, 100.0, 100.0);
        root.children = vec![1];
        let mut container_node = box_node(1, 0.0, 0.0, 100.0, 100.0);
        container_node.children = vec![2, 3];
        container_node.scroll_height = 300.0;
        let mut content_node = box_node(2, 0.0, 20.0, 100.0, 280.0);
        content_node.parent = Some(1);
        let mut floating_node = box_node(3, 0.0, 40.0, 100.0, 20.0);
        floating_node.parent = Some(1);

        let mut painter = Painter::new();
        let options = PaintOptions::default();
        let image = render_rgba(100, 100, |canvas| {
            painter.paint_with_scroll(
                canvas,
                &Tree::new(),
                &styled,
                &tree(vec![root, container_node, content_node, floating_node], 0),
                &options,
                &|node| {
                    if node == 1 {
                        (0.0, 30.0)
                    } else {
                        (0.0, 0.0)
                    }
                },
            );
        })
        .unwrap();
        // 浮动块布局位置 y=40，滚动 30px → 视口 y 10..30
        assert_eq!(px(&image, 50, 15), [0, 255, 0, 255]);
        assert_eq!(px(&image, 50, 5), [255, 0, 0, 255]);
        assert_eq!(px(&image, 50, 50), [255, 0, 0, 255]);
    }
}
