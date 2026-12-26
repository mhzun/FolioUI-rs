//! 计算样式：类型化属性、初始值、继承与长属性解析。
//!
//! 未建模的属性不会被丢弃：它们保留在 [`ComputedStyle::extra`] 里（token 形态），
//! 后续阶段可以随时提升成类型化字段。

use folio_css::{
    function_inner, parse_color, parse_easing, parse_gradient, parse_shadow_list, parse_time,
    parse_transform, split_commas, split_whitespace, strip_ws, to_text, Token,
};
use folio_values::{
    parse_length, Color, ColorValue, Easing, Gradient, Length, LengthCtx, Shadow, Transform,
};
use std::collections::HashMap;

/// 解析长属性时需要的上下文。
#[derive(Debug, Clone, Copy)]
pub struct StyleCtx {
    /// 当前元素字号（`em` 基准）。
    pub font_size: f32,
    /// 父元素字号（`font-size` 自身的 `em` / 百分比基准）。
    pub parent_font_size: f32,
    pub root_font_size: f32,
    pub viewport_width: f32,
    pub viewport_height: f32,
}

impl StyleCtx {
    fn length_ctx(&self, percent_base: Option<f32>) -> LengthCtx {
        LengthCtx::new(
            percent_base,
            self.font_size,
            self.root_font_size,
            self.viewport_width,
            self.viewport_height,
        )
    }
}

// —— 枚举 ——

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Display {
    #[default]
    Block,
    Flex,
    Grid,
    InlineBlock,
    /// `inline-flex`：原子行内盒 + 弹性容器。
    InlineFlex,
    /// `inline-grid`：原子行内盒 + 网格容器。
    InlineGrid,
    /// `inline-table`：原子行内盒 + 表格。
    InlineTable,
    Inline,
    None,
    Contents,
    /// `table` / `inline-table`：表格盒（内部由 `folio-layout` 的表格算法接管）。
    Table,
    /// `table-header-group`（`<thead>`）：排在所有行组之前。
    TableHeaderGroup,
    /// `table-row-group`（`<tbody>`）。
    TableRowGroup,
    /// `table-footer-group`（`<tfoot>`）：排在所有行组之后。
    TableFooterGroup,
    /// `table-row`（`<tr>`）。
    TableRow,
    /// `table-cell`（`<td>` / `<th>`）。
    TableCell,
    /// `table-caption`（`<caption>`）。
    TableCaption,
    /// `table-column`（`<col>`）：不生成盒子，只参与列宽。
    TableColumn,
    /// `table-column-group`（`<colgroup>`）：不生成盒子，只参与列宽。
    TableColumnGroup,
}

impl Display {
    /// 表格内部显示类型（`table` 自身除外）。
    pub fn is_table_internal(self) -> bool {
        matches!(
            self,
            Self::TableHeaderGroup
                | Self::TableRowGroup
                | Self::TableFooterGroup
                | Self::TableRow
                | Self::TableCell
                | Self::TableCaption
                | Self::TableColumn
                | Self::TableColumnGroup
        )
    }

    /// 任意表格显示类型（含 `table` 自身）。
    pub fn is_table(self) -> bool {
        matches!(self, Self::Table | Self::InlineTable) || self.is_table_internal()
    }

    /// 弹性 / 网格容器（`flex` / `grid` / `inline-flex` / `inline-grid`）。
    pub fn is_flex_or_grid(self) -> bool {
        matches!(self, Self::Flex | Self::Grid | Self::InlineFlex | Self::InlineGrid)
    }

    /// 原子行内盒（`inline-block` / `inline-flex` / `inline-grid` / `inline-table`）。
    pub fn is_atomic_inline(self) -> bool {
        matches!(
            self,
            Self::InlineBlock | Self::InlineFlex | Self::InlineGrid | Self::InlineTable
        )
    }

    /// 块化后的显示类型：行内级盒在弹性 / 网格 / 表格容器里按块级处理。
    pub fn blockified(self) -> Self {
        match self {
            Self::Inline => Self::Block,
            Self::InlineBlock => Self::Block,
            Self::InlineFlex => Self::Flex,
            Self::InlineGrid => Self::Grid,
            Self::InlineTable => Self::Table,
            other => other,
        }
    }

