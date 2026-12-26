//! 可动画属性：读写计算样式与按值类型插值。
//!
//! 插值规则（与 CSS 一致）：
//!
//! - 颜色：sRGB 预乘 alpha 插值；
//! - 数值（`opacity`）：线性；
//! - 长度：同量纲直接插值；不同量纲按 `calc()` 线性组合（各自保留单位，
//!   由布局 / 绘制阶段按各自的基准求值）；
//! - 阴影列表：长度不同用"零偏移 + 透明"补齐，`inset` 不同离散；
//! - `transform`：函数种类与顺序一致才插值；一侧为 `none` 时按另一侧的函数列表补单位变换；
//! - 网格轨道：逐条插值，条数或类型不同则离散；
//! - 背景位置：按图层循环对齐后逐分量插值；
//! - 背景图像：离散（进度过半切换）。
//!
//! 写回一律"清空 + 追加"到计算样式里已有的 `Vec`，不替换容器，
//! 因此动画帧不会让样式的缓冲区反复重新分配。

use folio_style::computed::{ComputedStyle, TrackSize};
use folio_values::{
    lerp_shadows, Color, ColorValue, Gradient, Length, LengthExpr, Shadow, Transform, TransformFn,
};

/// 可动画的属性。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AnimProp {
    BackgroundColor,
    BackgroundImage,
    BackgroundPosition,
    BorderTopColor,
    BorderRightColor,
    BorderBottomColor,
    BorderLeftColor,
    BoxShadow,
    Color,
    Fill,
    OutlineColor,
    TextShadow,
    Left,
    Top,
    Right,
    Bottom,
    Width,
    Height,
    GridTemplateRows,
    GridTemplateColumns,
    Opacity,
    Transform,
}

impl AnimProp {
    /// 全部可动画属性（`transition-property: all` 时遍历）。
    pub const ALL: [AnimProp; 22] = [
        AnimProp::BackgroundColor,
        AnimProp::BackgroundImage,
        AnimProp::BackgroundPosition,
        AnimProp::BorderTopColor,
        AnimProp::BorderRightColor,
        AnimProp::BorderBottomColor,
        AnimProp::BorderLeftColor,
        AnimProp::BoxShadow,
        AnimProp::Color,
        AnimProp::Fill,
        AnimProp::OutlineColor,
        AnimProp::TextShadow,
        AnimProp::Left,
        AnimProp::Top,
        AnimProp::Right,
        AnimProp::Bottom,
        AnimProp::Width,
        AnimProp::Height,
        AnimProp::GridTemplateRows,
        AnimProp::GridTemplateColumns,
        AnimProp::Opacity,
        AnimProp::Transform,
    ];

