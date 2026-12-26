//! 最小光栅读回与 PNG 编码。
//!
//! 与 dev-only 的 `folio-regress` 保持同样的位图口径（RGBA8888 非预乘），
//! 但打印产物是运行时能力，不能依赖回归工具，所以这里自带一份。

use skia_safe::{AlphaType, Color, ColorType, Data, EncodedImageFormat, ImageInfo};

/// 一页位图：RGBA8888（非预乘），`pixels.len() == width * height * 4`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// 打印渲染错误。
#[derive(Debug)]
pub enum PrintError {
    /// 尺寸非法或缓冲区长度与尺寸不符。
    Size(String),
    /// 离屏光栅表面创建或像素读回失败。
    Raster(String),
    /// PNG 编码失败。
    Encode(String),
}

impl std::fmt::Display for PrintError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Size(reason) => write!(f, "尺寸非法：{reason}"),
            Self::Raster(reason) => write!(f, "离屏光栅失败：{reason}"),
            Self::Encode(reason) => write!(f, "PNG 编码失败：{reason}"),
        }
    }
}

impl std::error::Error for PrintError {}

/// 像素数 `width * height`；溢出时返回 `None`。
fn pixel_count(width: u32, height: u32) -> Option<usize> {
    let count = (width as usize).checked_mul(height as usize)?;
    (count <= isize::MAX as usize).then_some(count)
}

/// RGBA 缓冲区字节数 `width * height * 4`。
fn byte_len(width: u32, height: u32) -> Option<usize> {
    let len = pixel_count(width, height)?.checked_mul(4)?;
    (len <= isize::MAX as usize).then_some(len)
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

/// CPU 光栅离屏绘制：清成透明 → 执行 `draw` → 读回 RGBA8888 非预乘。
pub(crate) fn render(
    width: u32,
    height: u32,
    draw: impl FnOnce(&skia_safe::Canvas),
) -> Result<Page, PrintError> {
    let info = rgba_info(width, height)
        .ok_or_else(|| PrintError::Size(format!("尺寸不受支持：{width}x{height}")))?;
    let len = byte_len(width, height)
        .ok_or_else(|| PrintError::Size(format!("尺寸过大：{width}x{height}")))?;
    let mut surface = skia_safe::surfaces::raster_n32_premul((info.width(), info.height()))
        .ok_or_else(|| PrintError::Raster("无法创建光栅表面".to_string()))?;
    surface.canvas().clear(Color::TRANSPARENT);
    draw(surface.canvas());

    let mut pixels = vec![0u8; len];
    if !surface.read_pixels(&info, &mut pixels, info.min_row_bytes(), (0, 0)) {
        return Err(PrintError::Raster("无法从光栅表面读回像素".to_string()));
    }
    Ok(Page {
        width,
        height,
        pixels,
    })
}

/// 把一页位图编码成 PNG。
pub fn encode_png(page: &Page) -> Result<Vec<u8>, PrintError> {
    let expected = byte_len(page.width, page.height)
        .ok_or_else(|| PrintError::Size(format!("尺寸过大：{}x{}", page.width, page.height)))?;
    if page.pixels.len() != expected {
        return Err(PrintError::Size(format!(
            "像素缓冲区长度 {} 与尺寸 {}x{} 不符（应为 {}）",
            page.pixels.len(),
            page.width,
            page.height,
            expected
        )));
    }
    let info = rgba_info(page.width, page.height).ok_or_else(|| {
        PrintError::Size(format!("尺寸不受支持：{}x{}", page.width, page.height))
    })?;
    let row_bytes = page.width as usize * 4;
    let image = skia_safe::images::raster_from_data(&info, Data::new_copy(&page.pixels), row_bytes)
        .ok_or_else(|| PrintError::Encode("Skia 无法从像素数据创建图像".to_string()))?;
    let png = image
        .encode(
            Option::<&mut skia_safe::gpu::DirectContext>::None,
            EncodedImageFormat::PNG,
            None,
        )
        .ok_or_else(|| PrintError::Encode("Skia PNG 编码失败".to_string()))?;
    Ok(png.as_bytes().to_vec())
}