    /// 参与行组的显示类型（`thead` / `tbody` / `tfoot`）。
    pub fn is_row_group(self) -> bool {
        matches!(
            self,
            Self::TableHeaderGroup | Self::TableRowGroup | Self::TableFooterGroup
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Position {
    #[default]
    Static,
    Relative,
    Absolute,
    Fixed,
    Sticky,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BoxSizing {
    #[default]
    ContentBox,
    BorderBox,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BorderStyle {
    #[default]
    None,
    Hidden,
    Dotted,
    Dashed,
    Solid,
    Double,
    Groove,
    Ridge,
    Inset,
    Outset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FlexDirection {
    #[default]
    Row,
    RowReverse,
    Column,
    ColumnReverse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FlexWrap {
    #[default]
    NoWrap,
    Wrap,
    WrapReverse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlignItems {
    Start,
    End,
    Center,
    Baseline,
    #[default]
    Stretch,
}

/// `justify-content` / `align-content` 的取值。
///
/// `normal`（CSS 初始值）必须与 `start` 区分：flex 容器里两者等价（都按 `flex-start`），
/// 但 grid 容器里 `normal` 等于 `stretch`——auto 轨道会把剩余空间均分掉，
/// 显式写 `start` 则不会。taffy 对两者也是分开实现的。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum JustifyContent {
    #[default]
    Normal,
    Start,
    End,
    Center,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Overflow {
    #[default]
    Visible,
    Hidden,
    Clip,
    Scroll,
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAlign {
    #[default]
    Start,
    End,
    Left,
    Right,
    Center,
    Justify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WhiteSpace {
    #[default]
    Normal,
    NoWrap,
    Pre,
    PreWrap,
    PreLine,
    BreakSpaces,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WordBreak {
    #[default]
    Normal,
    BreakAll,
    KeepAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextTransform {
    #[default]
    None,
    Uppercase,
    Lowercase,
    Capitalize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextOverflow {
    #[default]
    Clip,
    Ellipsis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DecorationLine {
    #[default]
    None,
    Underline,
    Overline,
    LineThrough,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DecorationStyle {
    #[default]
    Solid,
    Double,
    Dotted,
    Dashed,
    Wavy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackgroundClip {
    #[default]
    BorderBox,
    PaddingBox,
    ContentBox,
    Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackgroundRepeat {
    #[default]
    Repeat,
    NoRepeat,
    RepeatX,
    RepeatY,
    Space,
    Round,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackgroundAttachment {
    #[default]
    Scroll,
    Fixed,
    Local,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum BackgroundSize {
    #[default]
    Auto,
    Cover,
    Contain,
    Explicit(Length, Length),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PointerEvents {
    #[default]
    Auto,
    None,
}

/// `visibility`：继承属性。`hidden` 的盒子仍占位，但自身与后代（除非后代显式 `visible`）不绘制。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Visibility {
    #[default]
    Visible,
    Hidden,
    /// 表格行/列会收起占位；其余元素等同 `hidden`。
    Collapse,
}

impl Visibility {
    /// 该元素自身是否不绘制。
    pub fn hides_paint(self) -> bool {
        matches!(self, Visibility::Hidden | Visibility::Collapse)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScrollbarWidth {
    #[default]
    Auto,
    Thin,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorScheme {
    #[default]
    Normal,
    Light,
    Dark,
    LightDark,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum LineHeight {
    #[default]
    Normal,
    /// 无单位倍数。
    Multiplier(f32),
    Px(f32),
}

/// `repeat()` 的重复次数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatCount {
    /// `repeat(<integer>, …)`。
    Count(u16),
    /// `repeat(auto-fill, …)`。
    AutoFill,
    /// `repeat(auto-fit, …)`。
    AutoFit,
}

/// 网格轨道尺寸。
#[derive(Debug, Clone, PartialEq)]
pub enum TrackSize {
    Length(Length),
    MinMax(Length, Length),
    Auto,
    MinContent,
    MaxContent,
    FitContent(Length),
    /// `repeat(<count> | auto-fill | auto-fit, <track-list>)`。
    ///
    /// 定长重复在解析期就展开；自动重复必须保留到布局期，由布局引擎按容器尺寸算次数。
    Repeat(RepeatCount, Vec<TrackSize>),
}

/// `transition-property`：初始值是 `all`，`none` 表示不过渡。
///
/// 显式列表按逗号对齐；`all` / `none` 用枚举表示，避免与"未声明"（初始值）混淆。
#[derive(Debug, Clone, PartialEq, Default)]
pub enum TransitionProperty {
    #[default]
    All,
    None,
    List(Vec<String>),
}

/// `animation-direction`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnimationDirection {
    #[default]
    Normal,
    Reverse,
    Alternate,
    AlternateReverse,
}

/// `animation-fill-mode`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnimationFillMode {
    #[default]
    None,
    Forwards,
    Backwards,
    Both,
}

/// `animation-play-state`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnimationPlayState {
    #[default]
    Running,
    Paused,
}

// —— 组合结构 ——

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Edges<T> {
    pub top: T,
    pub right: T,
    pub bottom: T,
    pub left: T,
}

impl<T: Clone> Edges<T> {
    pub fn all(value: T) -> Self {
        Self {
            top: value.clone(),
            right: value.clone(),
            bottom: value.clone(),
            left: value,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Corners<T> {
    pub top_left: T,
    pub top_right: T,
    pub bottom_right: T,
    pub bottom_left: T,
}

/// 单个背景图层（多图层按逗号对齐）。
#[derive(Debug, Clone, PartialEq)]
pub struct BackgroundLayer {
    pub image: Option<Gradient>,
    pub position: (Length, Length),
    pub size: BackgroundSize,
    pub repeat: BackgroundRepeat,
    pub clip: BackgroundClip,
    pub attachment: BackgroundAttachment,
}

// —— 计算样式 ——

#[derive(Debug, Clone, PartialEq)]
pub struct ComputedStyle {
    // 盒模型
    pub display: Display,
    pub position: Position,
    pub box_sizing: BoxSizing,
    pub top: Length,
    pub right: Length,
    pub bottom: Length,
    pub left: Length,
    pub width: Length,
    pub height: Length,
    pub min_width: Length,
    pub min_height: Length,
    pub max_width: Length,
    pub max_height: Length,
    pub margin: Edges<Length>,
    pub padding: Edges<Length>,
    pub border_width: Edges<f32>,
    pub border_style: Edges<BorderStyle>,
    pub border_color: Edges<ColorValue>,
    pub border_radius: Corners<Length>,
    // 弹性 / 网格
    pub flex_direction: FlexDirection,
    pub flex_wrap: FlexWrap,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub flex_basis: Length,
    pub align_items: AlignItems,
    pub justify_content: JustifyContent,
    pub justify_items: AlignItems,
    pub row_gap: Length,
    pub column_gap: Length,
    pub grid_columns: Vec<TrackSize>,
    pub grid_rows: Vec<TrackSize>,
    pub overflow_x: Overflow,
    pub overflow_y: Overflow,
    pub z_index: Option<i32>,
    // 文本
    pub color: Color,
    pub font_families: Vec<String>,
    pub font_size: f32,
    pub font_weight: u16,
    pub font_italic: bool,
    pub font_tabular: bool,
    pub line_height: LineHeight,
    pub letter_spacing: f32,
    pub text_align: TextAlign,
    pub white_space: WhiteSpace,
    pub word_break: WordBreak,
    pub text_transform: TextTransform,
    pub text_overflow: TextOverflow,
    pub decoration_line: DecorationLine,
    pub decoration_style: DecorationStyle,
    pub decoration_color: Option<ColorValue>,
    pub text_shadow: Vec<Shadow>,
    // 绘制
    pub background_color: ColorValue,
    pub bg_images: Vec<Option<Gradient>>,
    pub bg_positions: Vec<(Length, Length)>,
    pub bg_sizes: Vec<BackgroundSize>,
    pub bg_repeats: Vec<BackgroundRepeat>,
    pub bg_clips: Vec<BackgroundClip>,
    pub bg_attachments: Vec<BackgroundAttachment>,
    pub box_shadow: Vec<Shadow>,
    pub opacity: f32,
    pub transform: Transform,
    pub clip: Option<[f32; 4]>,
    pub outline_width: f32,
    pub outline_style: BorderStyle,
    pub outline_color: ColorValue,
    pub outline_offset: Length,
    pub fill: ColorValue,
    pub backdrop_blur: Option<f32>,
    pub scrollbar_width: ScrollbarWidth,
    pub scrollbar_color: Option<(Color, Color)>,
    // 交互
    pub cursor: String,
    pub pointer_events: PointerEvents,
    pub visibility: Visibility,
    pub user_select: bool,
    pub color_scheme: ColorScheme,
    // 伪元素内容
    pub content: Option<String>,
    // 过渡与动画（列表型长属性；空列表 = 未声明，由动画层按初始值补齐）
    pub transition_property: TransitionProperty,
    /// `transition-duration`（秒）。
    pub transition_duration: Vec<f32>,
    pub transition_timing_function: Vec<Easing>,
    /// `transition-delay`（秒）。
    pub transition_delay: Vec<f32>,
    pub animation_name: Vec<String>,
    pub animation_duration: Vec<f32>,
    pub animation_timing_function: Vec<Easing>,
    pub animation_delay: Vec<f32>,
    /// `animation-iteration-count`（`infinite` 为 `f32::INFINITY`）。
    pub animation_iteration_count: Vec<f32>,
    pub animation_direction: Vec<AnimationDirection>,
    pub animation_fill_mode: Vec<AnimationFillMode>,
    pub animation_play_state: Vec<AnimationPlayState>,
    // 其他
    /// 计算后的自定义属性（含继承）。
    pub custom: HashMap<String, Vec<Token>>,
    /// 未建模属性的原始声明。
    pub extra: Vec<(String, Vec<Token>)>,
}

impl Default for ComputedStyle {
    fn default() -> Self {
        Self {
            display: Display::Block,
            position: Position::Static,
            box_sizing: BoxSizing::ContentBox,
            top: Length::Auto,
            right: Length::Auto,
            bottom: Length::Auto,
            left: Length::Auto,
            width: Length::Auto,
            height: Length::Auto,
            min_width: Length::Auto,
            min_height: Length::Auto,
            max_width: Length::Auto,
            max_height: Length::Auto,
            margin: Edges::all(Length::Px(0.0)),
            padding: Edges::all(Length::Px(0.0)),
            border_width: Edges::all(0.0),
            border_style: Edges::all(BorderStyle::None),
            border_color: Edges::all(ColorValue::CurrentColor),
            border_radius: Corners {
                top_left: Length::Px(0.0),
                top_right: Length::Px(0.0),
                bottom_right: Length::Px(0.0),
                bottom_left: Length::Px(0.0),
            },
            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::NoWrap,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Length::Auto,
            align_items: AlignItems::Stretch,
            justify_content: JustifyContent::Normal,
            justify_items: AlignItems::Stretch,
            row_gap: Length::Px(0.0),
            column_gap: Length::Px(0.0),
            grid_columns: Vec::new(),
            grid_rows: Vec::new(),
            overflow_x: Overflow::Visible,
            overflow_y: Overflow::Visible,
            z_index: None,
            color: Color::rgb(0, 0, 0),
            font_families: Vec::new(),
            font_size: 16.0,
            font_weight: 400,
            font_italic: false,
            font_tabular: false,
            line_height: LineHeight::Normal,
            letter_spacing: 0.0,
            text_align: TextAlign::Start,
            white_space: WhiteSpace::Normal,
            word_break: WordBreak::Normal,
            text_transform: TextTransform::None,
            text_overflow: TextOverflow::Clip,
            decoration_line: DecorationLine::None,
            decoration_style: DecorationStyle::Solid,
            decoration_color: None,
            text_shadow: Vec::new(),
            background_color: ColorValue::Rgba(Color::TRANSPARENT),
            bg_images: Vec::new(),
            bg_positions: Vec::new(),
            bg_sizes: Vec::new(),
            bg_repeats: Vec::new(),
            bg_clips: Vec::new(),
            bg_attachments: Vec::new(),
            box_shadow: Vec::new(),
            opacity: 1.0,
            transform: Transform::default(),
            clip: None,
            outline_width: 0.0,
            outline_style: BorderStyle::None,
            outline_color: ColorValue::CurrentColor,
            outline_offset: Length::Px(0.0),
            fill: ColorValue::Rgba(Color::rgb(0, 0, 0)),
            backdrop_blur: None,
            scrollbar_width: ScrollbarWidth::Auto,
            scrollbar_color: None,
            cursor: "auto".to_string(),
            pointer_events: PointerEvents::Auto,
            visibility: Visibility::Visible,
            user_select: true,
            color_scheme: ColorScheme::Normal,
            content: None,
            transition_property: TransitionProperty::All,
            transition_duration: Vec::new(),
            transition_timing_function: Vec::new(),
            transition_delay: Vec::new(),
            animation_name: Vec::new(),
            animation_duration: Vec::new(),
            animation_timing_function: Vec::new(),
            animation_delay: Vec::new(),
            animation_iteration_count: Vec::new(),
            animation_direction: Vec::new(),
            animation_fill_mode: Vec::new(),
            animation_play_state: Vec::new(),
            custom: HashMap::new(),
            extra: Vec::new(),
        }
    }
}

/// 可继承的长属性。
pub const INHERITED: &[&str] = &[
    "color",
    "font-family",
    "font-size",
    "font-weight",
    "font-style",
    "font-variant-numeric",
    "line-height",
    "letter-spacing",
    "text-align",
    "text-transform",
    "white-space",
    "word-break",
    "text-shadow",
    "cursor",
    "color-scheme",
    "fill",
    "visibility",
];

pub fn is_inherited(property: &str) -> bool {
    INHERITED.contains(&property)
}

impl ComputedStyle {
    /// 以父样式为起点：继承属性取父值，其余取初始值。
    pub fn from_parent(parent: Option<&ComputedStyle>) -> Self {
        let mut style = Self::default();
        if let Some(parent) = parent {
            for property in INHERITED {
                style.copy_field(property, parent);
            }
            style.custom = parent.custom.clone();
        }
        style
    }

    /// 把 `src` 中该属性的值复制过来（未建模属性忽略）。
    pub fn copy_field(&mut self, property: &str, src: &ComputedStyle) {
        match property {
            "display" => self.display = src.display,
            "position" => self.position = src.position,
            "box-sizing" => self.box_sizing = src.box_sizing,
            "top" => self.top = src.top.clone(),
            "right" => self.right = src.right.clone(),
            "bottom" => self.bottom = src.bottom.clone(),
            "left" => self.left = src.left.clone(),
            "width" => self.width = src.width.clone(),
            "height" => self.height = src.height.clone(),
            "min-width" => self.min_width = src.min_width.clone(),
            "min-height" => self.min_height = src.min_height.clone(),
            "max-width" => self.max_width = src.max_width.clone(),
            "max-height" => self.max_height = src.max_height.clone(),
            "margin-top" => self.margin.top = src.margin.top.clone(),
            "margin-right" => self.margin.right = src.margin.right.clone(),
            "margin-bottom" => self.margin.bottom = src.margin.bottom.clone(),
            "margin-left" => self.margin.left = src.margin.left.clone(),
            "padding-top" => self.padding.top = src.padding.top.clone(),
            "padding-right" => self.padding.right = src.padding.right.clone(),
            "padding-bottom" => self.padding.bottom = src.padding.bottom.clone(),
            "padding-left" => self.padding.left = src.padding.left.clone(),
            "border-top-width" => self.border_width.top = src.border_width.top,
            "border-right-width" => self.border_width.right = src.border_width.right,
            "border-bottom-width" => self.border_width.bottom = src.border_width.bottom,
            "border-left-width" => self.border_width.left = src.border_width.left,
            "border-top-style" => self.border_style.top = src.border_style.top,
            "border-right-style" => self.border_style.right = src.border_style.right,
            "border-bottom-style" => self.border_style.bottom = src.border_style.bottom,
            "border-left-style" => self.border_style.left = src.border_style.left,
            "border-top-color" => self.border_color.top = src.border_color.top,
            "border-right-color" => self.border_color.right = src.border_color.right,
            "border-bottom-color" => self.border_color.bottom = src.border_color.bottom,
            "border-left-color" => self.border_color.left = src.border_color.left,
            "border-top-left-radius" => self.border_radius.top_left = src.border_radius.top_left.clone(),
            "border-top-right-radius" => {
                self.border_radius.top_right = src.border_radius.top_right.clone()
            }
            "border-bottom-right-radius" => {
                self.border_radius.bottom_right = src.border_radius.bottom_right.clone()
            }
            "border-bottom-left-radius" => {
                self.border_radius.bottom_left = src.border_radius.bottom_left.clone()
            }
            "flex-direction" => self.flex_direction = src.flex_direction,
            "flex-wrap" => self.flex_wrap = src.flex_wrap,
            "flex-grow" => self.flex_grow = src.flex_grow,
            "flex-shrink" => self.flex_shrink = src.flex_shrink,
            "flex-basis" => self.flex_basis = src.flex_basis.clone(),
            "align-items" => self.align_items = src.align_items,
            "justify-content" => self.justify_content = src.justify_content,
            "justify-items" => self.justify_items = src.justify_items,
            "row-gap" => self.row_gap = src.row_gap.clone(),
            "column-gap" => self.column_gap = src.column_gap.clone(),
            "grid-template-columns" => self.grid_columns = src.grid_columns.clone(),
            "grid-template-rows" => self.grid_rows = src.grid_rows.clone(),
            "overflow-x" => self.overflow_x = src.overflow_x,
            "overflow-y" => self.overflow_y = src.overflow_y,
            "z-index" => self.z_index = src.z_index,
            "color" => self.color = src.color,
            "font-family" => self.font_families = src.font_families.clone(),
            "font-size" => self.font_size = src.font_size,
            "font-weight" => self.font_weight = src.font_weight,
            "font-style" => self.font_italic = src.font_italic,
            "font-variant-numeric" => self.font_tabular = src.font_tabular,
            "line-height" => self.line_height = src.line_height,
            "letter-spacing" => self.letter_spacing = src.letter_spacing,
            "text-align" => self.text_align = src.text_align,
            "white-space" => self.white_space = src.white_space,
            "word-break" => self.word_break = src.word_break,
            "text-transform" => self.text_transform = src.text_transform,
            "text-overflow" => self.text_overflow = src.text_overflow,
            "text-decoration-line" => self.decoration_line = src.decoration_line,
            "text-decoration-style" => self.decoration_style = src.decoration_style,
            "text-decoration-color" => self.decoration_color = src.decoration_color,
            "text-shadow" => self.text_shadow = src.text_shadow.clone(),
            "background-color" => self.background_color = src.background_color,
            "background-image" => self.bg_images = src.bg_images.clone(),
            "background-position" => self.bg_positions = src.bg_positions.clone(),
            "background-size" => self.bg_sizes = src.bg_sizes.clone(),
            "background-repeat" => self.bg_repeats = src.bg_repeats.clone(),
            "background-clip" => self.bg_clips = src.bg_clips.clone(),
            "background-attachment" => self.bg_attachments = src.bg_attachments.clone(),
            "box-shadow" => self.box_shadow = src.box_shadow.clone(),
            "opacity" => self.opacity = src.opacity,
            "transform" => self.transform = src.transform.clone(),
            "clip" => self.clip = src.clip,
            "outline-width" => self.outline_width = src.outline_width,
            "outline-style" => self.outline_style = src.outline_style,
            "outline-color" => self.outline_color = src.outline_color,
            "outline-offset" => self.outline_offset = src.outline_offset.clone(),
            "fill" => self.fill = src.fill,
            "backdrop-filter" => self.backdrop_blur = src.backdrop_blur,
            "scrollbar-width" => self.scrollbar_width = src.scrollbar_width,
            "scrollbar-color" => self.scrollbar_color = src.scrollbar_color,
            "cursor" => self.cursor = src.cursor.clone(),
            "pointer-events" => self.pointer_events = src.pointer_events,
            "visibility" => self.visibility = src.visibility,
            "user-select" => self.user_select = src.user_select,
            "color-scheme" => self.color_scheme = src.color_scheme,
            "content" => self.content = src.content.clone(),
            "transition-property" => self.transition_property = src.transition_property.clone(),
            "transition-duration" => self.transition_duration = src.transition_duration.clone(),
            "transition-timing-function" => {
                self.transition_timing_function = src.transition_timing_function.clone()
            }
            "transition-delay" => self.transition_delay = src.transition_delay.clone(),
            "animation-name" => self.animation_name = src.animation_name.clone(),
            "animation-duration" => self.animation_duration = src.animation_duration.clone(),
            "animation-timing-function" => {
                self.animation_timing_function = src.animation_timing_function.clone()
            }
            "animation-delay" => self.animation_delay = src.animation_delay.clone(),
            "animation-iteration-count" => {
                self.animation_iteration_count = src.animation_iteration_count.clone()
            }
            "animation-direction" => self.animation_direction = src.animation_direction.clone(),
            "animation-fill-mode" => self.animation_fill_mode = src.animation_fill_mode.clone(),
            "animation-play-state" => self.animation_play_state = src.animation_play_state.clone(),
            _ => {}
        }
    }

    /// 恢复该属性的初始值。
    pub fn reset_field(&mut self, property: &str) {
        let initial = Self::default();
        self.copy_field(property, &initial);
    }

    /// 按 CSS 规则把各长属性的图层列表对齐成背景图层。
    ///
    /// 列表比 `background-image` 短时按 CSS 规定**循环重复**，而不是退回初始值：
    /// `background-repeat: no-repeat` 只写一个值时，所有图层都是 `no-repeat`。
    pub fn background_layers(&self) -> Vec<BackgroundLayer> {
        let count = self
            .bg_images
            .len()
            .max(self.bg_positions.len())
            .max(self.bg_sizes.len())
            .max(self.bg_repeats.len())
            .max(self.bg_clips.len())
            .max(self.bg_attachments.len());
        // 图层列表非空时按下标取模（循环），为空时退回初始值。
        let pick_position = |i: usize| -> Option<(Length, Length)> {
            (!self.bg_positions.is_empty()).then(|| self.bg_positions[i % self.bg_positions.len()].clone())
        };
        let pick_size = |i: usize| -> Option<BackgroundSize> {
            (!self.bg_sizes.is_empty()).then(|| self.bg_sizes[i % self.bg_sizes.len()].clone())
        };
        let pick_repeat = |i: usize| -> Option<BackgroundRepeat> {
            (!self.bg_repeats.is_empty()).then(|| self.bg_repeats[i % self.bg_repeats.len()])
        };
        let pick_clip = |i: usize| -> Option<BackgroundClip> {
            (!self.bg_clips.is_empty()).then(|| self.bg_clips[i % self.bg_clips.len()])
        };
        let pick_attachment = |i: usize| -> Option<BackgroundAttachment> {
            (!self.bg_attachments.is_empty())
                .then(|| self.bg_attachments[i % self.bg_attachments.len()])
        };
        (0..count)
            .map(|i| BackgroundLayer {
                image: self.bg_images.get(i).cloned().flatten(),
                position: pick_position(i).unwrap_or((Length::Percent(0.0), Length::Percent(0.0))),
                size: pick_size(i).unwrap_or_default(),
                repeat: pick_repeat(i).unwrap_or_default(),
                clip: pick_clip(i).unwrap_or_default(),
                attachment: pick_attachment(i).unwrap_or_default(),
            })
            .collect()
    }

    /// 应用一条长属性声明；属性未建模时返回 `false`（由调用方存入 `extra`）。
    pub fn apply_longhand(&mut self, property: &str, tokens: &[Token], ctx: &StyleCtx) -> bool {
        let tokens = strip_ws(tokens);
        match property {
            "display" => self.display = parse_display(tokens).unwrap_or(self.display),
            "position" => self.position = parse_position(tokens).unwrap_or(self.position),
            "box-sizing" => self.box_sizing = parse_box_sizing(tokens).unwrap_or(self.box_sizing),
            "top" => set_len(&mut self.top, tokens),
            "right" => set_len(&mut self.right, tokens),
            "bottom" => set_len(&mut self.bottom, tokens),
            "left" => set_len(&mut self.left, tokens),
            "width" => set_len(&mut self.width, tokens),
            "height" => set_len(&mut self.height, tokens),
            "min-width" => set_len(&mut self.min_width, tokens),
            "min-height" => set_len(&mut self.min_height, tokens),
            "max-width" => set_len(&mut self.max_width, tokens),
            "max-height" => set_len(&mut self.max_height, tokens),
            "margin-top" => set_len(&mut self.margin.top, tokens),
            "margin-right" => set_len(&mut self.margin.right, tokens),
            "margin-bottom" => set_len(&mut self.margin.bottom, tokens),
            "margin-left" => set_len(&mut self.margin.left, tokens),
            "padding-top" => set_len(&mut self.padding.top, tokens),
            "padding-right" => set_len(&mut self.padding.right, tokens),
            "padding-bottom" => set_len(&mut self.padding.bottom, tokens),
            "padding-left" => set_len(&mut self.padding.left, tokens),
            "border-top-width" => set_px(&mut self.border_width.top, tokens, ctx),
            "border-right-width" => set_px(&mut self.border_width.right, tokens, ctx),
            "border-bottom-width" => set_px(&mut self.border_width.bottom, tokens, ctx),
            "border-left-width" => set_px(&mut self.border_width.left, tokens, ctx),
            "border-top-style" => {
                self.border_style.top = parse_border_style(tokens).unwrap_or(self.border_style.top)
            }
            "border-right-style" => {
                self.border_style.right =
                    parse_border_style(tokens).unwrap_or(self.border_style.right)
            }
            "border-bottom-style" => {
                self.border_style.bottom =
                    parse_border_style(tokens).unwrap_or(self.border_style.bottom)
            }
            "border-left-style" => {
                self.border_style.left =
                    parse_border_style(tokens).unwrap_or(self.border_style.left)
            }
            "border-top-color" => set_color(&mut self.border_color.top, tokens),
            "border-right-color" => set_color(&mut self.border_color.right, tokens),
            "border-bottom-color" => set_color(&mut self.border_color.bottom, tokens),
            "border-left-color" => set_color(&mut self.border_color.left, tokens),
            "border-top-left-radius" => set_len(&mut self.border_radius.top_left, tokens),
            "border-top-right-radius" => set_len(&mut self.border_radius.top_right, tokens),
            "border-bottom-right-radius" => set_len(&mut self.border_radius.bottom_right, tokens),
            "border-bottom-left-radius" => set_len(&mut self.border_radius.bottom_left, tokens),
            "flex-direction" => {
                self.flex_direction = parse_flex_direction(tokens).unwrap_or(self.flex_direction)
            }
            "flex-wrap" => self.flex_wrap = parse_flex_wrap(tokens).unwrap_or(self.flex_wrap),
            "flex-grow" => {
                if let Some(v) = number(tokens) {
                    self.flex_grow = v.max(0.0);
                }
            }
            "flex-shrink" => {
                if let Some(v) = number(tokens) {
                    self.flex_shrink = v.max(0.0);
                }
            }
            "flex-basis" => set_len(&mut self.flex_basis, tokens),
            "align-items" => {
                self.align_items = parse_align_items(tokens).unwrap_or(self.align_items)
            }
            "justify-content" => {
                self.justify_content =
                    parse_justify_content(tokens).unwrap_or(self.justify_content)
            }
            "justify-items" => {
                self.justify_items = parse_align_items(tokens).unwrap_or(self.justify_items)
            }
            "row-gap" => set_len(&mut self.row_gap, tokens),
            "column-gap" => set_len(&mut self.column_gap, tokens),
            "grid-template-columns" => self.grid_columns = parse_tracks(tokens),
            "grid-template-rows" => self.grid_rows = parse_tracks(tokens),
            "overflow-x" => self.overflow_x = parse_overflow(tokens).unwrap_or(self.overflow_x),
            "overflow-y" => self.overflow_y = parse_overflow(tokens).unwrap_or(self.overflow_y),
            "z-index" => {
                self.z_index = if keyword_eq(tokens, "auto") {
                    None
                } else {
                    number(tokens).map(|v| v.round() as i32)
                }
            }
            "color" => {
                if let Some(value) = parse_color(tokens) {
                    self.color = value.resolve(self.color);
                }
            }
            "font-family" => {
                let families = parse_font_families(tokens);
                if !families.is_empty() {
                    self.font_families = families;
                }
            }
            "font-size" => {
                if let Some(size) = parse_font_size(tokens, ctx) {
                    self.font_size = size;
                }
            }
            "font-weight" => {
                if let Some(weight) = parse_font_weight(tokens) {
                    self.font_weight = weight;
                }
            }
            "font-style" => {
                if let Some(italic) = parse_font_style(tokens) {
                    self.font_italic = italic;
                }
            }
            "font-variant-numeric" | "font-variant" => {
                if let Some(text) = single_ident(tokens) {
                    self.font_tabular = text.split_whitespace().any(|w| w == "tabular-nums");
                }
            }
            "line-height" => {
                if let Some(value) = parse_line_height(tokens, ctx) {
                    self.line_height = value;
                }
            }
            "letter-spacing" => {
                if let Some(px) = px_of(tokens, ctx) {
                    self.letter_spacing = px;
                } else if keyword_eq(tokens, "normal") {
                    self.letter_spacing = 0.0;
                }
            }
            "text-align" => self.text_align = parse_text_align(tokens).unwrap_or(self.text_align),
            "white-space" => {
                self.white_space = parse_white_space(tokens).unwrap_or(self.white_space)
            }
            "word-break" => self.word_break = parse_word_break(tokens).unwrap_or(self.word_break),
            "text-transform" => {
                self.text_transform = parse_text_transform(tokens).unwrap_or(self.text_transform)
            }
            "text-overflow" => {
                self.text_overflow = parse_text_overflow(tokens).unwrap_or(self.text_overflow)
            }
            "text-decoration-line" => {
                self.decoration_line = parse_decoration_line(tokens).unwrap_or(self.decoration_line)
            }
            "text-decoration-style" => {
                self.decoration_style =
                    parse_decoration_style(tokens).unwrap_or(self.decoration_style)
            }
            "text-decoration-color" => {
                if let Some(value) = parse_color(tokens) {
                    self.decoration_color = Some(value);
                }
            }
            "text-shadow" => {
                if let Some(list) = parse_shadow_list(tokens) {
                    self.text_shadow = list;
                }
            }
            "background-color" => set_color(&mut self.background_color, tokens),
            "background-image" => {
                // 保留 `none` 占位，保证多图层按逗号对齐
                self.bg_images = split_commas(tokens)
                    .into_iter()
                    .map(|part| parse_gradient(strip_ws(part)))
                    .collect()
            }
            "background-position" => {
                self.bg_positions = parse_layers(tokens, parse_background_position);
            }
            "background-size" => self.bg_sizes = parse_layers(tokens, parse_background_size),
            "background-repeat" => self.bg_repeats = parse_layers(tokens, parse_background_repeat),
            "background-clip" => self.bg_clips = parse_layers(tokens, parse_background_clip),
            "background-attachment" => {
                self.bg_attachments = parse_layers(tokens, parse_background_attachment)
            }
            "box-shadow" => {
                if let Some(list) = parse_shadow_list(tokens) {
                    self.box_shadow = list;
                }
            }
            "opacity" => {
                if let Some(v) = number(tokens) {
                    self.opacity = v.clamp(0.0, 1.0);
                } else if let Some(Token::Percentage(p)) = tokens.first() {
                    self.opacity = (p / 100.0).clamp(0.0, 1.0);
                }
            }
            "transform" => {
                if let Some(value) = parse_transform(tokens) {
                    self.transform = value;
                }
            }
            "clip" => self.clip = parse_clip(tokens),
            "outline-width" => set_px(&mut self.outline_width, tokens, ctx),
            "outline-style" => {
                self.outline_style = parse_border_style(tokens).unwrap_or(self.outline_style)
            }
            "outline-color" => set_color(&mut self.outline_color, tokens),
            "outline-offset" => set_len(&mut self.outline_offset, tokens),
            "fill" => set_color(&mut self.fill, tokens),
            "backdrop-filter" | "-webkit-backdrop-filter" => {
                self.backdrop_blur = parse_backdrop_blur(tokens, ctx)
            }
            "scrollbar-width" => {
                self.scrollbar_width = parse_scrollbar_width(tokens).unwrap_or(self.scrollbar_width)
            }
            "scrollbar-color" => {
                if let Some(pair) = parse_scrollbar_color(tokens) {
                    self.scrollbar_color = Some(pair);
                }
            }
            "cursor" => {
                if let Some(text) = single_ident(tokens) {
                    self.cursor = text.to_string();
                }
            }
            "pointer-events" => {
                self.pointer_events = if keyword_eq(tokens, "none") {
                    PointerEvents::None
                } else {
                    PointerEvents::Auto
                }
            }
            "visibility" => {
                self.visibility = if keyword_eq(tokens, "hidden") {
                    Visibility::Hidden
                } else if keyword_eq(tokens, "collapse") {
                    Visibility::Collapse
                } else {
                    Visibility::Visible
                }
            }
            "user-select" => {
                if let Some(text) = single_ident(tokens) {
                    self.user_select = !text.eq_ignore_ascii_case("none");
                }
            }
            "color-scheme" => {
                self.color_scheme = parse_color_scheme(tokens).unwrap_or(self.color_scheme)
            }
            "content" => self.content = parse_content(tokens),
            "transition-property" => {
                if let Some(value) = parse_transition_property(tokens) {
                    self.transition_property = value;
                }
            }
            "transition-duration" => set_list(&mut self.transition_duration, tokens, parse_time),
            "transition-timing-function" => {
                set_list(&mut self.transition_timing_function, tokens, parse_easing)
            }
            "transition-delay" => set_list(&mut self.transition_delay, tokens, parse_time),
            "animation-name" => set_list(&mut self.animation_name, tokens, |part| {
                single_ident(part).map(|name| name.to_ascii_lowercase())
            }),
            "animation-duration" => set_list(&mut self.animation_duration, tokens, parse_time),
            "animation-timing-function" => {
                set_list(&mut self.animation_timing_function, tokens, parse_easing)
            }
            "animation-delay" => set_list(&mut self.animation_delay, tokens, parse_time),
            "animation-iteration-count" => set_list(
                &mut self.animation_iteration_count,
                tokens,
                parse_iteration_count,
            ),
            "animation-direction" => {
                set_list(&mut self.animation_direction, tokens, parse_direction)
            }
            "animation-fill-mode" => {
                set_list(&mut self.animation_fill_mode, tokens, parse_fill_mode)
            }
            "animation-play-state" => {
                set_list(&mut self.animation_play_state, tokens, parse_play_state)
            }
            _ => return false,
        }
        true
    }
}

// —— 解析辅助 ——

fn single_ident(tokens: &[Token]) -> Option<&str> {
    match tokens {
        [Token::Ident(name)] => Some(name.as_str()),
        _ => None,
    }
}

fn keyword_eq(tokens: &[Token], name: &str) -> bool {
    single_ident(tokens).is_some_and(|k| k.eq_ignore_ascii_case(name))
}

fn number(tokens: &[Token]) -> Option<f32> {
    match tokens {
        [Token::Number(v)] => Some(*v),
        _ => None,
    }
}

fn set_len(slot: &mut Length, tokens: &[Token]) {
    if let Some(value) = parse_length(&to_text(tokens)) {
        *slot = value;
    }
}

fn set_px(slot: &mut f32, tokens: &[Token], ctx: &StyleCtx) {
    if let Some(px) = px_of(tokens, ctx) {
        *slot = px.max(0.0);
    }
}

fn set_color(slot: &mut ColorValue, tokens: &[Token]) {
    if let Some(value) = parse_color(tokens) {
        *slot = value;
    }
}

/// 解析成 px；百分比无基准时返回 `None`。
fn px_of(tokens: &[Token], ctx: &StyleCtx) -> Option<f32> {
    parse_length(&to_text(tokens))?.resolve(&ctx.length_ctx(None))
}

fn parse_display(tokens: &[Token]) -> Option<Display> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "block" | "flow-root" => Display::Block,
        "flex" => Display::Flex,
        "inline-flex" => Display::InlineFlex,
        "grid" => Display::Grid,
        "inline-grid" => Display::InlineGrid,
        "inline-block" => Display::InlineBlock,
        "inline" => Display::Inline,
        "none" => Display::None,
        "contents" => Display::Contents,
        "table" => Display::Table,
        "inline-table" => Display::InlineTable,
        "table-header-group" => Display::TableHeaderGroup,
        "table-row-group" => Display::TableRowGroup,
        "table-footer-group" => Display::TableFooterGroup,
        "table-row" => Display::TableRow,
        "table-cell" => Display::TableCell,
        "table-caption" => Display::TableCaption,
        "table-column" => Display::TableColumn,
        "table-column-group" => Display::TableColumnGroup,
        _ => return None,
    })
}

fn parse_position(tokens: &[Token]) -> Option<Position> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "static" => Position::Static,
        "relative" => Position::Relative,
        "absolute" => Position::Absolute,
        "fixed" => Position::Fixed,
        "sticky" => Position::Sticky,
        _ => return None,
    })
}

fn parse_box_sizing(tokens: &[Token]) -> Option<BoxSizing> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "content-box" => BoxSizing::ContentBox,
        "border-box" => BoxSizing::BorderBox,
        _ => return None,
    })
}

fn parse_border_style(tokens: &[Token]) -> Option<BorderStyle> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "none" => BorderStyle::None,
        "hidden" => BorderStyle::Hidden,
        "dotted" => BorderStyle::Dotted,
        "dashed" => BorderStyle::Dashed,
        "solid" => BorderStyle::Solid,
        "double" => BorderStyle::Double,
        "groove" => BorderStyle::Groove,
        "ridge" => BorderStyle::Ridge,
        "inset" => BorderStyle::Inset,
        "outset" => BorderStyle::Outset,
        _ => return None,
    })
}

fn parse_flex_direction(tokens: &[Token]) -> Option<FlexDirection> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "row" => FlexDirection::Row,
        "row-reverse" => FlexDirection::RowReverse,
        "column" => FlexDirection::Column,
        "column-reverse" => FlexDirection::ColumnReverse,
        _ => return None,
    })
}

fn parse_flex_wrap(tokens: &[Token]) -> Option<FlexWrap> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "nowrap" => FlexWrap::NoWrap,
        "wrap" => FlexWrap::Wrap,
        "wrap-reverse" => FlexWrap::WrapReverse,
        _ => return None,
    })
}

fn parse_align_items(tokens: &[Token]) -> Option<AlignItems> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "flex-start" | "start" | "normal" => AlignItems::Start,
        "flex-end" | "end" => AlignItems::End,
        "center" => AlignItems::Center,
        "baseline" | "first baseline" => AlignItems::Baseline,
        "stretch" => AlignItems::Stretch,
        _ => return None,
    })
}

fn parse_justify_content(tokens: &[Token]) -> Option<JustifyContent> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "normal" => JustifyContent::Normal,
        "flex-start" | "start" => JustifyContent::Start,
        "flex-end" | "end" => JustifyContent::End,
        "center" => JustifyContent::Center,
        "space-between" => JustifyContent::SpaceBetween,
        "space-around" => JustifyContent::SpaceAround,
        "space-evenly" => JustifyContent::SpaceEvenly,
        _ => return None,
    })
}

