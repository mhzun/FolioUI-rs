//! `ComputedStyle` → taffy `Style` 的映射。
//!
//! - **百分比**原样交给 taffy，由它按属性语义选基准（尺寸用父内容盒，margin / padding / inset
//!   用包含块对应轴）；这样不需要预先知道父盒尺寸，也就不会因为缺基准而退化。
//! - **`calc()` 等表达式**用 [`LengthCtx`] 求值（`em` / `rem` / `vw` / `vh` 都有基准）；
//!   内含百分比而无法求值的表达式退化为 auto。
//! - **非法值**（`NaN` / 无穷 / 负的尺寸、负的 padding）按 CSS 语义退化：尺寸类 → auto，
//!   padding / border / gap → 0，绝不 panic。
//! - `box_sizing` 必须映射：原版 CSS 全局 `* { box-sizing: border-box }`。
//! - `border-style: none | hidden` 时使用宽度 0（与浏览器的 used value 一致）。

use folio_style::computed::{
    AlignItems, BorderStyle, BoxSizing, Display, FlexDirection, FlexWrap, JustifyContent, Overflow,
    Position, RepeatCount, TrackSize,
};
use folio_style::ComputedStyle;
use folio_values::{Length, LengthCtx};
use taffy::{
    AlignItems as TAlignItems, BoxSizing as TBoxSizing, CheapCloneStr, Dimension,
    Display as TDisplay, FlexDirection as TFlexDirection, FlexWrap as TFlexWrap,
    GridTemplateComponent, GridTemplateRepetition, JustifyContent as TJustifyContent,
    LengthPercentage, LengthPercentageAuto, MaxTrackSizingFunction, MinMax, MinTrackSizingFunction,
    Overflow as TOverflow, Point, Position as TPosition, Rect, RepetitionCount, Size, Style,
    TrackSizingFunction,
};

/// 映射上下文：相对单位的基准。
#[derive(Debug, Clone, Copy)]
pub(crate) struct MapCtx {
    /// 根元素字号（`rem` 基准）。
    pub root_font_size: f32,
    pub viewport_width: f32,
    pub viewport_height: f32,
    /// 设备像素比：边框与轮廓宽度的使用值按它向下取整。
    pub device_scale: f32,
}

impl MapCtx {
    fn length_ctx(&self, font_size: f32) -> LengthCtx {
        LengthCtx::new(
            None,
            font_size,
            self.root_font_size,
            self.viewport_width,
            self.viewport_height,
        )
    }
}

/// 长度分类结果：无法解析的一律退化为 auto。
#[derive(Debug, Clone, Copy)]
enum Resolved {
    Auto,
    Px(f32),
    Percent(f32),
}

fn finite(value: f32) -> Option<f32> {
    value.is_finite().then_some(value)
}

/// 按 CSS 语义把 [`Length`] 分类；`allow_negative` 为 false 时负值视为非法声明。
fn classify(len: &Length, ctx: &LengthCtx, allow_negative: bool) -> Resolved {
    let usable = |value: f32| finite(value).filter(|value| allow_negative || *value >= 0.0);
    match len {
        Length::Auto | Length::Fr(_) => Resolved::Auto,
        Length::Percent(percent) => match finite(*percent) {
            Some(percent) => Resolved::Percent(percent / 100.0),
            None => Resolved::Auto,
        },
        Length::Px(px) => match usable(*px) {
            Some(px) => Resolved::Px(px),
            None => Resolved::Auto,
        },
        Length::Expr(expr) => match expr.resolve(ctx).and_then(usable) {
            Some(px) => Resolved::Px(px),
            None => Resolved::Auto,
        },
    }
}

/// 尺寸类（`width` / `height` / `flex-basis`）。
fn dimension(len: &Length, ctx: &LengthCtx) -> Dimension {
    match classify(len, ctx, false) {
        Resolved::Auto => Dimension::auto(),
        Resolved::Px(px) => Dimension::length(px),
        Resolved::Percent(percent) => Dimension::percent(percent),
    }
}

/// 尺寸类属性是否映射成确定值（不是 auto）。
///
/// 原子行内盒据此决定走 shrink-to-fit 还是按 CSS 指定宽度解析。
pub(crate) fn is_definite_size(len: &Length, ctx: &LengthCtx) -> bool {
    !matches!(classify(len, ctx, false), Resolved::Auto)
}