    /// CSS 长属性名。
    pub fn name(self) -> &'static str {
        match self {
            AnimProp::BackgroundColor => "background-color",
            AnimProp::BackgroundImage => "background-image",
            AnimProp::BackgroundPosition => "background-position",
            AnimProp::BorderTopColor => "border-top-color",
            AnimProp::BorderRightColor => "border-right-color",
            AnimProp::BorderBottomColor => "border-bottom-color",
            AnimProp::BorderLeftColor => "border-left-color",
            AnimProp::BoxShadow => "box-shadow",
            AnimProp::Color => "color",
            AnimProp::Fill => "fill",
            AnimProp::OutlineColor => "outline-color",
            AnimProp::TextShadow => "text-shadow",
            AnimProp::Left => "left",
            AnimProp::Top => "top",
            AnimProp::Right => "right",
            AnimProp::Bottom => "bottom",
            AnimProp::Width => "width",
            AnimProp::Height => "height",
            AnimProp::GridTemplateRows => "grid-template-rows",
            AnimProp::GridTemplateColumns => "grid-template-columns",
            AnimProp::Opacity => "opacity",
            AnimProp::Transform => "transform",
        }
    }

    /// 由 CSS 长属性名反查。
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|prop| prop.name().eq_ignore_ascii_case(name))
    }

    /// 位掩码（动画层用它标记"本帧被 keyframes 驱动"的属性）。
    pub fn bit(self) -> u32 {
        1u32 << (self as u32)
    }

    /// 该属性是否影响布局：动画期间需要**每帧重排**，而不只是重绘。
    ///
    /// `grid-template-rows` 的 `0fr ↔ 1fr` 折叠过渡就靠它——宿主每帧按插值结果
    /// 重新布局，分区高度才会平滑变化。
    pub fn affects_layout(self) -> bool {
        matches!(
            self,
            AnimProp::Left
                | AnimProp::Top
                | AnimProp::Right
                | AnimProp::Bottom
                | AnimProp::Width
                | AnimProp::Height
                | AnimProp::GridTemplateRows
                | AnimProp::GridTemplateColumns
        )
    }

    /// 从计算样式读出当前值；颜色属性把 `currentColor` 解析成具体颜色。
    pub fn read(self, style: &ComputedStyle) -> AnimValue {
        let current = style.color;
        let color = |value: ColorValue| AnimValue::Color(ColorValue::Rgba(value.resolve(current)));
        match self {
            AnimProp::BackgroundColor => color(style.background_color),
            AnimProp::BackgroundImage => AnimValue::Images(style.bg_images.clone()),
            AnimProp::BackgroundPosition => AnimValue::Positions(style.bg_positions.clone()),
            AnimProp::BorderTopColor => color(style.border_color.top),
            AnimProp::BorderRightColor => color(style.border_color.right),
            AnimProp::BorderBottomColor => color(style.border_color.bottom),
            AnimProp::BorderLeftColor => color(style.border_color.left),
            AnimProp::BoxShadow => AnimValue::Shadows(style.box_shadow.clone()),
            AnimProp::Color => AnimValue::Color(ColorValue::Rgba(style.color)),
            AnimProp::Fill => color(style.fill),
            AnimProp::OutlineColor => color(style.outline_color),
            AnimProp::TextShadow => AnimValue::Shadows(style.text_shadow.clone()),
            AnimProp::Left => AnimValue::Length(style.left.clone()),
            AnimProp::Top => AnimValue::Length(style.top.clone()),
            AnimProp::Right => AnimValue::Length(style.right.clone()),
            AnimProp::Bottom => AnimValue::Length(style.bottom.clone()),
            AnimProp::Width => AnimValue::Length(style.width.clone()),
            AnimProp::Height => AnimValue::Length(style.height.clone()),
            AnimProp::GridTemplateRows => AnimValue::Tracks(style.grid_rows.clone()),
            AnimProp::GridTemplateColumns => AnimValue::Tracks(style.grid_columns.clone()),
            AnimProp::Opacity => AnimValue::Number(style.opacity),
            AnimProp::Transform => AnimValue::Transform(style.transform.clone()),
        }
    }
}

/// 属性的动画值快照（transition 的起止值、keyframes 的停靠点）。
#[derive(Debug, Clone, PartialEq)]
pub enum AnimValue {
    Color(ColorValue),
    Number(f32),
    Length(Length),
    Shadows(Vec<Shadow>),
    Transform(Transform),
    Tracks(Vec<TrackSize>),
    /// `background-position` 的图层列表。
    Positions(Vec<(Length, Length)>),
    /// `background-image` 的图层列表（离散）。
    Images(Vec<Option<Gradient>>),
}

/// 把 `transition-property` / keyframes 里的属性名展开成可动画长属性。
///
/// 简写按 CSS 语义展开成它覆盖的长属性（只保留本库建模了的那部分）；
/// `all` 展开成全部，`none` 与未知属性展开成空。
pub fn expand_property(name: &str) -> Vec<AnimProp> {
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "all" => AnimProp::ALL.to_vec(),
        "none" => Vec::new(),
        "background" => vec![
            AnimProp::BackgroundColor,
            AnimProp::BackgroundImage,
            AnimProp::BackgroundPosition,
        ],
        "border-color" | "border" => vec![
            AnimProp::BorderTopColor,
            AnimProp::BorderRightColor,
            AnimProp::BorderBottomColor,
            AnimProp::BorderLeftColor,
        ],
        "border-top" => vec![AnimProp::BorderTopColor],
        "border-right" => vec![AnimProp::BorderRightColor],
        "border-bottom" => vec![AnimProp::BorderBottomColor],
        "border-left" => vec![AnimProp::BorderLeftColor],
        "inset" => vec![
            AnimProp::Top,
            AnimProp::Right,
            AnimProp::Bottom,
            AnimProp::Left,
        ],
        "grid-template" => vec![AnimProp::GridTemplateRows, AnimProp::GridTemplateColumns],
        other => AnimProp::from_name(other).into_iter().collect(),
    }
}