fn parse_overflow(tokens: &[Token]) -> Option<Overflow> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "visible" => Overflow::Visible,
        "hidden" => Overflow::Hidden,
        "clip" => Overflow::Clip,
        "scroll" => Overflow::Scroll,
        "auto" => Overflow::Auto,
        _ => return None,
    })
}

fn parse_text_align(tokens: &[Token]) -> Option<TextAlign> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "start" => TextAlign::Start,
        "end" => TextAlign::End,
        "left" => TextAlign::Left,
        "right" => TextAlign::Right,
        "center" => TextAlign::Center,
        "justify" => TextAlign::Justify,
        _ => return None,
    })
}

fn parse_white_space(tokens: &[Token]) -> Option<WhiteSpace> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "normal" => WhiteSpace::Normal,
        "nowrap" => WhiteSpace::NoWrap,
        "pre" => WhiteSpace::Pre,
        "pre-wrap" => WhiteSpace::PreWrap,
        "pre-line" => WhiteSpace::PreLine,
        "break-spaces" => WhiteSpace::BreakSpaces,
        _ => return None,
    })
}

fn parse_word_break(tokens: &[Token]) -> Option<WordBreak> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "normal" => WordBreak::Normal,
        "break-all" => WordBreak::BreakAll,
        "keep-all" => WordBreak::KeepAll,
        _ => return None,
    })
}

