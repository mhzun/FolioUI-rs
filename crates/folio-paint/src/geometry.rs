//! 几何：盒子矩形、圆角解析与圆角矩形。
//!
//! 圆角按 CSS 规则解析：百分比基准水平方向取 border box 宽、垂直方向取高；
//! 相邻两角半径之和超过边长时按同一个比例整体缩小。
//! 绘制层拿不到根字号与视口，因此 `rem` 按 `em` 处理、`vw` / `vh` 按 0 处理。

use folio_style::computed::Corners;
use folio_values::{Length, LengthCtx};
use skia_safe::{Rect, RRect, Vector};

/// 四个角的半径，顺序为左上、右上、右下、左下（与 Skia [`RRect`] 一致）。
pub(crate) type Radii = [Vector; 4];

/// 是否为正数（`NaN` 与非正数都为 `false`）。
pub(crate) fn is_positive(value: f32) -> bool {
    value > 0.0
}

/// 非有限值与负值归零。
pub(crate) fn clamp_non_negative(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

/// 非有限值归零。
pub(crate) fn finite(value: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

/// 把长度解析成像素；`auto`、缺基准与非有限值都得到 0。
pub(crate) fn resolve_length(length: &Length, percent_base: f32, font_size: f32) -> f32 {
    let ctx = LengthCtx::new(Some(percent_base), font_size, font_size, 0.0, 0.0);
    match length.resolve(&ctx) {
        Some(value) if value.is_finite() => value,
        _ => 0.0,
    }
}

/// 相邻两角半径之和超过边长时按比例整体缩小（与 CSS 一致）。
pub(crate) fn scale_radii(width: f32, height: f32, radii: &mut Radii) {
    for radius in radii.iter_mut() {
        *radius = Vector::new(clamp_non_negative(radius.x), clamp_non_negative(radius.y));
    }
    if !is_positive(width) || !is_positive(height) {
        return;
    }
    let ratio = |side: f32, sum: f32| if sum > 0.0 { side / sum } else { 1.0 };
    let [top_left, top_right, bottom_right, bottom_left] = *radii;
    let factor = 1.0f32
        .min(ratio(width, top_left.x + top_right.x))
        .min(ratio(height, top_right.y + bottom_right.y))
        .min(ratio(width, bottom_right.x + bottom_left.x))
        .min(ratio(height, bottom_left.y + top_left.y));
    if factor < 1.0 {
        for radius in radii.iter_mut() {
            *radius = Vector::new(radius.x * factor, radius.y * factor);
        }
    }
}

/// 解析 `border-radius`：水平半径的百分比基准是宽、垂直半径的基准是高。
pub(crate) fn resolve_radii(
    corners: &Corners<Length>,
    width: f32,
    height: f32,
    font_size: f32,
) -> Radii {
    let corner = |length: &Length| {
        Vector::new(
            clamp_non_negative(resolve_length(length, width, font_size)),
            clamp_non_negative(resolve_length(length, height, font_size)),
        )
    };
    let mut radii = [
        corner(&corners.top_left),
        corner(&corners.top_right),
        corner(&corners.bottom_right),
        corner(&corners.bottom_left),
    ];
    scale_radii(width, height, &mut radii);
    radii
}

/// 四边内缩（负值为外扩）后的矩形；内缩过头时退化成空矩形。
pub(crate) fn inset_rect(rect: Rect, top: f32, right: f32, bottom: f32, left: f32) -> Rect {
    let left = rect.left() + finite(left);
    let top = rect.top() + finite(top);
    Rect::from_ltrb(
        left,
        top,
        (rect.right() - finite(right)).max(left),
        (rect.bottom() - finite(bottom)).max(top),
    )
}

/// 由外圆角与四边宽度求内圆角：每个角减去相邻两边的宽度，clamp 到 ≥ 0。
pub(crate) fn inset_radii(radii: &Radii, widths: &[f32; 4]) -> Radii {
    let sub = |radius: f32, width: f32| clamp_non_negative(radius - width);
    [
        Vector::new(sub(radii[0].x, widths[3]), sub(radii[0].y, widths[0])),
        Vector::new(sub(radii[1].x, widths[1]), sub(radii[1].y, widths[0])),
        Vector::new(sub(radii[2].x, widths[1]), sub(radii[2].y, widths[2])),
        Vector::new(sub(radii[3].x, widths[3]), sub(radii[3].y, widths[2])),
    ]
}

/// 构造圆角矩形（半径由调用方保证已缩放）。
pub(crate) fn rrect(rect: Rect, radii: &Radii) -> RRect {
    RRect::new_rect_radii(rect, radii)
}

/// 内缩 `inset`（负值为外扩）后的圆角矩形，半径同步增减并 clamp 到 ≥ 0。
///
/// 半径按「外扩多少、半径就长多少」变化：内缩 `inset` 时半径为 `radius - inset`，
/// 与 [`inset_radii`] 的口径一致。阴影的 spread 正是靠这个函数换算形状。
pub(crate) fn rrect_with_inset(rect: Rect, radii: &Radii, inset: f32) -> RRect {
    let inset = finite(inset);
    let target = inset_rect(rect, inset, inset, inset, inset);
    let mut adjusted = *radii;
    for radius in adjusted.iter_mut() {
        *radius = Vector::new(
            clamp_non_negative(radius.x - inset),
            clamp_non_negative(radius.y - inset),
        );
    }
    scale_radii(target.width(), target.height(), &mut adjusted);
    rrect(target, &adjusted)
}

/// 把矩形的四条边吸附到设备像素（与 Chromium 的 pixel snapping 一致）。
///
/// 布局保持分数精度（与浏览器一致），但背景、边框、阴影与裁剪都按吸附后的
/// 整数边绘制，1px 边框与渐变边缘因此保持锐利。
pub(crate) fn snap_rect(rect: Rect, scale: f32) -> Rect {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let snap = |value: f32| {
        if value.is_finite() {
            (value * scale).round() / scale
        } else {
            0.0
        }
    };
    let left = snap(rect.left());
    let top = snap(rect.top());
    Rect::from_ltrb(left, top, snap(rect.right()).max(left), snap(rect.bottom()).max(top))
}

/// 一个盒子的几何快照（视口坐标）。
#[derive(Debug, Clone, Copy)]
pub(crate) struct BoxGeom {
    /// border box。
    pub border: Rect,
    /// border box 圆角（已按 CSS 规则缩放）。
    pub radii: Radii,
    /// 四边边框宽度 `[上, 右, 下, 左]`。
    pub widths: [f32; 4],
}

impl BoxGeom {
    pub(crate) fn new(border: Rect, radii: Radii, widths: [f32; 4]) -> Self {
        Self {
            border,
            radii,
            widths: widths.map(clamp_non_negative),
        }
    }

    /// padding box。
    pub(crate) fn padding_rect(&self) -> Rect {
        inset_rect(
            self.border,
            self.widths[0],
            self.widths[1],
            self.widths[2],
            self.widths[3],
        )
    }

    /// padding box 圆角。
    pub(crate) fn padding_radii(&self) -> Radii {
        let rect = self.padding_rect();
        let mut radii = inset_radii(&self.radii, &self.widths);
        scale_radii(rect.width(), rect.height(), &mut radii);
        radii
    }

    /// border box 圆角矩形。
    pub(crate) fn border_rrect(&self) -> RRect {
        rrect(self.border, &self.radii)
    }

    /// padding box 圆角矩形。
    pub(crate) fn padding_rrect(&self) -> RRect {
        rrect(self.padding_rect(), &self.padding_radii())
    }
}