/// 允许 auto 与负值（`margin` / `inset`）。
fn auto_length(len: &Length, ctx: &LengthCtx) -> LengthPercentageAuto {
    match classify(len, ctx, true) {
        Resolved::Auto => LengthPercentageAuto::auto(),
        Resolved::Px(px) => LengthPercentageAuto::length(px),
        Resolved::Percent(percent) => LengthPercentageAuto::percent(percent),
    }
}

/// 不允许 auto 与负值（`min-*` / `max-*`）：非法值退化为 auto（等价于不限制）。
fn limit_length(len: &Length, ctx: &LengthCtx) -> LengthPercentageAuto {
    match classify(len, ctx, false) {
        Resolved::Auto => LengthPercentageAuto::auto(),
        Resolved::Px(px) => LengthPercentageAuto::length(px),
        Resolved::Percent(percent) => LengthPercentageAuto::percent(percent),
    }
}

/// 不允许 auto 与负值（`padding` / `gap`）：非法值退化为 0。
fn spacing(len: &Length, ctx: &LengthCtx) -> LengthPercentage {
    match classify(len, ctx, false) {
        Resolved::Auto => LengthPercentage::length(0.0),
        Resolved::Px(px) => LengthPercentage::length(px),
        Resolved::Percent(percent) => LengthPercentage::percent(percent),
    }
}

/// 边框 / 轮廓宽度的**使用值**。
///
/// CSS Backgrounds and Borders 3 §4.3：使用值按设备像素向下取整；边框风格不是
/// `none` / `hidden` 且宽度大于 0 时至少 1 设备像素。Chromium 实测
/// `1.5px → 1px`、`0.25px → 1px`、`2.5px → 2px`、`3.99px → 3px`。
pub fn used_border_width(width: f32, kind: BorderStyle, scale: f32) -> f32 {
    if matches!(kind, BorderStyle::None | BorderStyle::Hidden) {
        return 0.0;
    }
    if !width.is_finite() || width <= 0.0 {
        return 0.0;
    }
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    (width * scale).floor().max(1.0) / scale
}

/// 使用后的 border 宽度。
fn border_px(width: f32, style: BorderStyle, ctx: &MapCtx) -> LengthPercentage {
    LengthPercentage::length(used_border_width(width, style, ctx.device_scale))
}

fn map_display(display: Display) -> TDisplay {
    match display {
        Display::Block | Display::InlineBlock | Display::Inline | Display::Contents => {
            TDisplay::Block
        }
        Display::Flex | Display::InlineFlex => TDisplay::Flex,
        Display::Grid | Display::InlineGrid => TDisplay::Grid,
        Display::None => TDisplay::None,
        // 表格盒由 `folio-layout` 的表格算法接管：taffy 侧只需要一个块级叶子，
        // 尺寸走 measure 回调（表格内部结构不挂进 taffy 树）。
        Display::Table
        | Display::InlineTable
        | Display::TableHeaderGroup
        | Display::TableRowGroup
        | Display::TableFooterGroup
        | Display::TableRow
        | Display::TableCell
        | Display::TableCaption
        | Display::TableColumn
        | Display::TableColumnGroup => TDisplay::Block,
    }
}

fn map_position(position: Position) -> TPosition {
    match position {
        Position::Static => TPosition::Static,
        Position::Relative => TPosition::Relative,
        Position::Absolute => TPosition::Absolute,
        Position::Fixed => TPosition::Fixed,
        Position::Sticky => TPosition::Sticky,
    }
}

fn map_overflow(overflow: Overflow) -> TOverflow {
    match overflow {
        Overflow::Visible => TOverflow::Visible,
        Overflow::Hidden => TOverflow::Hidden,
        Overflow::Clip => TOverflow::Clip,
        // taffy 没有 `auto`；滚动条宽度为 0 时 `scroll` 与 `hidden` 的盒模型一致。
        Overflow::Scroll | Overflow::Auto => TOverflow::Scroll,
    }
}

fn map_align_items(align: AlignItems) -> TAlignItems {
    match align {
        AlignItems::Start => TAlignItems::START,
        AlignItems::End => TAlignItems::END,
        AlignItems::Center => TAlignItems::CENTER,
        AlignItems::Baseline => TAlignItems::BASELINE,
        AlignItems::Stretch => TAlignItems::STRETCH,
    }
}