fn parse_text_transform(tokens: &[Token]) -> Option<TextTransform> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "none" => TextTransform::None,
        "uppercase" => TextTransform::Uppercase,
        "lowercase" => TextTransform::Lowercase,
        "capitalize" => TextTransform::Capitalize,
        _ => return None,
    })
}

fn parse_text_overflow(tokens: &[Token]) -> Option<TextOverflow> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "clip" => TextOverflow::Clip,
        "ellipsis" => TextOverflow::Ellipsis,
        _ => return None,
    })
}

fn parse_decoration_line(tokens: &[Token]) -> Option<DecorationLine> {
    let text = to_text(tokens).to_ascii_lowercase();
    Some(match text.as_str() {
        "none" => DecorationLine::None,
        "underline" => DecorationLine::Underline,
        "overline" => DecorationLine::Overline,
        "line-through" => DecorationLine::LineThrough,
        _ => return None,
    })
}

fn parse_decoration_style(tokens: &[Token]) -> Option<DecorationStyle> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "solid" => DecorationStyle::Solid,
        "double" => DecorationStyle::Double,
        "dotted" => DecorationStyle::Dotted,
        "dashed" => DecorationStyle::Dashed,
        "wavy" => DecorationStyle::Wavy,
        _ => return None,
    })
}

