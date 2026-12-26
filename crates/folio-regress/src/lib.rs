//! folio-regress：回归工具（dev-only）。
//!
//! PNG 编解码、CPU 光栅离屏绘制、像素 diff、文本掩码、并排对比；唯一依赖是 skia-safe。
//! 位图统一为 RGBA8888 非预乘，`pixels.len() == width * height * 4`。

use skia_safe::{
    image::CachingHint, AlphaType, Color, ColorType, Data, EncodedImageFormat, ImageInfo,
};

/// RGBA8888（非预乘）位图。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// 回归工具错误。
#[derive(Debug)]
pub enum RegressError {
    /// 两张图尺寸不一致。
    SizeMismatch { a: (u32, u32), b: (u32, u32) },
    /// PNG 解码失败。
    Decode(String),
    /// PNG 编码或离屏绘制失败。
    Encode(String),
    /// 越界，或尺寸 / 缓冲区长度不合法。
    OutOfBounds(String),
}

/// diff 热力图配色：一致 / 差异 / 被掩码。
const HEAT_IDENTICAL: [u8; 4] = [32, 32, 32, 255];
const HEAT_DIFF: [u8; 4] = [255, 0, 0, 255];
const HEAT_MASKED: [u8; 4] = [24, 48, 96, 255];

/// `side_by_side` 分隔条颜色（浅灰）。
const GAP_COLOR: [u8; 4] = [200, 200, 200, 255];

/// 像素数 `width * height`；溢出或超出可分配范围时返回 `None`。
fn pixel_count(width: u32, height: u32) -> Option<usize> {
    let count = (width as usize).checked_mul(height as usize)?;
    (count <= isize::MAX as usize).then_some(count)
}

/// RGBA 缓冲区字节数 `width * height * 4`。
fn byte_len(width: u32, height: u32) -> Option<usize> {
    let len = pixel_count(width, height)?.checked_mul(4)?;
    (len <= isize::MAX as usize).then_some(len)
}

/// 校验 `pixels.len()` 与尺寸一致，返回每行字节数。
fn check_image(img: &Image) -> Result<usize, String> {
    let expected = byte_len(img.width, img.height)
        .ok_or_else(|| format!("尺寸过大或溢出：{}x{}", img.width, img.height))?;
    if img.pixels.len() != expected {
        return Err(format!(
            "像素缓冲区长度 {} 与尺寸 {}x{} 不符（应为 {}）",
            img.pixels.len(),
            img.width,
            img.height,
            expected
        ));
    }
    Ok(img.width as usize * 4)
}

/// RGBA8888 非预乘的 [`ImageInfo`]，尺寸非法时返回 `None`。
fn rgba_info(width: u32, height: u32) -> Option<ImageInfo> {
    let width = i32::try_from(width).ok()?;
    let height = i32::try_from(height).ok()?;
    (width > 0 && height > 0).then(|| {
        ImageInfo::new(
            (width, height),
            ColorType::RGBA8888,
            AlphaType::Unpremul,
            None,
        )
    })
}

/// 把 Skia 图像读成 RGBA8888 非预乘。
fn read_rgba(image: &skia_safe::Image) -> Option<Image> {
    let width = u32::try_from(image.width()).ok()?;
    let height = u32::try_from(image.height()).ok()?;
    let len = byte_len(width, height)?;
    let row_bytes = width as usize * 4;
    let info = rgba_info(width, height)?;
    let mut pixels = vec![0u8; len];
    image
        .read_pixels(&info, &mut pixels, row_bytes, (0, 0), CachingHint::Allow)
        .then_some(Image {
            width,
            height,
            pixels,
        })
}

/// 把位图编码成 PNG。
pub fn encode_png(img: &Image) -> Result<Vec<u8>, RegressError> {
    let row_bytes = check_image(img).map_err(RegressError::Encode)?;
    let info = rgba_info(img.width, img.height).ok_or_else(|| {
        RegressError::Encode(format!("尺寸不受支持：{}x{}", img.width, img.height))
    })?;
    let image = skia_safe::images::raster_from_data(&info, Data::new_copy(&img.pixels), row_bytes)
        .ok_or_else(|| RegressError::Encode("Skia 无法从像素数据创建图像".to_string()))?;
    let png = image
        .encode(
            Option::<&mut skia_safe::gpu::DirectContext>::None,
            EncodedImageFormat::PNG,
            None,
        )
        .ok_or_else(|| RegressError::Encode("Skia PNG 编码失败".to_string()))?;
    Ok(png.as_bytes().to_vec())
}