fn map_justify_content(justify: JustifyContent) -> TJustifyContent {
    match justify {
        // grid 里 `normal` 等于 `stretch`（auto 轨道吃掉剩余空间），flex 里等于 `flex-start`；
        // taffy 内部按 display 分别解析，这里必须原样传 NORMAL，不能退化成 START。
        JustifyContent::Normal => TJustifyContent::NORMAL,
        JustifyContent::Start => TJustifyContent::START,
        JustifyContent::End => TJustifyContent::END,
        JustifyContent::Center => TJustifyContent::CENTER,
        JustifyContent::SpaceBetween => TJustifyContent::SPACE_BETWEEN,
        JustifyContent::SpaceAround => TJustifyContent::SPACE_AROUND,
        JustifyContent::SpaceEvenly => TJustifyContent::SPACE_EVENLY,
    }
}

fn map_flex_direction(direction: FlexDirection) -> TFlexDirection {
    match direction {
        FlexDirection::Row => TFlexDirection::Row,
        FlexDirection::RowReverse => TFlexDirection::RowReverse,
        FlexDirection::Column => TFlexDirection::Column,
        FlexDirection::ColumnReverse => TFlexDirection::ColumnReverse,
    }
}

fn map_flex_wrap(wrap: FlexWrap) -> TFlexWrap {
    match wrap {
        FlexWrap::NoWrap => TFlexWrap::NoWrap,
        FlexWrap::Wrap => TFlexWrap::Wrap,
        FlexWrap::WrapReverse => TFlexWrap::WrapReverse,
    }
}

fn flex_factor(value: f32) -> f32 {
    finite(value).map_or(0.0, |value| value.max(0.0))
}

fn min_track(len: &Length, ctx: &LengthCtx) -> MinTrackSizingFunction {
    match classify(len, ctx, false) {
        Resolved::Px(px) => MinTrackSizingFunction::length(px),
        Resolved::Percent(percent) => MinTrackSizingFunction::percent(percent),
        // `fr` 不能出现在 minmax 的下限里，退化为 auto。
        Resolved::Auto => MinTrackSizingFunction::auto(),
    }
}

fn max_track(len: &Length, ctx: &LengthCtx) -> MaxTrackSizingFunction {
    if let Length::Fr(fraction) = len {
        return match finite(*fraction) {
            Some(fraction) if fraction >= 0.0 => MaxTrackSizingFunction::fr(fraction),
            _ => MaxTrackSizingFunction::auto(),
        };
    }
    match classify(len, ctx, false) {
        Resolved::Px(px) => MaxTrackSizingFunction::length(px),
        Resolved::Percent(percent) => MaxTrackSizingFunction::percent(percent),
        Resolved::Auto => MaxTrackSizingFunction::auto(),
    }
}

fn track(min: MinTrackSizingFunction, max: MaxTrackSizingFunction) -> TrackSizingFunction {
    MinMax { min, max }
}

/// 单值轨道：`<length-percentage>` = `minmax(自身, 自身)`，`<flex>` = `minmax(auto, fr)`。
fn single_track(len: &Length, ctx: &LengthCtx) -> TrackSizingFunction {
    if matches!(len, Length::Fr(_)) {
        return track(MinTrackSizingFunction::auto(), max_track(len, ctx));
    }
    match classify(len, ctx, false) {
        Resolved::Px(px) => track(
            MinTrackSizingFunction::length(px),
            MaxTrackSizingFunction::length(px),
        ),
        Resolved::Percent(percent) => track(
            MinTrackSizingFunction::percent(percent),
            MaxTrackSizingFunction::percent(percent),
        ),
        Resolved::Auto => track(MinTrackSizingFunction::auto(), MaxTrackSizingFunction::auto()),
    }
}

fn map_track(size: &TrackSize, ctx: &LengthCtx) -> TrackSizingFunction {
    match size {
        TrackSize::Auto => track(MinTrackSizingFunction::auto(), MaxTrackSizingFunction::auto()),
        TrackSize::MinContent => track(
            MinTrackSizingFunction::min_content(),
            MaxTrackSizingFunction::min_content(),
        ),
        TrackSize::MaxContent => track(
            MinTrackSizingFunction::max_content(),
            MaxTrackSizingFunction::max_content(),
        ),
        TrackSize::Length(len) => single_track(len, ctx),
        TrackSize::MinMax(min, max) => track(min_track(min, ctx), max_track(max, ctx)),
        TrackSize::FitContent(limit) => {
            let max = match classify(limit, ctx, false) {
                Resolved::Px(px) => MaxTrackSizingFunction::fit_content_px(px),
                Resolved::Percent(percent) => MaxTrackSizingFunction::fit_content_percent(percent),
                Resolved::Auto => MaxTrackSizingFunction::auto(),
            };
            track(MinTrackSizingFunction::auto(), max)
        }
        // 嵌套的 `repeat()` 不合法（CSS 禁止），退化为 auto 而不是 panic。
        TrackSize::Repeat(..) => {
            track(MinTrackSizingFunction::auto(), MaxTrackSizingFunction::auto())
        }
    }
}