/// 把快照值写回计算样式（复用目标容器）。
pub fn write_value(prop: AnimProp, style: &mut ComputedStyle, value: &AnimValue) {
    match (prop, value) {
        (AnimProp::BackgroundColor, AnimValue::Color(v)) => style.background_color = *v,
        (AnimProp::BackgroundImage, AnimValue::Images(v)) => write_images(style, v),
        (AnimProp::BackgroundPosition, AnimValue::Positions(v)) => write_positions(style, v),
        (AnimProp::BorderTopColor, AnimValue::Color(v)) => style.border_color.top = *v,
        (AnimProp::BorderRightColor, AnimValue::Color(v)) => style.border_color.right = *v,
        (AnimProp::BorderBottomColor, AnimValue::Color(v)) => style.border_color.bottom = *v,
        (AnimProp::BorderLeftColor, AnimValue::Color(v)) => style.border_color.left = *v,
        (AnimProp::BoxShadow, AnimValue::Shadows(v)) => write_shadows(prop, style, v),
        (AnimProp::TextShadow, AnimValue::Shadows(v)) => write_shadows(prop, style, v),
        (AnimProp::Color, AnimValue::Color(ColorValue::Rgba(c))) => style.color = *c,
        (AnimProp::Fill, AnimValue::Color(v)) => style.fill = *v,
        (AnimProp::OutlineColor, AnimValue::Color(v)) => style.outline_color = *v,
        (AnimProp::Left, AnimValue::Length(v)) => style.left = v.clone(),
        (AnimProp::Top, AnimValue::Length(v)) => style.top = v.clone(),
        (AnimProp::Right, AnimValue::Length(v)) => style.right = v.clone(),
        (AnimProp::Bottom, AnimValue::Length(v)) => style.bottom = v.clone(),
        (AnimProp::Width, AnimValue::Length(v)) => style.width = v.clone(),
        (AnimProp::Height, AnimValue::Length(v)) => style.height = v.clone(),
        (AnimProp::GridTemplateRows, AnimValue::Tracks(v)) => write_tracks(prop, style, v),
        (AnimProp::GridTemplateColumns, AnimValue::Tracks(v)) => write_tracks(prop, style, v),
        (AnimProp::Opacity, AnimValue::Number(v)) => style.opacity = v.clamp(0.0, 1.0),
        (AnimProp::Transform, AnimValue::Transform(v)) => write_transform(style, &v.ops),
        _ => {}
    }
}

/// 把 `from` → `to` 在进度 `t`（已缓动）处的插值结果算出来。
///
/// 不可插值的组合（类型不同、函数列表不一致、量纲无法对齐）按 CSS 离散规则
/// 在进度过半时切换。
pub fn interpolate(from: &AnimValue, to: &AnimValue, t: f32) -> AnimValue {
    let t = t.clamp(0.0, 1.0);
    let discrete = || {
        if t < 0.5 {
            from.clone()
        } else {
            to.clone()
        }
    };
    match (from, to) {
        (AnimValue::Color(a), AnimValue::Color(b)) => match (a.rgba(), b.rgba()) {
            (Some(x), Some(y)) => AnimValue::Color(ColorValue::Rgba(Color::lerp(x, y, t))),
            _ => discrete(),
        },
        (AnimValue::Number(a), AnimValue::Number(b)) => AnimValue::Number(a + (b - a) * t),
        (AnimValue::Length(a), AnimValue::Length(b)) => match lerp_length(a, b, t) {
            Some(v) => AnimValue::Length(v),
            None => discrete(),
        },
        (AnimValue::Shadows(a), AnimValue::Shadows(b)) => {
            AnimValue::Shadows(lerp_shadows(a, b, t))
        }
        (AnimValue::Transform(a), AnimValue::Transform(b)) => match lerp_transform(a, b, t) {
            Some(v) => AnimValue::Transform(v),
            None => discrete(),
        },
        (AnimValue::Tracks(a), AnimValue::Tracks(b)) => match lerp_tracks(a, b, t) {
            Some(v) => AnimValue::Tracks(v),
            None => discrete(),
        },
        (AnimValue::Positions(a), AnimValue::Positions(b)) => {
            AnimValue::Positions(lerp_positions(a, b, t))
        }
        (AnimValue::Images(a), AnimValue::Images(b)) => {
            AnimValue::Images(if t < 0.5 { a.clone() } else { b.clone() })
        }
        _ => discrete(),
    }
}