/// 把 PNG 解码成 RGBA8888 非预乘位图（带 / 不带 alpha 均可）。
pub fn decode_png(data: &[u8]) -> Result<Image, RegressError> {
    let image =
        skia_safe::Image::from_encoded_with_alpha_type(Data::new_copy(data), AlphaType::Unpremul)
            .ok_or_else(|| RegressError::Decode("Skia 无法解码图像数据".to_string()))?;
    read_rgba(&image).ok_or_else(|| RegressError::Decode("无法读取解码后的像素".to_string()))
}

/// CPU 光栅离屏绘制：清成透明 → 执行 `draw` → 读回 RGBA8888 非预乘。
pub fn render_rgba(
    width: u32,
    height: u32,
    draw: impl FnOnce(&skia_safe::Canvas),
) -> Result<Image, RegressError> {
    let info = rgba_info(width, height)
        .ok_or_else(|| RegressError::OutOfBounds(format!("尺寸不受支持：{width}x{height}")))?;
    let len = byte_len(width, height)
        .ok_or_else(|| RegressError::OutOfBounds(format!("尺寸过大：{width}x{height}")))?;
    let mut surface = skia_safe::surfaces::raster_n32_premul((info.width(), info.height()))
        .ok_or_else(|| RegressError::Encode("无法创建光栅表面".to_string()))?;
    surface.canvas().clear(Color::TRANSPARENT);
    draw(surface.canvas());

    let mut pixels = vec![0u8; len];
    if !surface.read_pixels(&info, &mut pixels, info.min_row_bytes(), (0, 0)) {
        return Err(RegressError::Encode("无法从光栅表面读回像素".to_string()));
    }
    Ok(Image {
        width,
        height,
        pixels,
    })
}

/// 裁剪出 `(x, y, w, h)` 区域；越界或区域为空时返回 [`RegressError::OutOfBounds`]。
pub fn crop(img: &Image, x: u32, y: u32, w: u32, h: u32) -> Result<Image, RegressError> {
    let src_row_bytes = check_image(img).map_err(RegressError::OutOfBounds)?;
    if w == 0 || h == 0 {
        return Err(RegressError::OutOfBounds(format!("裁剪区域为空：{w}x{h}")));
    }
    let fits =
        |start: u32, len: u32, limit: u32| start.checked_add(len).is_some_and(|end| end <= limit);
    if !fits(x, w, img.width) {
        return Err(RegressError::OutOfBounds(format!(
            "裁剪区域 x={x} w={w} 超出图像宽度 {}",
            img.width
        )));
    }
    if !fits(y, h, img.height) {
        return Err(RegressError::OutOfBounds(format!(
            "裁剪区域 y={y} h={h} 超出图像高度 {}",
            img.height
        )));
    }

    let row_bytes = w as usize * 4;
    let mut pixels = Vec::with_capacity(row_bytes * h as usize);
    for row in 0..h {
        let start = (y + row) as usize * src_row_bytes + x as usize * 4;
        pixels.extend_from_slice(&img.pixels[start..start + row_bytes]);
    }
    Ok(Image {
        width: w,
        height: h,
        pixels,
    })
}

/// diff 选项。
#[derive(Debug, Clone)]
pub struct DiffOptions {
    /// 单通道差值大于该阈值即记为差异像素。
    pub channel_threshold: u8,
    /// 差异像素占比不超过该阈值即通过。
    pub ratio_threshold: f32,
    /// 文本掩码：非 0 的像素不参与统计。
    pub mask: Option<Vec<u8>>,
}

impl Default for DiffOptions {
    fn default() -> Self {
        Self {
            channel_threshold: 12,
            ratio_threshold: 0.001,
            mask: None,
        }
    }
}

/// diff 结果。
#[derive(Debug)]
pub struct DiffReport {
    /// 参与统计的像素数（已排除被掩码的像素）。
    pub total_pixels: u64,
    /// 差异像素数。
    pub diff_pixels: u64,
    /// `diff_pixels / total_pixels`，`total_pixels == 0` 时为 0。
    pub ratio: f32,
    pub passed: bool,
    /// 热力图：一致为深灰、差异为亮红、被掩码为暗蓝。
    pub heatmap: Image,
}

