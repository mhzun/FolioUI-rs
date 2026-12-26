//! 边框与轮廓。
//!
//! 四边同宽同色且都不是虚线时，用一条 EvenOdd 环路径一次填充；
//! 否则按边裁剪到「环 ∩ 该边的梯形」后分别填充。
//! `double` / `groove` / `ridge` / `inset` / `outset` 按 `solid` 处理；
//! `dashed` / `dotted` 沿边框中线描边并加虚线效果近似。

use folio_layout::used_border_width;
use folio_style::computed::BorderStyle;
use folio_style::ComputedStyle;
use folio_values::Color;
use skia_safe::{
    op, Canvas, ClipOp, Paint, PaintCap, PaintStyle, Path, PathBuilder, PathDirection, PathEffect,
    PathFillType, PathOp, Point, Rect, RRect,
};

use crate::geometry::{
    inset_radii, inset_rect, is_positive, resolve_length, rrect, rrect_with_inset, scale_radii,
    BoxGeom,
};
use crate::resolve_color;

/// 一条边。
struct Side {
    width: f32,
    style: BorderStyle,
    color: Color,
}

impl Side {
    fn drawable(&self) -> bool {
        self.width > 0.0
            && !matches!(self.style, BorderStyle::None | BorderStyle::Hidden)
            && self.color.a > 0.0
    }

    fn dashed(&self) -> bool {
        matches!(self.style, BorderStyle::Dashed | BorderStyle::Dotted)
    }
}

/// 画边框环。
pub(crate) fn paint_border(
    canvas: &Canvas,
    paint: &mut Paint,
    geom: &BoxGeom,
    style: &ComputedStyle,
) {
    let sides = [
        Side {
            width: geom.widths[0],
            style: style.border_style.top,
            color: resolve_color(&style.border_color.top, style.color),
        },
        Side {
            width: geom.widths[1],
            style: style.border_style.right,
            color: resolve_color(&style.border_color.right, style.color),
        },
        Side {
            width: geom.widths[2],
            style: style.border_style.bottom,
            color: resolve_color(&style.border_color.bottom, style.color),
        },
        Side {
            width: geom.widths[3],
            style: style.border_style.left,
            color: resolve_color(&style.border_color.left, style.color),
        },
    ];
    if !sides.iter().any(Side::drawable) {
        return;
    }

    let ring = ring_path(geom.border_rrect(), geom.padding_rrect());
    // 四边颜色与风格一致时整圈一次填充（宽度可以不同：环本来就是外框减去内框）。
    // 按边拆分会在 45° 斜接处留下两条 AA 边的合成缺口，细边框（2px 的对勾）会明显变细。
    if let Some(side) = uniform_paint(&sides) {
        paint.reset();
        paint.set_anti_alias(true);
        paint.set_color(side.color.to_argb());
        canvas.draw_path(&ring, paint);
        return;
    }

    let trapezoids = side_polygons(geom.border, geom.padding_rect());
    for (side, trapezoid) in sides.iter().zip(trapezoids.iter()) {
        if !side.drawable() {
            continue;
        }
        paint.reset();
        paint.set_anti_alias(true);
        paint.set_color(side.color.to_argb());
        if side.dashed() {
            canvas.save();
            canvas.clip_path(&ring, ClipOp::Intersect, true);
            canvas.clip_path(trapezoid, ClipOp::Intersect, true);
            paint.set_style(PaintStyle::Stroke);
            paint.set_stroke_width(side.width);
            if matches!(side.style, BorderStyle::Dotted) {
                // 圆点：直径 ≈ 边框宽度，间距 = 边框宽度。
                paint.set_stroke_cap(PaintCap::Round);
                paint.set_path_effect(PathEffect::dash(&[side.width * 0.01, side.width], 0.0));
            } else {
                paint.set_stroke_cap(PaintCap::Butt);
                paint.set_path_effect(PathEffect::dash(
                    &[side.width * 3.0, side.width * 2.0],
                    0.0,
                ));
            }
            let mut builder = PathBuilder::new();
            builder.add_rrect(midline_rrect(geom), PathDirection::CW, None);
            let path = builder.detach();
            canvas.draw_path(&path, paint);
            canvas.restore();
            continue;
        }
        // 环 ∩ 梯形合成一条路径后一次填充：两层 AA 裁剪会让共享边界处的覆盖率相乘，
        // 细边框（例如 2px 的对勾）会被吃掉近四分之一。
        if let Some(region) = op(&ring, trapezoid, PathOp::Intersect) {
            canvas.draw_path(&region, paint);
        } else {
            canvas.save();
            canvas.clip_path(&ring, ClipOp::Intersect, true);
            canvas.clip_path(trapezoid, ClipOp::Intersect, true);
            canvas.draw_paint(paint);
            canvas.restore();
        }
    }
}