fn write_shadows(prop: AnimProp, style: &mut ComputedStyle, list: &[Shadow]) {
    let slot = match prop {
        AnimProp::BoxShadow => &mut style.box_shadow,
        AnimProp::TextShadow => &mut style.text_shadow,
        _ => return,
    };
    slot.clear();
    slot.extend_from_slice(list);
}

fn write_tracks(prop: AnimProp, style: &mut ComputedStyle, list: &[TrackSize]) {
    let slot = match prop {
        AnimProp::GridTemplateRows => &mut style.grid_rows,
        AnimProp::GridTemplateColumns => &mut style.grid_columns,
        _ => return,
    };
    slot.clear();
    slot.extend_from_slice(list);
}

fn write_positions(style: &mut ComputedStyle, list: &[(Length, Length)]) {
    style.bg_positions.clear();
    style.bg_positions.extend_from_slice(list);
}

fn write_images(style: &mut ComputedStyle, list: &[Option<Gradient>]) {
    style.bg_images.clear();
    style.bg_images.extend_from_slice(list);
}

fn write_transform(style: &mut ComputedStyle, ops: &[TransformFn]) {
    style.transform.ops.clear();
    style.transform.ops.extend_from_slice(ops);
}

/// 长度插值：同量纲直接插值；不同量纲按 `calc()` 线性组合（保留各自单位）。
pub fn lerp_length(a: &Length, b: &Length, t: f32) -> Option<Length> {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: f32, y: f32| x + (y - x) * t;
    match (a, b) {
        (Length::Auto, Length::Auto) => Some(Length::Auto),
        (Length::Fr(x), Length::Fr(y)) => Some(Length::Fr(mix(*x, *y))),
        (Length::Px(x), Length::Px(y)) => Some(Length::Px(mix(*x, *y))),
        (Length::Percent(x), Length::Percent(y)) => Some(Length::Percent(mix(*x, *y))),
        _ => {
            // 混合量纲：calc(a * (1 - t) + b * t)，各自保留单位
            let x = to_expr(a)?;
            let y = to_expr(b)?;
            Some(Length::Expr(Box::new(LengthExpr::Add(
                Box::new(LengthExpr::Mul(Box::new(x), 1.0 - t)),
                Box::new(LengthExpr::Mul(Box::new(y), t)),
            ))))
        }
    }
}

fn to_expr(length: &Length) -> Option<LengthExpr> {
    Some(match length {
        Length::Auto | Length::Fr(_) => return None,
        Length::Px(v) => LengthExpr::Px(*v),
        Length::Percent(p) => LengthExpr::Percent(*p),
        Length::Expr(expr) => (**expr).clone(),
    })
}

/// `transform` 插值：一侧为 `none` 时按另一侧的函数列表补单位变换。
pub fn lerp_transform(a: &Transform, b: &Transform, t: f32) -> Option<Transform> {
    match (a.ops.is_empty(), b.ops.is_empty()) {
        (true, true) => Some(Transform::default()),
        (true, false) => Transform::lerp(&identity_like(&b.ops), b, t),
        (false, true) => Transform::lerp(a, &identity_like(&a.ops), t),
        (false, false) => Transform::lerp(a, b, t),
    }
}

fn identity_like(ops: &[TransformFn]) -> Transform {
    Transform {
        ops: ops.iter().map(identity_fn).collect(),
    }
}

fn identity_fn(op: &TransformFn) -> TransformFn {
    match op {
        TransformFn::TranslateX(_) => TransformFn::TranslateX(Length::Px(0.0)),
        TransformFn::TranslateY(_) => TransformFn::TranslateY(Length::Px(0.0)),
        TransformFn::Translate(_, _) => {
            TransformFn::Translate(Length::Px(0.0), Length::Px(0.0))
        }
        TransformFn::Scale(_, _) => TransformFn::Scale(1.0, 1.0),
        TransformFn::ScaleX(_) => TransformFn::ScaleX(1.0),
        TransformFn::ScaleY(_) => TransformFn::ScaleY(1.0),
        TransformFn::Rotate(_) => TransformFn::Rotate(0.0),
        TransformFn::SkewX(_) => TransformFn::SkewX(0.0),
        TransformFn::SkewY(_) => TransformFn::SkewY(0.0),
        TransformFn::Matrix(_) => TransformFn::Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
    }
}