/// 逐像素比较：任一通道差 > `channel_threshold` 记为差异像素；mask 中非 0 的像素不参与统计。
pub fn diff_rgba(a: &Image, b: &Image, opts: &DiffOptions) -> Result<DiffReport, RegressError> {
    if a.width != b.width || a.height != b.height {
        return Err(RegressError::SizeMismatch {
            a: (a.width, a.height),
            b: (b.width, b.height),
        });
    }
    check_image(a).map_err(RegressError::OutOfBounds)?;
    check_image(b).map_err(RegressError::OutOfBounds)?;

    let count = pixel_count(a.width, a.height).unwrap_or(0);
    if let Some(mask) = &opts.mask {
        if mask.len() != count {
            return Err(RegressError::OutOfBounds(format!(
                "掩码长度 {} 与像素数 {} 不符",
                mask.len(),
                count
            )));
        }
    }

    let mut heatmap = vec![0u8; count * 4];
    let mut total_pixels = 0u64;
    let mut diff_pixels = 0u64;
    for (i, (pa, pb)) in a
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.pixels.as_chunks::<4>().0)
        .enumerate()
    {
        let out = &mut heatmap[i * 4..i * 4 + 4];
        if opts.mask.as_ref().is_some_and(|mask| mask[i] != 0) {
            out.copy_from_slice(&HEAT_MASKED);
            continue;
        }
        total_pixels += 1;
        if pa
            .iter()
            .zip(pb)
            .any(|(x, y)| x.abs_diff(*y) > opts.channel_threshold)
        {
            diff_pixels += 1;
            out.copy_from_slice(&HEAT_DIFF);
        } else {
            out.copy_from_slice(&HEAT_IDENTICAL);
        }
    }

    let ratio = if total_pixels == 0 {
        0.0
    } else {
        diff_pixels as f32 / total_pixels as f32
    };
    Ok(DiffReport {
        total_pixels,
        diff_pixels,
        ratio,
        passed: ratio <= opts.ratio_threshold,
        heatmap: Image {
            width: a.width,
            height: a.height,
            pixels: heatmap,
        },
    })
}

/// 文本掩码：`rects` 为 `(x, y, w, h)` 像素矩形，`pad` 为四周外扩像素；
/// 返回 `width * height` 字节，非 0 表示被掩码。区域裁剪到图像边界内。
pub fn text_mask(rects: &[(f32, f32, f32, f32)], width: u32, height: u32, pad: f32) -> Vec<u8> {
    let Some(count) = pixel_count(width, height) else {
        return Vec::new();
    };
    let mut mask = vec![0u8; count];
    let row_len = width as usize;
    for &(x, y, w, h) in rects {
        // 非有限值经 floor/ceil/clamp 后转 u32 会饱和到 0，区域自然为空。
        let x0 = ((x - pad).floor().clamp(0.0, width as f32)) as u32;
        let y0 = ((y - pad).floor().clamp(0.0, height as f32)) as u32;
        let x1 = ((x + w + pad).ceil().clamp(0.0, width as f32)) as u32;
        let y1 = ((y + h + pad).ceil().clamp(0.0, height as f32)) as u32;
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        for row in y0..y1 {
            let start = row as usize * row_len + x0 as usize;
            let end = row as usize * row_len + x1 as usize;
            mask[start..end].fill(1);
        }
    }
    mask
}

/// 并排对比：左 `a` 右 `b`，中间 `gap` 像素浅灰分隔；
/// 尺寸为 `(a.width + gap + b.width, max(a.height, b.height))`，两图顶部对齐。
pub fn side_by_side(a: &Image, b: &Image, gap: u32) -> Image {
    let Some(width) = a
        .width
        .checked_add(gap)
        .and_then(|w| w.checked_add(b.width))
    else {
        return Image {
            width: 0,
            height: 0,
            pixels: Vec::new(),
        };
    };
    let height = a.height.max(b.height);
    let Some(len) = byte_len(width, height) else {
        return Image {
            width: 0,
            height: 0,
            pixels: Vec::new(),
        };
    };
    if width == 0 || height == 0 {
        return Image {
            width,
            height,
            pixels: Vec::new(),
        };
    }

    let mut pixels = vec![0u8; len];
    let row_bytes = width as usize * 4;
    let gap_start = a.width as usize * 4;
    let gap_end = gap_start + gap as usize * 4;
    if gap > 0 {
        for row in pixels.chunks_mut(row_bytes) {
            for px in row[gap_start..gap_end].as_chunks_mut::<4>().0 {
                *px = GAP_COLOR;
            }
        }
    }
    blit_top(&mut pixels, width as usize, a, 0);
    blit_top(
        &mut pixels,
        width as usize,
        b,
        a.width as usize + gap as usize,
    );
    Image {
        width,
        height,
        pixels,
    }
}