fn parse_font_families(tokens: &[Token]) -> Vec<String> {
    split_commas(tokens)
        .into_iter()
        .filter_map(|part| {
            let text = to_text(strip_ws(part));
            let trimmed = text.trim();
            let unquoted = trimmed
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| trimmed.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
                .unwrap_or(trimmed);
            if unquoted.is_empty() {
                None
            } else {
                Some(unquoted.to_string())
            }
        })
        .collect()
}

fn parse_font_size(tokens: &[Token], ctx: &StyleCtx) -> Option<f32> {
    if let Some(name) = single_ident(tokens) {
        return match name.to_ascii_lowercase().as_str() {
            "xx-small" => Some(9.0),
            "x-small" => Some(10.0),
            "small" => Some(13.0),
            "medium" => Some(16.0),
            "large" => Some(18.0),
            "x-large" => Some(24.0),
            "xx-large" => Some(32.0),
            _ => None,
        };
    }
    let length = parse_length(&to_text(tokens))?;
    // font-size 的 em / 百分比基准是父元素字号
    let base = LengthCtx::new(
        Some(ctx.parent_font_size),
        ctx.parent_font_size,
        ctx.root_font_size,
        ctx.viewport_width,
        ctx.viewport_height,
    );
    length.resolve(&base).map(|v| v.max(0.0))
}

