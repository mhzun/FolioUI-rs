//! 阴影：外阴影精灵缓存与内阴影。
//!
//! 外阴影先渲染成一张离屏位图（精灵）再贴回画布，重复出现的阴影（列表行、卡片、弹层）
//! 只需光栅化一次。精灵覆盖「border box 外扩整数个像素」的区域，偏移与 spread 的
//! 分数部分在精灵内部按原值光栅化，因此精灵的贴回位置始终落在整数设备像素上，
//! 不会因为取整而把阴影边缘挪走半个像素。键按位保存全部几何与模糊参数，
//! 与渲染参数一一对应，所以缓存命中与未命中的像素结果完全一致。
//!
//! 透明外扩取 `1.5 × blur + |spread| + |offset| + 2`：高斯 sigma 为 `blur / 2`，
//! `3σ` 之外的尾巴已经小于 1/255，再外扩 2 像素保证模糊尾部不会被精灵边界截断。

use std::collections::HashMap;

use folio_style::ComputedStyle;
use folio_values::{Color, Shadow};
use skia_safe::{
    surfaces, BlurStyle, Canvas, ClipOp, Color as SkColor, Image, MaskFilter, Paint, PathBuilder,
    PathDirection, PathFillType, Point, Rect, Vector,
};

use crate::geometry::{clamp_non_negative, finite, is_positive, rrect_with_inset, BoxGeom, Radii};
use crate::resolve_color;

/// 精灵缓存上限；超出后整体清空重建。
const CACHE_CAPACITY: usize = 32;
/// 单个精灵的最大边长（设备像素），超过则不缓存、直接绘制。
const MAX_SPRITE_SIDE: f32 = 4096.0;

/// 精灵键：几何与模糊参数按位保存，保证「键 → 像素」一一对应。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct SpriteKey {
    width: i32,
    height: i32,
    radii: [u32; 8],
    spread: u32,
    blur: u32,
    offset_x: u32,
    offset_y: u32,
    argb: u32,
    /// 设备像素比的位模式。
    scale: u32,
}

/// 外阴影精灵缓存。
#[derive(Default)]
pub(crate) struct ShadowCache {
    sprites: HashMap<SpriteKey, Image>,
}

impl ShadowCache {
    pub(crate) fn clear(&mut self) {
        self.sprites.clear();
    }

    pub(crate) fn len(&self) -> usize {
        self.sprites.len()
    }

    fn get_or_build(
        &mut self,
        key: SpriteKey,
        build: impl FnOnce() -> Option<Image>,
    ) -> Option<Image> {
        if let Some(image) = self.sprites.get(&key) {
            return Some(image.clone());
        }
        let image = build()?;
        if self.sprites.len() >= CACHE_CAPACITY {
            self.sprites.clear();
        }
        self.sprites.insert(key, image.clone());
        Some(image)
    }
}

/// 画外阴影（逆序：CSS 列表的第一个阴影在最上层）。
pub(crate) fn paint_outer_shadows(
    canvas: &Canvas,
    cache: &mut ShadowCache,
    paint: &mut Paint,
    geom: &BoxGeom,
    style: &ComputedStyle,
    scale: f32,
) {
    for shadow in style.box_shadow.iter().rev() {
        if shadow.inset {
            continue;
        }
        paint_outer_shadow(canvas, cache, paint, geom, shadow, style.color, scale);
    }
}

/// 画内阴影（逆序）：裁剪到 padding box 后填充「挖掉阴影形状」的区域。
pub(crate) fn paint_inset_shadows(
    canvas: &Canvas,
    paint: &mut Paint,
    geom: &BoxGeom,
    style: &ComputedStyle,
) {
    if !style.box_shadow.iter().any(|shadow| shadow.inset) {
        return;
    }
    for shadow in style.box_shadow.iter().rev() {
        if !shadow.inset {
            continue;
        }
        let color = resolve_color(&shadow.color, style.color);
        if !is_positive(color.a) {
            continue;
        }
        let (offset_x, offset_y, blur, spread) = sanitize(shadow);
        let padding = geom.padding_rect();
        canvas.save();
        canvas.clip_rrect(geom.padding_rrect(), ClipOp::Intersect, true);
        // 阴影形状 = border box 内缩 spread（负 spread 为外扩），再平移 offset。
        let hole = rrect_with_inset(geom.border, &geom.radii, spread)
            .with_offset(Vector::new(offset_x, offset_y));
        let grow = blur * 1.5 + offset_x.abs() + offset_y.abs() + spread.abs() + 2.0;
        let outer = Rect::from_ltrb(
            padding.left() - grow,
            padding.top() - grow,
            padding.right() + grow,
            padding.bottom() + grow,
        );
        let mut builder = PathBuilder::new_with_fill_type(PathFillType::EvenOdd);
        builder.add_rect(outer, PathDirection::CW, None);
        builder.add_rrect(hole, PathDirection::CW, None);
        let path = builder.detach();
        paint.reset();
        paint.set_anti_alias(true);
        paint.set_color(color.to_argb());
        let sigma = blur * 0.5;
        if sigma > 0.0 {
            paint.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, sigma, true));
        }
        canvas.draw_path(&path, paint);
        canvas.restore();
    }
}