/// 把 `src` 顶部对齐拷贝到 `dst` 的 `dx` 列处；缓冲区长度与尺寸不符时跳过。
fn blit_top(dst: &mut [u8], dst_width: usize, src: &Image, dx: usize) {
    let Ok(src_row_bytes) = check_image(src) else {
        return;
    };
    let dst_row_bytes = dst_width * 4;
    let dst_start = dx * 4;
    for (row, chunk) in dst
        .chunks_mut(dst_row_bytes)
        .take(src.height as usize)
        .enumerate()
    {
        let src_start = row * src_row_bytes;
        let (Some(src_row), Some(dst_row)) = (
            src.pixels.get(src_start..src_start + src_row_bytes),
            chunk.get_mut(dst_start..dst_start + src_row_bytes),
        ) else {
            return;
        };
        dst_row.copy_from_slice(src_row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use skia_safe::{Paint, Rect};

    /// 透明底上画一个 10×10 的红色矩形（起点 4,4）。
    fn red_rect_scene(canvas: &skia_safe::Canvas) {
        let mut paint = Paint::default();
        paint.set_color(Color::RED);
        canvas.draw_rect(Rect::from_xywh(4.0, 4.0, 10.0, 10.0), &paint);
    }

    fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Image {
        Image {
            width,
            height,
            pixels: rgba.repeat((width * height) as usize),
        }
    }

    #[test]
    fn render_clears_to_transparent_and_draws() {
        let img = render_rgba(32, 24, red_rect_scene).unwrap();
        assert_eq!((img.width, img.height), (32, 24));
        assert_eq!(img.pixels.len(), 32 * 24 * 4);
        let px = |x: usize, y: usize| &img.pixels[(y * 32 + x) * 4..(y * 32 + x) * 4 + 4];
        assert_eq!(px(0, 0), &[0, 0, 0, 0]);
        assert_eq!(px(9, 9), &[255, 0, 0, 255]);
        assert_eq!(px(14, 4), &[0, 0, 0, 0]);
    }

    #[test]
    fn png_round_trip_keeps_pixels() {
        let img = render_rgba(32, 24, red_rect_scene).unwrap();
        let png = encode_png(&img).unwrap();
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        assert_eq!(decode_png(&png).unwrap(), img);
    }

    #[test]
    fn png_round_trip_keeps_unpremultiplied_alpha() {
        let img = Image {
            width: 2,
            height: 1,
            pixels: vec![10, 200, 30, 128, 0, 0, 0, 0],
        };
        let decoded = decode_png(&encode_png(&img).unwrap()).unwrap();
        assert_eq!(decoded, img);
    }

    #[test]
    fn decode_png_without_alpha() {
        let info = ImageInfo::new((2, 2), ColorType::RGBA8888, AlphaType::Opaque, None);
        let pixels = [
            10u8, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 100, 110, 120, 255,
        ];
        let image =
            skia_safe::images::raster_from_data(&info, Data::new_copy(&pixels), 2 * 4).unwrap();
        let png = image
            .encode(
                Option::<&mut skia_safe::gpu::DirectContext>::None,
                EncodedImageFormat::PNG,
                None,
            )
            .unwrap();
        assert_eq!(png.as_bytes()[25], 2); // IHDR color type：RGB，无 alpha
        let decoded = decode_png(png.as_bytes()).unwrap();
        assert_eq!((decoded.width, decoded.height), (2, 2));
        assert_eq!(decoded.pixels, pixels);
    }

    #[test]
    fn decode_rejects_garbage() {
        assert!(matches!(
            decode_png(b"not a png at all"),
            Err(RegressError::Decode(_))
        ));
        assert!(matches!(decode_png(&[]), Err(RegressError::Decode(_))));
    }

    #[test]
    fn encode_rejects_buffer_length_mismatch() {
        let img = Image {
            width: 2,
            height: 2,
            pixels: vec![0; 3],
        };
        assert!(matches!(encode_png(&img), Err(RegressError::Encode(_))));
    }

    #[test]
    fn render_rejects_zero_size() {
        assert!(matches!(
            render_rgba(0, 10, |_| {}),
            Err(RegressError::OutOfBounds(_))
        ));
    }

    #[test]
    fn diff_identical_images_pass() {
        let a = solid(4, 4, [10, 20, 30, 255]);
        let report = diff_rgba(&a, &a, &DiffOptions::default()).unwrap();
        assert_eq!(report.total_pixels, 16);
        assert_eq!(report.diff_pixels, 0);
        assert_eq!(report.ratio, 0.0);
        assert!(report.passed);
        assert_eq!(&report.heatmap.pixels[..4], &HEAT_IDENTICAL);
    }

    #[test]
    fn diff_counts_pixel_over_threshold() {
        let a = solid(4, 4, [10, 20, 30, 255]);
        let mut b = a.clone();
        b.pixels[0] += 13;
        let report = diff_rgba(&a, &b, &DiffOptions::default()).unwrap();
        assert_eq!(report.total_pixels, 16);
        assert_eq!(report.diff_pixels, 1);
        assert!((report.ratio - 1.0 / 16.0).abs() < f32::EPSILON);
        assert!(!report.passed);
        assert_eq!(&report.heatmap.pixels[..4], &HEAT_DIFF);
        assert_eq!(&report.heatmap.pixels[4..8], &HEAT_IDENTICAL);
    }

    #[test]
    fn diff_ignores_change_at_or_below_threshold() {
        let a = solid(4, 4, [10, 20, 30, 255]);
        let mut b = a.clone();
        b.pixels[0] += 12;
        let report = diff_rgba(&a, &b, &DiffOptions::default()).unwrap();
        assert_eq!(report.diff_pixels, 0);
        assert!(report.passed);
    }

    #[test]
    fn diff_mask_excludes_pixels_from_total_and_diff() {
        let a = solid(2, 2, [0, 0, 0, 255]);
        let mut b = a.clone();
        b.pixels[0] = 255;
        let opts = DiffOptions {
            mask: Some(vec![1, 0, 0, 0]),
            ..DiffOptions::default()
        };
        let report = diff_rgba(&a, &b, &opts).unwrap();
        assert_eq!(report.total_pixels, 3);
        assert_eq!(report.diff_pixels, 0);
        assert!(report.passed);
        assert_eq!(&report.heatmap.pixels[..4], &HEAT_MASKED);
        assert_eq!(&report.heatmap.pixels[4..8], &HEAT_IDENTICAL);
    }

    #[test]
    fn diff_all_masked_gives_zero_ratio() {
        let a = solid(2, 2, [0, 0, 0, 255]);
        let mut b = a.clone();
        b.pixels[0] = 255;
        let opts = DiffOptions {
            mask: Some(vec![1, 1, 1, 1]),
            ..DiffOptions::default()
        };
        let report = diff_rgba(&a, &b, &opts).unwrap();
        assert_eq!(report.total_pixels, 0);
        assert_eq!(report.diff_pixels, 0);
        assert_eq!(report.ratio, 0.0);
        assert!(report.passed);
    }

    #[test]
    fn diff_rejects_bad_inputs() {
        let a = solid(2, 2, [0, 0, 0, 255]);
        let b = solid(3, 2, [0, 0, 0, 255]);
        assert!(matches!(
            diff_rgba(&a, &b, &DiffOptions::default()),
            Err(RegressError::SizeMismatch {
                a: (2, 2),
                b: (3, 2)
            })
        ));
        let opts = DiffOptions {
            mask: Some(vec![1, 0]),
            ..DiffOptions::default()
        };
        assert!(matches!(
            diff_rgba(&a, &a, &opts),
            Err(RegressError::OutOfBounds(_))
        ));
    }

    #[test]
    fn text_mask_pads_rect() {
        let mask = text_mask(&[(2.0, 2.0, 3.0, 2.0)], 10, 8, 1.0);
        assert_eq!(mask.len(), 80);
        let masked = |x: usize, y: usize| mask[y * 10 + x] != 0;
        assert!(masked(1, 1));
        assert!(masked(5, 4));
        assert!(!masked(0, 1));
        assert!(!masked(6, 1));
        assert!(!masked(1, 0));
        assert!(!masked(1, 5));
        assert_eq!(mask.iter().filter(|v| **v != 0).count(), 5 * 4);
    }

    #[test]
    fn text_mask_clamps_to_image_bounds() {
        let mask = text_mask(
            &[(-4.0, -4.0, 6.0, 6.0), (8.0, 6.0, 10.0, 10.0)],
            10,
            8,
            0.0,
        );
        assert_eq!(mask.len(), 80);
        assert!(mask[0] != 0 && mask[1] != 0 && mask[10] != 0 && mask[11] != 0);
        assert_eq!(mask[2], 0);
        assert!(mask[6 * 10 + 8] != 0 && mask[7 * 10 + 9] != 0);
        assert_eq!(mask[5 * 10 + 9], 0);
    }

    #[test]
    fn text_mask_ignores_non_finite_rects() {
        let mask = text_mask(&[(f32::NAN, 0.0, 2.0, 2.0)], 4, 4, 0.0);
        assert_eq!(mask.len(), 16);
        assert!(mask.iter().all(|v| *v == 0));
    }

    #[test]
    fn text_mask_ignores_empty_and_inverted_rects() {
        let mask = text_mask(
            &[
                (5.0, 1.0, -10.0, 2.0),
                (0.0, 0.0, 0.0, 0.0),
                (1.0, 1.0, 2.0, 2.0),
            ],
            8,
            8,
            0.0,
        );
        assert_eq!(mask.len(), 64);
        assert_eq!(mask.iter().filter(|v| **v != 0).count(), 4);
        assert!(mask[9] != 0 && mask[18] != 0); // 只有 (1,1)-(2,2) 这 2×2 区域被掩码
    }

    #[test]
    fn crop_extracts_region() {
        let mut img = solid(4, 4, [0, 0, 0, 255]);
        for (i, px) in img.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            px[0] = i as u8;
        }
        let out = crop(&img, 1, 1, 2, 2).unwrap();
        assert_eq!((out.width, out.height), (2, 2));
        // R 通道存的是原图像素序号：输出 (0,0) = 原图 (1,1) = 5，输出 (1,1) = 原图 (2,2) = 10
        assert_eq!(out.pixels[0], 5);
        assert_eq!(out.pixels[3], 255);
        assert_eq!(out.pixels[3 * 4], 10);
    }

    #[test]
    fn crop_out_of_bounds_is_error() {
        let img = solid(4, 4, [1, 2, 3, 255]);
        assert!(matches!(
            crop(&img, 3, 0, 2, 4),
            Err(RegressError::OutOfBounds(_))
        ));
        assert!(matches!(
            crop(&img, 0, 3, 4, 2),
            Err(RegressError::OutOfBounds(_))
        ));
        assert!(matches!(
            crop(&img, 0, 0, 0, 4),
            Err(RegressError::OutOfBounds(_))
        ));
        assert!(matches!(
            crop(&img, u32::MAX, 0, 2, 2),
            Err(RegressError::OutOfBounds(_))
        ));
    }

    #[test]
    fn side_by_side_layout() {
        let a = solid(2, 3, [255, 0, 0, 255]);
        let b = solid(3, 1, [0, 0, 255, 255]);
        let out = side_by_side(&a, &b, 2);
        assert_eq!((out.width, out.height), (2 + 2 + 3, 3));
        assert_eq!(out.pixels.len(), 7 * 3 * 4);
        let px = |x: usize, y: usize| &out.pixels[(y * 7 + x) * 4..(y * 7 + x) * 4 + 4];
        assert_eq!(px(0, 0), &[255, 0, 0, 255]);
        assert_eq!(px(1, 2), &[255, 0, 0, 255]);
        assert_eq!(px(2, 0), &GAP_COLOR);
        assert_eq!(px(3, 2), &GAP_COLOR);
        assert_eq!(px(4, 0), &[0, 0, 255, 255]);
        assert_eq!(px(6, 0), &[0, 0, 255, 255]);
        assert_eq!(px(4, 1), &[0, 0, 0, 0]);
    }

    #[test]
    fn decode_png_grayscale() {
        // 用 Skia 编码一张 8 位灰度 PNG（IHDR color type = 0，无 alpha）
        let info = ImageInfo::new((2, 1), ColorType::Gray8, AlphaType::Opaque, None);
        let gray =
            skia_safe::images::raster_from_data(&info, Data::new_copy(&[128u8, 200]), 2).unwrap();
        let png = gray
            .encode(
                Option::<&mut skia_safe::gpu::DirectContext>::None,
                EncodedImageFormat::PNG,
                None,
            )
            .unwrap();
        assert_eq!(png.as_bytes()[25], 0);
        let decoded = decode_png(png.as_bytes()).unwrap();
        assert_eq!((decoded.width, decoded.height), (2, 1));
        assert_eq!(decoded.pixels, [128, 128, 128, 255, 200, 200, 200, 255]);
    }
}