fn parse_font_weight(tokens: &[Token]) -> Option<u16> {
    if let Some(v) = number(tokens) {
        return Some(v.clamp(1.0, 1000.0) as u16);
    }
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "normal" => 400,
        "bold" => 700,
        _ => return None,
    })
}

fn parse_font_style(tokens: &[Token]) -> Option<bool> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "italic" | "oblique" => true,
        "normal" => false,
        _ => return None,
    })
}

fn parse_line_height(tokens: &[Token], ctx: &StyleCtx) -> Option<LineHeight> {
    if keyword_eq(tokens, "normal") {
        return Some(LineHeight::Normal);
    }
    if let Some(v) = number(tokens) {
        return Some(LineHeight::Multiplier(v.max(0.0)));
    }
    if let [Token::Percentage(p)] = tokens {
        return Some(LineHeight::Px(ctx.font_size * p / 100.0));
    }
    px_of(tokens, ctx).map(|px| LineHeight::Px(px.max(0.0)))
}

fn parse_layers<T>(tokens: &[Token], parse: impl Fn(&[Token]) -> Option<T>) -> Vec<T> {
    split_commas(tokens)
        .into_iter()
        .filter_map(|part| parse(strip_ws(part)))
        .collect()
}

fn parse_background_position(tokens: &[Token]) -> Option<(Length, Length)> {
    let parts = split_whitespace(tokens);
    let resolve = |tokens: &[Token]| -> Option<Length> {
        if let Some(name) = single_ident(tokens) {
            return match name.to_ascii_lowercase().as_str() {
                "left" | "top" => Some(Length::Percent(0.0)),
                "right" | "bottom" => Some(Length::Percent(100.0)),
                "center" => Some(Length::Percent(50.0)),
                _ => None,
            };
        }
        parse_length(&to_text(tokens))
    };
    match parts.len() {
        1 => {
            let x = resolve(parts[0])?;
            Some((x, Length::Percent(50.0)))
        }
        2 => Some((resolve(parts[0])?, resolve(parts[1])?)),
        _ => None,
    }
}

fn parse_background_size(tokens: &[Token]) -> Option<BackgroundSize> {
    if let Some(name) = single_ident(tokens) {
        return match name.to_ascii_lowercase().as_str() {
            "auto" => Some(BackgroundSize::Auto),
            "cover" => Some(BackgroundSize::Cover),
            "contain" => Some(BackgroundSize::Contain),
            _ => None,
        };
    }
    let parts = split_whitespace(tokens);
    match parts.len() {
        1 => Some(BackgroundSize::Explicit(
            parse_length(&to_text(parts[0]))?,
            Length::Auto,
        )),
        2 => Some(BackgroundSize::Explicit(
            parse_length(&to_text(parts[0]))?,
            parse_length(&to_text(parts[1]))?,
        )),
        _ => None,
    }
}

fn parse_background_repeat(tokens: &[Token]) -> Option<BackgroundRepeat> {
    Some(match to_text(tokens).to_ascii_lowercase().as_str() {
        "repeat" => BackgroundRepeat::Repeat,
        "no-repeat" => BackgroundRepeat::NoRepeat,
        "repeat-x" => BackgroundRepeat::RepeatX,
        "repeat-y" => BackgroundRepeat::RepeatY,
        "space" => BackgroundRepeat::Space,
        "round" => BackgroundRepeat::Round,
        _ => return None,
    })
}

fn parse_background_clip(tokens: &[Token]) -> Option<BackgroundClip> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "border-box" => BackgroundClip::BorderBox,
        "padding-box" => BackgroundClip::PaddingBox,
        "content-box" => BackgroundClip::ContentBox,
        "text" => BackgroundClip::Text,
        _ => return None,
    })
}

fn parse_background_attachment(tokens: &[Token]) -> Option<BackgroundAttachment> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "scroll" => BackgroundAttachment::Scroll,
        "fixed" => BackgroundAttachment::Fixed,
        "local" => BackgroundAttachment::Local,
        _ => return None,
    })
}

/// `clip: rect(top, right, bottom, left)`；`auto` 得到 `None`。
fn parse_clip(tokens: &[Token]) -> Option<[f32; 4]> {
    if keyword_eq(tokens, "auto") {
        return Some([0.0; 4]);
    }
    let (inner, _) = function_inner(tokens, 0)?;
    let values: Vec<f32> = split_commas(inner)
        .into_iter()
        .filter_map(|part| {
            let part = strip_ws(part);
            if keyword_eq(part, "auto") {
                return Some(0.0);
            }
            match part {
                [Token::Number(v)] => Some(*v),
                [Token::Dimension(v, unit)] if unit.eq_ignore_ascii_case("px") => Some(*v),
                _ => None,
            }
        })
        .collect();
    if values.len() == 4 {
        Some([values[0], values[1], values[2], values[3]])
    } else {
        None
    }
}