fn paint_outer_shadow(
    canvas: &Canvas,
    cache: &mut ShadowCache,
    paint: &mut Paint,
    geom: &BoxGeom,
    shadow: &Shadow,
    current: Color,
    scale: f32,
) {
    let color = resolve_color(&shadow.color, current);
    if !is_positive(color.a) {
        return;
    }
    let (offset_x, offset_y, blur, spread) = sanitize(shadow);
    let rect = geom.border;
    let width = rect.width().round();
    let height = rect.height().round();
    if !at_least_one(width) || !at_least_one(height) {
        return;
    }
    let key = SpriteKey {
        width: width as i32,
        height: height as i32,
        radii: quantize_radii(&geom.radii),
        spread: spread.to_bits(),
        blur: blur.to_bits(),
        offset_x: offset_x.to_bits(),
        offset_y: offset_y.to_bits(),
        argb: color.to_argb(),
        scale: scale.to_bits(),
    };
    let pad = sprite_padding(blur, spread, offset_x, offset_y);
    let sprite_width = key.width as f32 + 2.0 * pad;
    let sprite_height = key.height as f32 + 2.0 * pad;
    // border box 已吸附到设备像素、pad 是整数，所以精灵原点也落在整数像素上。
    let x = rect.left() - pad;
    let y = rect.top() - pad;
    if sprite_width.max(sprite_height) * scale > MAX_SPRITE_SIDE {
        // 精灵过大时不缓存，直接用遮罩滤镜绘制（结果同样是确定的）。
        let shape = rrect_with_inset(rect, &geom.radii, -spread)
            .with_offset(Vector::new(offset_x, offset_y));
        paint.reset();
        paint.set_anti_alias(true);
        paint.set_color(color.to_argb());
        let sigma = blur * 0.5;
        if sigma > 0.0 {
            paint.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, sigma, true));
        }
        canvas.draw_rrect(shape, paint);
        return;
    }
    let Some(image) = cache.get_or_build(key, || build_sprite(key, pad, scale)) else {
        return;
    };
    if scale == 1.0 {
        canvas.draw_image(&image, Point::new(x, y), None);
    } else {
        paint.reset();
        canvas.draw_image_rect(
            &image,
            None,
            Rect::from_xywh(x, y, sprite_width, sprite_height),
            paint,
        );
    }
}

/// 渲染一张外阴影精灵：精灵内坐标与目标坐标只差一个整数平移。
fn build_sprite(key: SpriteKey, pad: f32, scale: f32) -> Option<Image> {
    let sprite_width = key.width as f32 + 2.0 * pad;
    let sprite_height = key.height as f32 + 2.0 * pad;
    let pixel_width = (sprite_width * scale).ceil() as i32;
    let pixel_height = (sprite_height * scale).ceil() as i32;
    if pixel_width <= 0 || pixel_height <= 0 {
        return None;
    }
    let mut surface = surfaces::raster_n32_premul((pixel_width, pixel_height))?;
    let canvas = surface.canvas();
    canvas.clear(SkColor::TRANSPARENT);
    if scale != 1.0 {
        canvas.scale((scale, scale));
    }
    let rect = Rect::from_xywh(pad, pad, key.width as f32, key.height as f32);
    let shape = rrect_with_inset(rect, &dequantize_radii(&key.radii), -f32::from_bits(key.spread))
        .with_offset(Vector::new(
            f32::from_bits(key.offset_x),
            f32::from_bits(key.offset_y),
        ));
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    paint.set_color(key.argb);
    let sigma = f32::from_bits(key.blur) * 0.5;
    if sigma > 0.0 {
        paint.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, sigma, true));
    }
    canvas.draw_rrect(shape, &paint);
    Some(surface.image_snapshot())
}

/// 精灵的透明外扩像素数（整数，保证精灵原点落在设备像素上）。
fn sprite_padding(blur: f32, spread: f32, offset_x: f32, offset_y: f32) -> f32 {
    (blur * 1.5 + spread.abs() + offset_x.abs() + offset_y.abs()).ceil() + 2.0
}

/// 量化后的盒子边长至少 1 像素（`NaN` 为 `false`）。
fn at_least_one(value: f32) -> bool {
    value >= 1.0
}

fn sanitize(shadow: &Shadow) -> (f32, f32, f32, f32) {
    (
        finite(shadow.offset_x),
        finite(shadow.offset_y),
        clamp_non_negative(shadow.blur),
        finite(shadow.spread),
    )
}

fn quantize_radii(radii: &Radii) -> [u32; 8] {
    let quantize = |value: f32| clamp_non_negative(value).to_bits();
    [
        quantize(radii[0].x),
        quantize(radii[0].y),
        quantize(radii[1].x),
        quantize(radii[1].y),
        quantize(radii[2].x),
        quantize(radii[2].y),
        quantize(radii[3].x),
        quantize(radii[3].y),
    ]
}

fn dequantize_radii(quantized: &[u32; 8]) -> Radii {
    [
        Vector::new(f32::from_bits(quantized[0]), f32::from_bits(quantized[1])),
        Vector::new(f32::from_bits(quantized[2]), f32::from_bits(quantized[3])),
        Vector::new(f32::from_bits(quantized[4]), f32::from_bits(quantized[5])),
        Vector::new(f32::from_bits(quantized[6]), f32::from_bits(quantized[7])),
    ]
}
