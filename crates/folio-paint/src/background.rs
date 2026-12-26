//! 背景：背景色与渐变图层。
//!
//! 背景色裁剪到最底层图层的 `background-clip` 盒子；渐变图层逆序绘制（CSS 第一层在最上）。
//!
//! P2 简化：
//! - `background-clip: text` 按 border box 处理；
//! - `background-size` 的 `auto` / `cover` / `contain` 按「渐变铺满盒子」处理；
//! - `background-repeat: space` 按 `repeat` 处理，`round` 把图块缩放到整数个铺满；
//! - 锥形渐变的色标只认百分比，长度色标按 0 处理。

use folio_layout::LayoutNode;
use folio_style::computed::{BackgroundClip, BackgroundRepeat, BackgroundSize};
use folio_style::ComputedStyle;
use folio_values::{Color, ColorStop, Gradient, GradientLine, Length, LengthCtx, StopPos};
use skia_safe::{
    gradient, Canvas, ClipOp, Color4f, Paint, Point, Rect, RRect, Shader, TileMode, Vector,
};

use crate::geometry::{
    clamp_non_negative, inset_radii, is_positive, resolve_length, rrect, scale_radii, BoxGeom,
};
use crate::{color4f, resolve_color};

/// 单个方向最多平铺的图块数，防止退化尺寸导致循环失控。
const MAX_TILES: u32 = 512;

/// 画背景色与全部渐变图层。
pub(crate) fn paint_background(
    canvas: &Canvas,
    paint: &mut Paint,
    geom: &BoxGeom,
    node: &LayoutNode,
    style: &ComputedStyle,
) {
    let layers = style.background_layers();
    // 背景色裁剪到最底层图层的 background-clip 盒子。
    let color_clip = layers
        .last()
        .map_or(BackgroundClip::BorderBox, |layer| layer.clip);
    let color = resolve_color(&style.background_color, style.color);
    if color.a > 0.0 {
        paint.reset();
        paint.set_anti_alias(true);
        paint.set_color(color.to_argb());
        canvas.draw_rrect(clip_rrect(geom, node, color_clip), paint);
    }

    // 渐变图层逆序绘制：CSS 列表的第一层在最上面。
    for layer in layers.iter().rev() {
        let Some(image) = layer.image.as_ref() else {
            continue;
        };
        let clip = clip_rrect(geom, node, layer.clip);
        let clip_rect = *clip.rect();
        // 背景图层的定位区域是 `background-origin`（默认 padding box），
        // 裁剪区域是 `background-clip`（默认 border box）：图块按定位区域生成，
        // 再按 `background-repeat` 平铺到整个裁剪区域（边框那一圈因此会露出相邻图块）。
        let area = geom.padding_rect();
        let (mut tile_width, mut tile_height) = tile_size(&layer.size, area, style.font_size);
        if matches!(layer.repeat, BackgroundRepeat::Round) {
            tile_width = round_tile(area.width(), tile_width);
            tile_height = round_tile(area.height(), tile_height);
        }
        if !is_positive(tile_width) || !is_positive(tile_height) {
            continue;
        }
        let (origin_x, origin_y) = tile_origin(
            &layer.position,
            area,
            tile_width,
            tile_height,
            style.font_size,
        );
        let base = Rect::from_xywh(origin_x, origin_y, tile_width, tile_height);
        let Some(shader) = gradient_shader(image, base, style.color) else {
            continue;
        };
        let (repeat_x, repeat_y) = repeat_axes(layer.repeat);
        canvas.save();
        canvas.clip_rrect(clip, ClipOp::Intersect, true);
        paint.reset();
        paint.set_anti_alias(true);
        paint.set_shader(shader);
        let start_x = first_tile(origin_x, tile_width, clip_rect.left(), repeat_x);
        let start_y = first_tile(origin_y, tile_height, clip_rect.top(), repeat_y);
        // 实际发生平铺的方向上把图块边界扩到整数像素：相邻图块在共享边界处整像素重叠，
        // 接缝不会露出两边各自 AA 的半覆盖缝隙（浏览器把边界像素整个归给其中一个图块）。
        let tile_x = repeat_x && start_x + tile_width < clip_rect.right();
        let tile_y = repeat_y && start_y + tile_height < clip_rect.bottom();
        let mut y = start_y;
        let mut rows = 0;
        while y < clip_rect.bottom() && rows < MAX_TILES {
            let mut x = start_x;
            let mut columns = 0;
            while x < clip_rect.right() && columns < MAX_TILES {
                let left = if tile_x { x.floor() } else { x };
                let right = if tile_x {
                    (x + tile_width).ceil()
                } else {
                    x + tile_width
                };
                let top = if tile_y { y.floor() } else { y };
                let bottom = if tile_y {
                    (y + tile_height).ceil()
                } else {
                    y + tile_height
                };
                let (offset_x, offset_y) = (x - origin_x, y - origin_y);
                canvas.save();
                canvas.translate(Point::new(offset_x, offset_y));
                canvas.draw_rect(
                    Rect::from_ltrb(
                        left - offset_x,
                        top - offset_y,
                        right - offset_x,
                        bottom - offset_y,
                    ),
                    paint,
                );
                canvas.restore();
                x += tile_width;
                columns += 1;
            }
            y += tile_height;
            rows += 1;
        }
        canvas.restore();
    }
}