fn lerp_tracks(a: &[TrackSize], b: &[TrackSize], t: f32) -> Option<Vec<TrackSize>> {
    if a.len() != b.len() {
        return None;
    }
    let mut out = Vec::with_capacity(a.len());
    for (x, y) in a.iter().zip(b) {
        out.push(lerp_track(x, y, t)?);
    }
    Some(out)
}

fn lerp_track(a: &TrackSize, b: &TrackSize, t: f32) -> Option<TrackSize> {
    Some(match (a, b) {
        (TrackSize::Length(x), TrackSize::Length(y)) => {
            TrackSize::Length(lerp_length(x, y, t)?)
        }
        (TrackSize::MinMax(x1, x2), TrackSize::MinMax(y1, y2)) => {
            TrackSize::MinMax(lerp_length(x1, y1, t)?, lerp_length(x2, y2, t)?)
        }
        (TrackSize::FitContent(x), TrackSize::FitContent(y)) => {
            TrackSize::FitContent(lerp_length(x, y, t)?)
        }
        (TrackSize::Auto, TrackSize::Auto) => TrackSize::Auto,
        (TrackSize::MinContent, TrackSize::MinContent) => TrackSize::MinContent,
        (TrackSize::MaxContent, TrackSize::MaxContent) => TrackSize::MaxContent,
        _ => return None,
    })
}