fn map_repeat_count(count: RepeatCount) -> RepetitionCount {
    match count {
        RepeatCount::Count(n) => RepetitionCount::Count(n),
        RepeatCount::AutoFill => RepetitionCount::AutoFill,
        RepeatCount::AutoFit => RepetitionCount::AutoFit,
    }
}

fn map_tracks<S: CheapCloneStr>(
    tracks: &[TrackSize],
    ctx: &LengthCtx,
) -> Vec<GridTemplateComponent<S>> {
    tracks
        .iter()
        .map(|size| match size {
            TrackSize::Repeat(count, inner) => GridTemplateComponent::Repeat(GridTemplateRepetition {
                count: map_repeat_count(*count),
                tracks: inner.iter().map(|track_size| map_track(track_size, ctx)).collect(),
                line_names: Vec::new(),
            }),
            other => GridTemplateComponent::Single(map_track(other, ctx)),
        })
        .collect()
}

/// 把计算样式翻译成 taffy 样式。
pub(crate) fn map_style(style: &ComputedStyle, ctx: &MapCtx) -> Style {
    let font_size = finite(style.font_size).filter(|size| *size > 0.0).unwrap_or(16.0);
    let length_ctx = ctx.length_ctx(font_size);

    Style {
        display: map_display(style.display),
        position: map_position(style.position),
        box_sizing: match style.box_sizing {
            BoxSizing::ContentBox => TBoxSizing::ContentBox,
            BoxSizing::BorderBox => TBoxSizing::BorderBox,
        },
        inset: Rect {
            left: auto_length(&style.left, &length_ctx),
            right: auto_length(&style.right, &length_ctx),
            top: auto_length(&style.top, &length_ctx),
            bottom: auto_length(&style.bottom, &length_ctx),
        },
        size: Size {
            width: dimension(&style.width, &length_ctx),
            height: dimension(&style.height, &length_ctx),
        },
        min_size: Size {
            width: limit_length(&style.min_width, &length_ctx),
            height: limit_length(&style.min_height, &length_ctx),
        },
        max_size: Size {
            width: limit_length(&style.max_width, &length_ctx),
            height: limit_length(&style.max_height, &length_ctx),
        },
        margin: Rect {
            left: auto_length(&style.margin.left, &length_ctx),
            right: auto_length(&style.margin.right, &length_ctx),
            top: auto_length(&style.margin.top, &length_ctx),
            bottom: auto_length(&style.margin.bottom, &length_ctx),
        },
        padding: Rect {
            left: spacing(&style.padding.left, &length_ctx),
            right: spacing(&style.padding.right, &length_ctx),
            top: spacing(&style.padding.top, &length_ctx),
            bottom: spacing(&style.padding.bottom, &length_ctx),
        },
        border: Rect {
            left: border_px(style.border_width.left, style.border_style.left, ctx),
            right: border_px(style.border_width.right, style.border_style.right, ctx),
            top: border_px(style.border_width.top, style.border_style.top, ctx),
            bottom: border_px(style.border_width.bottom, style.border_style.bottom, ctx),
        },
        align_items: map_align_items(style.align_items),
        justify_items: map_align_items(style.justify_items),
        justify_content: map_justify_content(style.justify_content),
        flex_direction: map_flex_direction(style.flex_direction),
        flex_wrap: map_flex_wrap(style.flex_wrap),
        flex_grow: flex_factor(style.flex_grow),
        flex_shrink: flex_factor(style.flex_shrink),
        flex_basis: dimension(&style.flex_basis, &length_ctx),
        gap: Size {
            width: spacing(&style.column_gap, &length_ctx),
            height: spacing(&style.row_gap, &length_ctx),
        },
        overflow: Point {
            x: map_overflow(style.overflow_x),
            y: map_overflow(style.overflow_y),
        },
        grid_template_columns: map_tracks(&style.grid_columns, &length_ctx),
        grid_template_rows: map_tracks(&style.grid_rows, &length_ctx),
        // 滚动条不占位：滚动内容尺寸由 LayoutNode::scroll_* 给出。
        scrollbar_width: 0.0,
        ..Default::default()
    }
}