/// `background-clip` 对应的圆角矩形。
fn clip_rrect(geom: &BoxGeom, node: &LayoutNode, clip: BackgroundClip) -> RRect {
    match clip {
        // P2：`background-clip: text` 按 border box 处理。
        BackgroundClip::BorderBox | BackgroundClip::Text => geom.border_rrect(),
        BackgroundClip::PaddingBox => geom.padding_rrect(),
        BackgroundClip::ContentBox => {
            let rect = content_rect(geom, node);
            let padding = node.padding.map(clamp_non_negative);
            let mut radii = inset_radii(&geom.padding_radii(), &padding);
            scale_radii(rect.width(), rect.height(), &mut radii);
            rrect(rect, &radii)
        }
    }
}

/// content box；布局没给出有效值时退回 padding box。
fn content_rect(geom: &BoxGeom, node: &LayoutNode) -> Rect {
    if node.content_x.is_finite()
        && node.content_y.is_finite()
        && node.content_width.is_finite()
        && node.content_height.is_finite()
        && node.content_width > 0.0
        && node.content_height > 0.0
    {
        Rect::from_xywh(
            node.content_x,
            node.content_y,
            node.content_width,
            node.content_height,
        )
    } else {
        geom.padding_rect()
    }
}

/// 图块尺寸；`auto` / `cover` / `contain` 与无法解析的显式尺寸都退回「铺满盒子」。
fn tile_size(size: &BackgroundSize, area: Rect, font_size: f32) -> (f32, f32) {
    let (width, height) = (area.width(), area.height());
    let BackgroundSize::Explicit(explicit_width, explicit_height) = size else {
        return (width, height);
    };
    let resolve = |length: &Length, base: f32| {
        let value = resolve_length(length, base, font_size);
        if value > 0.0 {
            value
        } else {
            base
        }
    };
    (resolve(explicit_width, width), resolve(explicit_height, height))
}

/// 图块原点；百分比基准是「容器 − 图块」。
fn tile_origin(
    position: &(Length, Length),
    area: Rect,
    tile_width: f32,
    tile_height: f32,
    font_size: f32,
) -> (f32, f32) {
    let resolve = |length: &Length, container: f32, tile: f32| {
        let ctx = LengthCtx::new(Some(container - tile), font_size, font_size, 0.0, 0.0);
        match length.resolve(&ctx) {
            Some(value) if value.is_finite() => value,
            _ => 0.0,
        }
    };
    (
        area.left() + resolve(&position.0, area.width(), tile_width),
        area.top() + resolve(&position.1, area.height(), tile_height),
    )
}

fn repeat_axes(repeat: BackgroundRepeat) -> (bool, bool) {
    match repeat {
        BackgroundRepeat::Repeat => (true, true),
        BackgroundRepeat::RepeatX => (true, false),
        BackgroundRepeat::RepeatY => (false, true),
        BackgroundRepeat::NoRepeat => (false, false),
        // P2：`space` 按 `repeat` 处理。
        BackgroundRepeat::Space | BackgroundRepeat::Round => (true, true),
    }
}