/// 背景位置插值：图层数不同按 CSS 列表循环对齐。
fn lerp_positions(a: &[(Length, Length)], b: &[(Length, Length)], t: f32) -> Vec<(Length, Length)> {
    if a.is_empty() || b.is_empty() {
        return if t < 0.5 { a.to_vec() } else { b.to_vec() };
    }
    let len = a.len().max(b.len());
    (0..len)
        .map(|i| {
            let (ax, ay) = &a[i % a.len()];
            let (bx, by) = &b[i % b.len()];
            let pick = |x: &Length, y: &Length| match lerp_length(x, y, t) {
                Some(v) => v,
                None if t < 0.5 => x.clone(),
                None => y.clone(),
            };
            (pick(ax, bx), pick(ay, by))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_values::{parse_shadow_list, parse_transform};

    fn style_with(css: &str) -> ComputedStyle {
        let mut style = ComputedStyle::default();
        let ctx = folio_style::StyleCtx {
            font_size: 13.0,
            parent_font_size: 16.0,
            root_font_size: 16.0,
            viewport_width: 1440.0,
            viewport_height: 1000.0,
        };
        let (declarations, _errors) = folio_css::parse_declaration_list(css);
        for declaration in &declarations {
            style.apply_longhand(&declaration.property, &declaration.value, &ctx);
        }
        style
    }

    #[test]
    fn names_round_trip_and_expand_shorthands() {
        for prop in AnimProp::ALL {
            assert_eq!(AnimProp::from_name(prop.name()), Some(prop));
        }
        assert_eq!(
            expand_property("background"),
            vec![
                AnimProp::BackgroundColor,
                AnimProp::BackgroundImage,
                AnimProp::BackgroundPosition
            ]
        );
        assert_eq!(expand_property("border-color").len(), 4);
        assert_eq!(expand_property("none"), Vec::new());
        assert_eq!(expand_property("not-a-property"), Vec::new());
        assert_eq!(expand_property("all").len(), AnimProp::ALL.len());
    }

    #[test]
    fn length_lerp_keeps_units() {
        assert_eq!(
            lerp_length(&Length::Px(0.0), &Length::Px(10.0), 0.5),
            Some(Length::Px(5.0))
        );
        assert_eq!(
            lerp_length(&Length::Percent(0.0), &Length::Percent(100.0), 0.25),
            Some(Length::Percent(25.0))
        );
        assert_eq!(
            lerp_length(&Length::Fr(1.0), &Length::Fr(0.0), 0.5),
            Some(Length::Fr(0.5))
        );
        assert_eq!(lerp_length(&Length::Auto, &Length::Px(1.0), 0.5), None);
        // 混合量纲 → calc 组合，保留各自单位
        let mixed = lerp_length(&Length::Px(0.0), &Length::Percent(100.0), 0.5).unwrap();
        let ctx = folio_values::LengthCtx::with_base(Some(200.0));
        assert_eq!(mixed.resolve(&ctx), Some(100.0));
    }

    #[test]
    fn transform_lerp_handles_none() {
        let a = parse_transform("translateY(10px) scale(.985)").unwrap();
        let identity = Transform::default();
        let mid = lerp_transform(&a, &identity, 0.5).unwrap();
        assert_eq!(mid.ops.len(), 2);
        match &mid.ops[0] {
            TransformFn::TranslateY(Length::Px(v)) => assert!((v - 5.0).abs() < 1e-6),
            other => panic!("意外的第一个函数：{other:?}"),
        }
        match &mid.ops[1] {
            TransformFn::Scale(x, y) => {
                assert!((x - 0.9925).abs() < 1e-6);
                assert!((y - 0.9925).abs() < 1e-6);
            }
            other => panic!("意外的第二个函数：{other:?}"),
        }
        // 函数种类不同 → 不可插值
        let c = parse_transform("rotate(90deg)").unwrap();
        assert!(lerp_transform(&a, &c, 0.5).is_none());
    }

    #[test]
    fn tracks_and_positions_lerp() {
        let a = vec![TrackSize::Length(Length::Fr(1.0))];
        let b = vec![TrackSize::Length(Length::Fr(0.0))];
        let mid = lerp_tracks(&a, &b, 0.5).unwrap();
        assert_eq!(mid, vec![TrackSize::Length(Length::Fr(0.5))]);
        // 条数不同 → 离散
        assert!(lerp_tracks(&a, &[], 0.5).is_none());

        let p = lerp_positions(
            &[(Length::Px(0.0), Length::Percent(50.0))],
            &[(Length::Percent(100.0), Length::Percent(50.0))],
            0.5,
        );
        assert_eq!(p.len(), 1);
        let ctx = folio_values::LengthCtx::with_base(Some(100.0));
        assert_eq!(p[0].0.resolve(&ctx), Some(50.0));
        assert_eq!(p[0].1, Length::Percent(50.0));
    }

    #[test]
    fn read_write_round_trip() {
        let style = style_with(
            "background-color: #fff; box-shadow: 0 1px 2px rgba(16, 24, 40, .04); \
             transform: translateY(2px); opacity: .5; width: 40%",
        );
        let mut copy = ComputedStyle::default();
        for prop in AnimProp::ALL {
            write_value(prop, &mut copy, &prop.read(&style));
        }
        assert_eq!(copy.background_color, style.background_color);
        assert_eq!(copy.box_shadow, style.box_shadow);
        assert_eq!(copy.transform, style.transform);
        assert_eq!(copy.opacity, style.opacity);
        assert_eq!(copy.width, style.width);
    }

    #[test]
    fn interpolate_scalars_and_lists() {
        let mut style = style_with("background-color: #000; opacity: 1; box-shadow: none");
        let from = AnimProp::BackgroundColor.read(&style);
        let target_style = style_with(
            "background-color: #fff; opacity: 0; box-shadow: 0 4px 12px rgba(16, 24, 40, .1)",
        );
        let to = AnimProp::BackgroundColor.read(&target_style);
        write_value(
            AnimProp::BackgroundColor,
            &mut style,
            &interpolate(&from, &to, 0.5),
        );
        match style.background_color {
            ColorValue::Rgba(c) => {
                assert_eq!((c.r, c.g, c.b), (128, 128, 128));
            }
            other => panic!("意外的颜色：{other:?}"),
        }

        write_value(
            AnimProp::Opacity,
            &mut style,
            &interpolate(&AnimValue::Number(1.0), &AnimValue::Number(0.0), 0.25),
        );
        assert!((style.opacity - 0.75).abs() < 1e-6);

        let from = AnimValue::Shadows(Vec::new());
        let to =
            AnimValue::Shadows(parse_shadow_list("0 4px 12px rgba(16, 24, 40, .1)").unwrap());
        write_value(
            AnimProp::BoxShadow,
            &mut style,
            &interpolate(&from, &to, 0.5),
        );
        assert_eq!(style.box_shadow.len(), 1);
        assert!((style.box_shadow[0].offset_y - 2.0).abs() < 1e-6);

        // 离散：进度过半才切换（背景图像不可插值）
        let a = AnimValue::Images(vec![None]);
        let b = AnimValue::Images(Vec::new());
        assert_eq!(interpolate(&a, &b, 0.49), a);
        assert_eq!(interpolate(&a, &b, 0.51), b);
        // 类型不同也按离散处理
        let number = AnimValue::Number(0.0);
        assert_eq!(interpolate(&a, &number, 0.49), a);
        assert_eq!(interpolate(&a, &number, 0.51), number);
    }
}