/// 画轮廓：border box 外 `outline_offset` 处一圈，圆角取 `border-radius + offset`。
pub(crate) fn paint_outline(
    canvas: &Canvas,
    paint: &mut Paint,
    geom: &BoxGeom,
    style: &ComputedStyle,
    scale: f32,
) {
    if matches!(
        style.outline_style,
        BorderStyle::None | BorderStyle::Hidden
    ) {
        return;
    }
    // 轮廓宽度同样按设备像素向下取整（Chromium 实测 `1.5px` → `1px`）。
    let width = used_border_width(style.outline_width, style.outline_style, scale);
    if !is_positive(width) {
        return;
    }
    let color = resolve_color(&style.outline_color, style.color);
    if !is_positive(color.a) {
        return;
    }
    let offset = resolve_length(&style.outline_offset, 0.0, style.font_size);
    let inner = rrect_with_inset(geom.border, &geom.radii, -offset);
    let outer = rrect_with_inset(geom.border, &geom.radii, -(offset + width));
    let path = ring_path(outer, inner);
    paint.reset();
    paint.set_anti_alias(true);
    paint.set_color(color.to_argb());
    canvas.draw_path(&path, paint);
}

/// 所有**可画**的边同色、同风格且都不是虚线时返回第一条可画的边。
///
/// 宽度不必相同：边框环是「外框 − 内框」，内框按四边各自的宽度内缩即可。
fn uniform_paint(sides: &[Side; 4]) -> Option<&Side> {
    let first = sides.iter().find(|side| side.drawable())?;
    let same = sides.iter().all(|side| {
        !side.drawable()
            || (side.color == first.color && side.style == first.style && !side.dashed())
    });
    same.then_some(first)
}

/// 外圆角矩形与内圆角矩形之间的环（EvenOdd）。
fn ring_path(outer: RRect, inner: RRect) -> Path {
    let mut builder = PathBuilder::new_with_fill_type(PathFillType::EvenOdd);
    builder.add_rrect(outer, PathDirection::CW, None);
    builder.add_rrect(inner, PathDirection::CW, None);
    builder.detach()
}

/// 四条边的梯形（角上按 45° 对角线分界），顺序为上、右、下、左。
fn side_polygons(outer: Rect, inner: Rect) -> [Path; 4] {
    let polygon = |points: [Point; 4]| {
        let mut builder = PathBuilder::new();
        builder.add_polygon(&points, true);
        builder.detach()
    };
    [
        polygon([
            Point::new(outer.left(), outer.top()),
            Point::new(outer.right(), outer.top()),
            Point::new(inner.right(), inner.top()),
            Point::new(inner.left(), inner.top()),
        ]),
        polygon([
            Point::new(outer.right(), outer.top()),
            Point::new(outer.right(), outer.bottom()),
            Point::new(inner.right(), inner.bottom()),
            Point::new(inner.right(), inner.top()),
        ]),
        polygon([
            Point::new(outer.right(), outer.bottom()),
            Point::new(outer.left(), outer.bottom()),
            Point::new(inner.left(), inner.bottom()),
            Point::new(inner.right(), inner.bottom()),
        ]),
        polygon([
            Point::new(outer.left(), outer.bottom()),
            Point::new(outer.left(), outer.top()),
            Point::new(inner.left(), inner.top()),
            Point::new(inner.left(), inner.bottom()),
        ]),
    ]
}

/// 边框中线：虚线沿它描边。
fn midline_rrect(geom: &BoxGeom) -> RRect {
    let half = geom.widths.map(|width| width * 0.5);
    let rect = inset_rect(geom.border, half[0], half[1], half[2], half[3]);
    let mut radii = inset_radii(&geom.radii, &half);
    scale_radii(rect.width(), rect.height(), &mut radii);
    rrect(rect, &radii)
}