/// `round`：把图块缩放到整数个刚好铺满容器。
fn round_tile(container: f32, tile: f32) -> f32 {
    if !is_positive(container) || !is_positive(tile) {
        return container;
    }
    let count = (container / tile).round().max(1.0);
    container / count
}

/// 平铺时回退到起点不晚于 `from` 的最近图块。
///
/// 图块按 `background-origin` 生成后要平铺到整个 `background-clip` 区域，而定位区域
/// 通常比裁剪区域小一圈，所以起点可能落在 `from` 之后——此时必须向前多铺一块
/// （用 `ceil`），否则裁剪区边缘会整行/整列漏画。
fn first_tile(origin: f32, tile: f32, from: f32, repeat: bool) -> f32 {
    if !repeat || !is_positive(tile) {
        return origin;
    }
    let delta = origin - from;
    if delta > 0.0 {
        origin - (delta / tile).ceil() * tile
    } else {
        origin + (-delta / tile).floor() * tile
    }
}

/// 生成渐变着色器。
fn gradient_shader(image: &Gradient, rect: Rect, current: Color) -> Option<Shader> {
    if image.stops.is_empty() {
        return None;
    }
    match image.line {
        GradientLine::Linear { angle_deg } => linear_shader(image, rect, current, angle_deg),
        GradientLine::Conic { angle_deg, center } => {
            conic_shader(image, rect, current, angle_deg, center)
        }
    }
}

/// 线性渐变：方向 `dir = (sin θ, −cos θ)`，渐变线过盒子中心，
/// 长度 `|w·sin θ| + |h·cos θ|`。
fn linear_shader(
    image: &Gradient,
    rect: Rect,
    current: Color,
    angle_deg: f32,
) -> Option<Shader> {
    let angle = if angle_deg.is_finite() { angle_deg } else { 180.0 };
    let (sin, cos) = angle.to_radians().sin_cos();
    let length = rect.width() * sin.abs() + rect.height() * cos.abs();
    if !is_positive(length) || !length.is_finite() {
        return None;
    }
    let (colors, mut positions) = finish_stops(build_stops(&image.stops, Some(length), current));
    let center = rect.center();
    let direction = Vector::new(sin, -cos);
    let point_at = |t: f32| {
        Point::new(
            center.x + direction.x * (t - 0.5) * length,
            center.y + direction.y * (t - 0.5) * length,
        )
    };
    let mut start = point_at(0.0);
    let mut end = point_at(1.0);
    let mode = if image.repeating {
        TileMode::Repeat
    } else {
        TileMode::Clamp
    };
    if image.repeating {
        // 周期 = 最后一个色标 − 第一个色标；超出周期的位置由 Repeat 平铺。
        let first = positions[0];
        let last = positions[positions.len() - 1];
        if last - first > 0.0 {
            for position in positions.iter_mut() {
                *position = (*position - first) / (last - first);
            }
            start = point_at(first);
            end = point_at(last);
        }
    }
    let spec = gradient::Gradient::new(
        gradient::Colors::new(&colors, Some(&positions), mode, None),
        interpolation(),
    );
    gradient::shaders::linear_gradient((start, end), &spec, None)
}

/// 锥形渐变：CSS 的 0deg 朝上，对应 Skia 扫描渐变的 `-90°`。
fn conic_shader(
    image: &Gradient,
    rect: Rect,
    current: Color,
    angle_deg: f32,
    center: Option<(StopPos, StopPos)>,
) -> Option<Shader> {
    let (colors, mut positions) = finish_stops(build_stops(&image.stops, None, current));
    let (center_x, center_y) = match center {
        Some((x, y)) => (
            rect.left() + stop_offset(x, rect.width()),
            rect.top() + stop_offset(y, rect.height()),
        ),
        None => (rect.center_x(), rect.center_y()),
    };
    let mut start_angle = if angle_deg.is_finite() {
        angle_deg - 90.0
    } else {
        -90.0
    };
    let mode = if image.repeating {
        TileMode::Repeat
    } else {
        TileMode::Clamp
    };
    let mut sweep = 360.0;
    if image.repeating {
        // 周期 = 最后一个色标 − 第一个色标：色标归一化到周期内，扫描范围缩成周期角度，
        // 超出部分由 Repeat 平铺（`repeating-conic-gradient(#111 0 25%, #fff 0 50%)`
        // 每半圈重复一次）。
        let first = positions[0];
        let last = positions[positions.len() - 1];
        if last - first > 0.0 {
            for position in positions.iter_mut() {
                *position = (*position - first) / (last - first);
            }
            start_angle += 360.0 * first;
            sweep = 360.0 * (last - first);
        }
    }
    let spec = gradient::Gradient::new(
        gradient::Colors::new(&colors, Some(&positions), mode, None),
        interpolation(),
    );
    gradient::shaders::sweep_gradient(
        Point::new(center_x, center_y),
        (start_angle, start_angle + sweep),
        &spec,
        None,
    )
}