fn parse_backdrop_blur(tokens: &[Token], ctx: &StyleCtx) -> Option<f32> {
    if keyword_eq(tokens, "none") {
        return Some(0.0);
    }
    let Some(Token::Function(name)) = tokens.first() else {
        return None;
    };
    if !name.eq_ignore_ascii_case("blur") {
        return None;
    }
    let (inner, _) = function_inner(tokens, 0)?;
    px_of(strip_ws(inner), ctx)
}

fn parse_scrollbar_width(tokens: &[Token]) -> Option<ScrollbarWidth> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "auto" => ScrollbarWidth::Auto,
        "thin" => ScrollbarWidth::Thin,
        "none" => ScrollbarWidth::None,
        _ => return None,
    })
}

fn parse_scrollbar_color(tokens: &[Token]) -> Option<(Color, Color)> {
    if keyword_eq(tokens, "auto") {
        return None;
    }
    let parts = split_whitespace(tokens);
    if parts.len() != 2 {
        return None;
    }
    let thumb = parse_color(parts[0])?.rgba()?;
    let track = parse_color(parts[1])?.rgba()?;
    Some((thumb, track))
}

fn parse_color_scheme(tokens: &[Token]) -> Option<ColorScheme> {
    let text = to_text(tokens).to_ascii_lowercase();
    Some(match text.as_str() {
        "normal" => ColorScheme::Normal,
        "light" => ColorScheme::Light,
        "dark" => ColorScheme::Dark,
        "light dark" | "dark light" => ColorScheme::LightDark,
        _ => return None,
    })
}

/// `content`：字符串字面量；`none` / `normal` 得到 `None`。
fn parse_content(tokens: &[Token]) -> Option<String> {
    match tokens {
        [Token::Str(value)] => Some(value.clone()),
        [Token::Ident(name)] if name.eq_ignore_ascii_case("none") => None,
        _ => None,
    }
}

/// 严格列表解析：任一分量无效则整条声明无效（与 CSS 一致），返回 `None`。
fn parse_strict_list<T>(
    tokens: &[Token],
    parse: impl Fn(&[Token]) -> Option<T>,
) -> Option<Vec<T>> {
    let parts = split_commas(tokens);
    if parts.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(parts.len());
    for part in parts {
        out.push(parse(strip_ws(part))?);
    }
    Some(out)
}

fn set_list<T>(slot: &mut Vec<T>, tokens: &[Token], parse: impl Fn(&[Token]) -> Option<T>) {
    if let Some(list) = parse_strict_list(tokens, parse) {
        *slot = list;
    }
}

fn parse_transition_property(tokens: &[Token]) -> Option<TransitionProperty> {
    let names = parse_strict_list(tokens, |part| {
        single_ident(part).map(|name| name.to_ascii_lowercase())
    })?;
    if names.is_empty() {
        return None;
    }
    if names.iter().any(|name| name == "none") {
        return Some(TransitionProperty::None);
    }
    if names.len() == 1 && names[0] == "all" {
        return Some(TransitionProperty::All);
    }
    Some(TransitionProperty::List(names))
}

fn parse_iteration_count(tokens: &[Token]) -> Option<f32> {
    if keyword_eq(tokens, "infinite") {
        return Some(f32::INFINITY);
    }
    number(tokens).filter(|value| *value >= 0.0)
}

fn parse_direction(tokens: &[Token]) -> Option<AnimationDirection> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "normal" => AnimationDirection::Normal,
        "reverse" => AnimationDirection::Reverse,
        "alternate" => AnimationDirection::Alternate,
        "alternate-reverse" => AnimationDirection::AlternateReverse,
        _ => return None,
    })
}

fn parse_fill_mode(tokens: &[Token]) -> Option<AnimationFillMode> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "none" => AnimationFillMode::None,
        "forwards" => AnimationFillMode::Forwards,
        "backwards" => AnimationFillMode::Backwards,
        "both" => AnimationFillMode::Both,
        _ => return None,
    })
}

fn parse_play_state(tokens: &[Token]) -> Option<AnimationPlayState> {
    Some(match single_ident(tokens)?.to_ascii_lowercase().as_str() {
        "running" => AnimationPlayState::Running,
        "paused" => AnimationPlayState::Paused,
        _ => return None,
    })
}

fn parse_tracks(tokens: &[Token]) -> Vec<TrackSize> {
    let mut out = Vec::new();
    for part in split_whitespace(tokens) {
        if part.is_empty() {
            continue;
        }
        if let Some(Token::Function(name)) = part.first() {
            if name.eq_ignore_ascii_case("repeat") {
                if let Some((inner, _)) = function_inner(part, 0) {
                    let args = split_commas(inner);
                    if args.len() == 2 {
                        let tracks = parse_tracks(args[1]);
                        if !tracks.is_empty() {
                            match repeat_count(strip_ws(args[0])) {
                                Some(RepeatCount::Count(count)) => {
                                    for _ in 0..count {
                                        out.extend(tracks.iter().cloned());
                                    }
                                }
                                Some(mode) => out.push(TrackSize::Repeat(mode, tracks)),
                                None => {}
                            }
                        }
                    }
                }
                continue;
            }
            if name.eq_ignore_ascii_case("minmax") {
                if let Some((inner, _)) = function_inner(part, 0) {
                    let args = split_commas(inner);
                    if args.len() == 2 {
                        if let (Some(min), Some(max)) = (
                            parse_length(&to_text(strip_ws(args[0]))),
                            parse_length(&to_text(strip_ws(args[1]))),
                        ) {
                            out.push(TrackSize::MinMax(min, max));
                        }
                    }
                }
                continue;
            }
            if name.eq_ignore_ascii_case("fit-content") {
                if let Some((inner, _)) = function_inner(part, 0) {
                    if let Some(limit) = parse_length(&to_text(strip_ws(inner))) {
                        out.push(TrackSize::FitContent(limit));
                    }
                }
                continue;
            }
        }
        let text = to_text(part);
        match text.as_str() {
            "auto" => out.push(TrackSize::Auto),
            "min-content" => out.push(TrackSize::MinContent),
            "max-content" => out.push(TrackSize::MaxContent),
            _ => {
                if let Some(length) = parse_length(&text) {
                    out.push(TrackSize::Length(length));
                }
            }
        }
    }
    out
}