/// CSS 渐变按预乘 alpha 插值。
fn interpolation() -> gradient::Interpolation {
    gradient::Interpolation {
        in_premul: gradient::interpolation::InPremul::Yes,
        ..gradient::Interpolation::default()
    }
}

/// 展开色标：硬色标（`end` 有值）在同一位置补一个色标。
fn build_stops(
    stops: &[ColorStop],
    line_length: Option<f32>,
    current: Color,
) -> (Vec<Color4f>, Vec<Option<f32>>) {
    let mut colors = Vec::with_capacity(stops.len() + 1);
    let mut positions = Vec::with_capacity(stops.len() + 1);
    for stop in stops {
        let color = color4f(resolve_color(&stop.color, current));
        colors.push(color);
        positions.push(stop.start.map(|pos| stop_position(pos, line_length)));
        if let Some(end) = stop.end {
            colors.push(color);
            positions.push(Some(stop_position(end, line_length)));
        }
    }
    (colors, positions)
}

/// 锥形渐变的中心点：百分比按盒子尺寸折算，长度为绝对值。
fn stop_offset(pos: StopPos, base: f32) -> f32 {
    match pos {
        StopPos::Percent(percent) => base * percent / 100.0,
        StopPos::Px(px) => px,
    }
}

fn stop_position(pos: StopPos, line_length: Option<f32>) -> f32 {
    match pos {
        StopPos::Percent(percent) => percent / 100.0,
        // 锥形渐变没有线长，长度色标按 0 处理。
        StopPos::Px(px) => line_length
            .filter(|length| *length > 0.0)
            .map_or(0.0, |length| px / length),
    }
}

/// 补齐缺省位置（首 0、尾 1、中间在相邻已知位置间均分）并保证位置单调不减。
fn finish_stops(stops: (Vec<Color4f>, Vec<Option<f32>>)) -> (Vec<Color4f>, Vec<f32>) {
    let (mut colors, mut positions) = stops;
    fill_missing(&mut positions);
    let mut resolved = Vec::with_capacity(positions.len());
    let mut previous = f32::NEG_INFINITY;
    for position in &positions {
        // CSS：色标位置不能比前一个更靠前。
        let value = position.unwrap_or(0.0).max(previous);
        previous = value;
        resolved.push(value);
    }
    if colors.len() == 1 {
        // Skia 至少要两个色标。
        let color = colors[0];
        let position = resolved[0];
        colors.push(color);
        resolved.push(position + 1.0);
    }
    (colors, resolved)
}

fn fill_missing(positions: &mut [Option<f32>]) {
    let count = positions.len();
    if count == 0 {
        return;
    }
    if positions[0].is_none() {
        positions[0] = Some(0.0);
    }
    if positions[count - 1].is_none() {
        positions[count - 1] = Some(1.0);
    }
    let mut index = 0;
    while index < count {
        if positions[index].is_some() {
            index += 1;
            continue;
        }
        let mut end = index;
        while end < count && positions[end].is_none() {
            end += 1;
        }
        // 首尾已赋值，所以 index > 0 且 end < count。
        let start = positions[index - 1].unwrap_or(0.0);
        let stop = positions[end].unwrap_or(1.0);
        let span = (end - index + 1) as f32;
        for (offset, slot) in positions[index..end].iter_mut().enumerate() {
            *slot = Some(start + (stop - start) * (offset as f32 + 1.0) / span);
        }
        index = end;
    }
}