/// `repeat()` 的第一个参数：整数次数（上限 64，防止轨道爆炸）或 `auto-fill` / `auto-fit`。
fn repeat_count(tokens: &[Token]) -> Option<RepeatCount> {
    match tokens {
        [Token::Number(v)] if *v >= 0.0 => {
            Some(RepeatCount::Count((*v as usize).min(64) as u16))
        }
        [Token::Ident(name)] if name.eq_ignore_ascii_case("auto-fill") => Some(RepeatCount::AutoFill),
        [Token::Ident(name)] if name.eq_ignore_ascii_case("auto-fit") => Some(RepeatCount::AutoFit),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_css::tokenize;

    fn toks(src: &str) -> Vec<Token> {
        let tokens: Vec<Token> = tokenize(src)
            .into_iter()
            .map(|spanned| spanned.token)
            .filter(|token| *token != Token::Eof)
            .collect();
        strip_ws(&tokens).to_vec()
    }

    fn ctx() -> StyleCtx {
        StyleCtx {
            font_size: 13.0,
            parent_font_size: 16.0,
            root_font_size: 16.0,
            viewport_width: 1440.0,
            viewport_height: 1000.0,
        }
    }

    #[test]
    fn applies_basic_longhands() {        let mut style = ComputedStyle::default();
        let ctx = ctx();
        assert!(style.apply_longhand("display", &toks("flex"), &ctx));
        assert_eq!(style.display, Display::Flex);
        assert!(style.apply_longhand("width", &toks("320px"), &ctx));
        assert_eq!(style.width, Length::Px(320.0));
        assert!(style.apply_longhand("max-width", &toks("calc(100% - 12px)"), &ctx));
        assert!(matches!(style.max_width, Length::Expr(_)));
        assert!(style.apply_longhand("padding-left", &toks("14px"), &ctx));
        assert_eq!(style.padding.left, Length::Px(14.0));
        assert!(style.apply_longhand("border-top-width", &toks("1px"), &ctx));
        assert_eq!(style.border_width.top, 1.0);
        assert!(style.apply_longhand("opacity", &toks(".5"), &ctx));
        assert_eq!(style.opacity, 0.5);
        assert!(!style.apply_longhand("appearance", &toks("none"), &ctx));
    }

    #[test]
    fn text_properties() {
        let mut style = ComputedStyle::default();
        let ctx = ctx();
        style.apply_longhand("font-size", &toks("calc(13px * 1)"), &ctx);
        assert_eq!(style.font_size, 13.0);
        style.apply_longhand("font-weight", &toks("650"), &ctx);
        assert_eq!(style.font_weight, 650);
        style.apply_longhand("line-height", &toks("1.45"), &ctx);
        assert_eq!(style.line_height, LineHeight::Multiplier(1.45));
        style.apply_longhand("line-height", &toks("20px"), &ctx);
        assert_eq!(style.line_height, LineHeight::Px(20.0));
        style.apply_longhand("font-family", &toks("\"Segoe UI\", sans-serif"), &ctx);
        assert_eq!(style.font_families, vec!["Segoe UI", "sans-serif"]);
        style.apply_longhand("font-variant-numeric", &toks("tabular-nums"), &ctx);
        assert!(style.font_tabular);
        style.apply_longhand("text-align", &toks("center"), &ctx);
        assert_eq!(style.text_align, TextAlign::Center);
        style.apply_longhand("white-space", &toks("nowrap"), &ctx);
        assert_eq!(style.white_space, WhiteSpace::NoWrap);
        style.apply_longhand("color", &toks("#e5730f"), &ctx);
        assert_eq!(style.color, Color::new(229, 115, 15, 1.0));
    }

    #[test]
    fn paint_properties() {
        let mut style = ComputedStyle::default();
        let ctx = ctx();
        style.apply_longhand(
            "box-shadow",
            &toks("0 1px 2px rgba(16, 24, 40, .04), 0 4px 12px -6px rgba(16, 24, 40, .10)"),
            &ctx,
        );
        assert_eq!(style.box_shadow.len(), 2);
        assert_eq!(style.box_shadow[1].spread, -6.0);
        style.apply_longhand(
            "background-image",
            &toks("linear-gradient(135deg, #ef8a2b 0%, #dc6a12 100%)"),
            &ctx,
        );
        assert_eq!(style.bg_images.len(), 1);
        style.apply_longhand("background-color", &toks("#fff"), &ctx);
        assert_eq!(
            style.background_color,
            ColorValue::Rgba(Color::new(255, 255, 255, 1.0))
        );
        style.apply_longhand("border-top-left-radius", &toks("16px"), &ctx);
        assert_eq!(style.border_radius.top_left, Length::Px(16.0));
        style.apply_longhand("transform", &toks("translateY(-2px)"), &ctx);
        assert_eq!(style.transform.ops.len(), 1);
        style.apply_longhand("clip", &toks("rect(0, 0, 0, 0)"), &ctx);
        assert_eq!(style.clip, Some([0.0; 4]));
        let layers = style.background_layers();
        assert_eq!(layers.len(), 1);
        assert!(layers[0].image.is_some());
    }

    #[test]
    fn multi_layer_background_and_tracks() {
        let mut style = ComputedStyle::default();
        let ctx = ctx();
        style.apply_longhand(
            "background-position",
            &toks("calc(100% - 17px) 50%, calc(100% - 12px) 50%"),
            &ctx,
        );
        assert_eq!(style.bg_positions.len(), 2);
        style.apply_longhand("background-size", &toks("12px 12px, 8px 8px"), &ctx);
        assert_eq!(style.bg_sizes.len(), 2);
        assert_eq!(style.background_layers().len(), 2);

        style.apply_longhand(
            "grid-template-columns",
            &toks("repeat(2, minmax(0, 1fr))"),
            &ctx,
        );
        assert_eq!(
            style.grid_columns,
            vec![
                TrackSize::MinMax(Length::Px(0.0), Length::Fr(1.0)),
                TrackSize::MinMax(Length::Px(0.0), Length::Fr(1.0)),
            ]
        );
        style.apply_longhand(
            "grid-template-columns",
            &toks("minmax(120px, 200px) 1fr"),
            &ctx,
        );
        assert_eq!(
            style.grid_columns,
            vec![
                TrackSize::MinMax(Length::Px(120.0), Length::Px(200.0)),
                TrackSize::Length(Length::Fr(1.0)),
            ]
        );
    }

    #[test]
    fn auto_repeat_tracks_are_kept_for_layout() {
        let mut style = ComputedStyle::default();
        let ctx = ctx();
        style.apply_longhand(
            "grid-template-columns",
            &toks("repeat(auto-fill, minmax(56px, 1fr))"),
            &ctx,
        );
        assert_eq!(
            style.grid_columns,
            vec![TrackSize::Repeat(
                RepeatCount::AutoFill,
                vec![TrackSize::MinMax(Length::Px(56.0), Length::Fr(1.0))]
            )]
        );
        style.apply_longhand(
            "grid-template-columns",
            &toks("repeat(auto-fit, 40px) 1fr"),
            &ctx,
        );
        assert_eq!(
            style.grid_columns,
            vec![
                TrackSize::Repeat(RepeatCount::AutoFit, vec![TrackSize::Length(Length::Px(40.0))]),
                TrackSize::Length(Length::Fr(1.0)),
            ]
        );
    }

    #[test]
    fn inheritance_and_reset() {
        let mut parent = ComputedStyle::default();
        let ctx = ctx();
        parent.apply_longhand("color", &toks("#112233"), &ctx);
        parent.apply_longhand("font-size", &toks("14px"), &ctx);
        parent.apply_longhand("width", &toks("100px"), &ctx);

        let mut child = ComputedStyle::from_parent(Some(&parent));
        assert_eq!(child.color, parent.color);
        assert_eq!(child.font_size, 14.0);
        // 非继承属性取初始值
        assert_eq!(child.width, Length::Auto);

        child.copy_field("width", &parent);
        assert_eq!(child.width, Length::Px(100.0));
        child.reset_field("width");
        assert_eq!(child.width, Length::Auto);
        assert!(is_inherited("color"));
        assert!(!is_inherited("width"));
    }

    #[test]
    fn content_and_pseudo_values() {
        let mut style = ComputedStyle::default();
        let ctx = ctx();
        style.apply_longhand("content", &toks("\"•\""), &ctx);
        assert_eq!(style.content.as_deref(), Some("•"));
        style.apply_longhand("content", &toks("\"\""), &ctx);
        assert_eq!(style.content.as_deref(), Some(""));
        style.apply_longhand("content", &toks("none"), &ctx);
        assert_eq!(style.content, None);
    }

    #[test]
    fn transition_and_animation_lists() {
        let mut style = ComputedStyle::default();
        let ctx = ctx();
        let close = |list: &[f32], expected: &[f32]| {
            assert_eq!(list.len(), expected.len());
            for (a, b) in list.iter().zip(expected) {
                assert!((a - b).abs() < 1e-6, "{a} != {b}");
            }
        };

        // 简写展开后的形态：逗号分隔的长属性列表
        assert!(style.apply_longhand("transition-property", &toks("box-shadow, transform"), &ctx));
        assert_eq!(
            style.transition_property,
            TransitionProperty::List(vec!["box-shadow".into(), "transform".into()])
        );
        assert!(style.apply_longhand("transition-duration", &toks("220ms, 340ms"), &ctx));
        close(&style.transition_duration, &[0.22, 0.34]);
        assert!(style.apply_longhand(
            "transition-timing-function",
            &toks("cubic-bezier(.22, 1, .36, 1), ease"),
            &ctx
        ));
        assert_eq!(style.transition_timing_function.len(), 2);
        assert!(style.apply_longhand("transition-delay", &toks("calc(3 * 18ms)"), &ctx));
        close(&style.transition_delay, &[0.054]);

        assert!(style.apply_longhand("animation-name", &toks("f-card-in"), &ctx));
        assert_eq!(style.animation_name, vec!["f-card-in".to_string()]);
        assert!(style.apply_longhand("animation-duration", &toks("340ms"), &ctx));
        close(&style.animation_duration, &[0.34]);
        assert!(style.apply_longhand("animation-iteration-count", &toks("infinite"), &ctx));
        assert_eq!(style.animation_iteration_count, vec![f32::INFINITY]);
        assert!(style.apply_longhand("animation-fill-mode", &toks("backwards"), &ctx));
        assert_eq!(style.animation_fill_mode, vec![AnimationFillMode::Backwards]);
        assert!(style.apply_longhand("animation-direction", &toks("alternate"), &ctx));
        assert_eq!(style.animation_direction, vec![AnimationDirection::Alternate]);
        assert!(style.apply_longhand("animation-play-state", &toks("paused"), &ctx));
        assert_eq!(style.animation_play_state, vec![AnimationPlayState::Paused]);

        // none / all / 未声明
        let mut none = ComputedStyle::default();
        assert!(none.apply_longhand("transition-property", &toks("none"), &ctx));
        assert_eq!(none.transition_property, TransitionProperty::None);
        assert_eq!(
            ComputedStyle::default().transition_property,
            TransitionProperty::All
        );

        // 任一分量无效则整条声明无效（保留原值）
        let mut invalid = ComputedStyle::default();
        invalid.apply_longhand("transition-duration", &toks("220ms, bogus"), &ctx);
        assert!(invalid.transition_duration.is_empty());

        // 非继承
        assert!(!is_inherited("transition-property"));
        assert!(!is_inherited("animation-name"));
    }
}
