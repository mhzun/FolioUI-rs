//! folio-print：`@media print` 渲染路径。
//!
//! 打印与屏幕渲染走同一条管线（样式 → 布局 → 绘制），只在三处不同：
//!
//! 1. 样式按 `print` 媒体计算（[`print_environment`]），原版 `@media print` 规则随之生效
//!    （隐藏拖动条 / 底栏 / toast 容器、`.f-body` 放开溢出、卡片去阴影改细边框）；
//! 2. 不跑动画、不画覆盖式滚动条（[`PaintOptions::scrollbars`] 传 `None`）；
//! 3. 按纸张内容高度分页：每页单独光栅，画布先裁到内容区，再按页偏移平移整棵布局树。
//!
//! 输出是逐页位图（[`Page`]），宿主可用 [`encode_png`] 落盘或交给系统打印接口。

mod raster;

use folio_layout::{LayoutEngine, LayoutOptions, LayoutTree};
use folio_paint::{PaintOptions, Painter};
use folio_style::{Environment, StyleEngine, StyledNode, Tree};
use folio_text::TextEngine;
use skia_safe::{Canvas, ClipOp, Color, Rect};

pub use raster::{encode_png, Page, PrintError};

/// 单边尺寸上限（CSS 像素），防止异常输入申请天量位图。
const MAX_PAPER_SIDE: f32 = 20_000.0;
/// 最大页数（防止病态文档把内存吃光）。
const MAX_PAGES: usize = 4_000;

/// 打印选项（长度单位为 CSS 像素；`device_scale_factor` 只影响输出分辨率）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrintOptions {
    /// 纸张宽度。
    pub paper_width: f32,
    /// 纸张高度。
    pub paper_height: f32,
    /// 四边页边距。
    pub margin: f32,
    /// 输出设备像素比。
    pub device_scale_factor: f32,
}

impl Default for PrintOptions {
    fn default() -> Self {
        // A4 @ 96dpi：794 × 1123 CSS 像素。
        Self {
            paper_width: 794.0,
            paper_height: 1123.0,
            margin: 48.0,
            device_scale_factor: 1.0,
        }
    }
}

impl PrintOptions {
    /// 版心宽度（纸张宽减去两侧页边距，至少 1px）。
    pub fn content_width(&self) -> f32 {
        (self.paper_width - 2.0 * self.margin).max(1.0)
    }

    /// 版心高度（每页可排内容的高度，至少 1px）。
    pub fn content_height(&self) -> f32 {
        (self.paper_height - 2.0 * self.margin).max(1.0)
    }

    /// 清洗后的设备像素比（非法值退化为 1.0，上限 8.0）。
    pub fn scale(&self) -> f32 {
        let scale = self.device_scale_factor;
        if scale.is_finite() && scale > 0.0 {
            scale.min(8.0)
        } else {
            1.0
        }
    }

    /// 输出位图宽度（设备像素）。
    pub fn device_width(&self) -> u32 {
        device_px(self.paper_width, self.scale())
    }

    /// 输出位图高度（设备像素）。
    pub fn device_height(&self) -> u32 {
        device_px(self.paper_height, self.scale())
    }
}

/// CSS 像素长度 → 设备像素数（至少 1，上限 32000）。
fn device_px(length: f32, scale: f32) -> u32 {
    let px = (length.clamp(1.0, MAX_PAPER_SIDE) * scale).round();
    if px.is_finite() {
        (px as u32).clamp(1, 32_000)
    } else {
        1
    }
}

/// 打印媒体下的样式计算环境（视口 = 版心）。
pub fn print_environment(options: &PrintOptions) -> Environment {
    Environment {
        viewport_width: options.content_width(),
        viewport_height: options.content_height(),
        prefers_reduced_motion: false,
        print: true,
        root_font_size: 16.0,
    }
}

/// 按打印环境计算整棵树的样式。
pub fn print_styles(tree: &Tree, engine: &StyleEngine<'_>, options: &PrintOptions) -> Vec<StyledNode> {
    engine.compute(tree, &print_environment(options))
}

/// 文档内容高度：所有布局盒下边界（含滚动内容）的最大值。
pub fn content_height(layout: &LayoutTree) -> f32 {
    let mut height = 0.0f32;
    for node in &layout.nodes {
        if node.y.is_finite() && node.height.is_finite() {
            height = height.max(node.y + node.height);
        }
        if node.y.is_finite() && node.scroll_height.is_finite() {
            height = height.max(node.y + node.scroll_height);
        }
    }
    height
}

/// 每页内容顶边在文档里的 y 偏移（至少一页）。
pub fn page_offsets(content_height: f32, options: &PrintOptions) -> Vec<f32> {
    let page = options.content_height();
    if !content_height.is_finite() || content_height <= 0.0 || !page.is_finite() || page <= 0.0 {
        return vec![0.0];
    }
    let count = (content_height / page).ceil().max(1.0);
    let count = if count.is_finite() {
        (count as usize).clamp(1, MAX_PAGES)
    } else {
        1
    };
    (0..count).map(|index| index as f32 * page).collect()
}

/// 一次打印的产物。
#[derive(Debug, Clone, PartialEq)]
pub struct PrintDocument {
    /// 逐页位图。
    pub pages: Vec<Page>,
    /// 文档内容高度（CSS 像素）。
    pub content_height: f32,
}

/// 把已经算好的打印样式与布局渲染成分页位图。
pub fn render_pages(
    tree: &Tree,
    styled: &[StyledNode],
    layout: &LayoutTree,
    options: &PrintOptions,
) -> Result<Vec<Page>, PrintError> {
    let scale = options.scale();
    let (width, height) = (options.device_width(), options.device_height());
    let margin = options.margin.max(0.0) * scale;
    let content = Rect::from_xywh(
        margin,
        margin,
        options.content_width() * scale,
        options.content_height() * scale,
    );
    let mut painter = Painter::new();
    let mut pages = Vec::new();
    for offset in page_offsets(content_height(layout), options) {
        let page = raster::render(width, height, |canvas: &Canvas| {
            // 纸张是白底；内容裁到版心，再把整棵布局树按页偏移平移。
            canvas.clear(Color::WHITE);
            canvas.save();
            canvas.clip_rect(content, ClipOp::Intersect, true);
            canvas.translate((margin, margin - offset * scale));
            painter.paint(
                canvas,
                tree,
                styled,
                layout,
                &PaintOptions {
                    device_scale_factor: scale,
                    debug_boxes: false,
                    scrollbars: None,
                },
            );
            canvas.restore();
        })?;
        pages.push(page);
    }
    Ok(pages)
}

/// 一站式：打印样式 → 布局 → 分页光栅。
pub fn render(
    tree: &Tree,
    engine: &StyleEngine<'_>,
    options: &PrintOptions,
) -> Result<PrintDocument, PrintError> {
    let styled = print_styles(tree, engine, options);
    let mut text = TextEngine::new();
    let mut layout_engine = LayoutEngine::new();
    let layout = layout_engine.layout(
        tree,
        &styled,
        &LayoutOptions {
            viewport_width: options.content_width(),
            viewport_height: options.content_height(),
            device_scale: options.scale(),
        },
        &mut text,
    );
    let height = content_height(&layout);
    let pages = render_pages(tree, &styled, &layout, options)?;
    Ok(PrintDocument {
        pages,
        content_height: height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_regress::decode_png;
    use folio_style::computed::{BorderStyle, Display, Overflow};

    fn engine() -> StyleEngine<'static> {
        StyleEngine::new(folio_tokens::tokens(), &[folio_tokens::sheet()])
    }

    /// 带拖动条 / 主体 / 卡片 / 底栏 / toast 容器的最小应用外壳。
    fn chrome_tree() -> (Tree, [usize; 5]) {
        let mut tree = Tree::new();
        let root = tree.element("div");
        tree.class(root, "f-app");
        let dragbar = tree.element("div");
        tree.class(dragbar, "f-dragbar");
        let body = tree.element("div");
        tree.class(body, "f-body");
        let card = tree.element("div");
        tree.class(card, "f-card");
        let footer = tree.element("div");
        tree.class(footer, "f-footer");
        let toast = tree.element("div");
        tree.class(toast, "f-toast-wrap");
        tree.append(root, dragbar);
        tree.append(root, body);
        tree.append(body, card);
        tree.append(root, footer);
        tree.append(root, toast);
        tree.set_root(root);
        (tree, [dragbar, body, card, footer, toast])
    }

    #[test]
    fn print_media_hides_chrome_and_flattens_cards() {
        let (tree, [dragbar, body, card, footer, toast]) = chrome_tree();
        let engine = engine();
        let screen = engine.compute(&tree, &Environment::default());
        let print = print_styles(&tree, &engine, &PrintOptions::default());

        for id in [dragbar, footer, toast] {
            assert_ne!(screen[id].style.display, Display::None, "屏幕上应可见");
            assert_eq!(print[id].style.display, Display::None, "打印下应隐藏");
        }

        assert_eq!(screen[body].style.overflow_y, Overflow::Hidden);
        assert_eq!(print[body].style.overflow_x, Overflow::Visible);
        assert_eq!(print[body].style.overflow_y, Overflow::Visible);

        assert!(!screen[card].style.box_shadow.is_empty(), "屏幕上卡片有阴影");
        assert!(print[card].style.box_shadow.is_empty(), "打印下去掉阴影");
        assert_eq!(print[card].style.border_width.top, 1.0);
        assert_eq!(print[card].style.border_style.top, BorderStyle::Solid);
    }

    #[test]
    fn page_offsets_cover_content() {
        let options = PrintOptions {
            paper_width: 400.0,
            paper_height: 300.0,
            margin: 20.0,
            device_scale_factor: 1.0,
        };
        assert_eq!(options.content_width(), 360.0);
        assert_eq!(options.content_height(), 260.0);
        assert_eq!(page_offsets(0.0, &options), vec![0.0]);
        assert_eq!(page_offsets(260.0, &options), vec![0.0]);
        assert_eq!(page_offsets(261.0, &options), vec![0.0, 260.0]);
        assert_eq!(page_offsets(600.0, &options), vec![0.0, 260.0, 520.0]);
        // 非法输入不 panic。
        assert_eq!(page_offsets(f32::NAN, &options), vec![0.0]);
        assert_eq!(page_offsets(-5.0, &options), vec![0.0]);
    }

    #[test]
    fn tall_document_splits_into_pages() {
        let mut tree = Tree::new();
        let root = tree.element("div");
        tree.set_root(root);
        for index in 0..3u32 {
            let block = tree.element("div");
            tree.set_style(
                block,
                &format!("height: 200px; background-color: rgb({}, 0, 0)", 40 + index * 60),
            );
            tree.append(root, block);
        }

        let options = PrintOptions {
            paper_width: 400.0,
            paper_height: 300.0,
            margin: 20.0,
            device_scale_factor: 1.0,
        };
        let document = render(&tree, &engine(), &options).expect("打印渲染");
        assert!((document.content_height - 600.0).abs() < 0.5, "{}", document.content_height);
        assert_eq!(document.pages.len(), 3);
        for page in &document.pages {
            assert_eq!((page.width, page.height), (400, 300));
            assert_eq!(page.pixels.len(), 400 * 300 * 4);
        }
        assert_ne!(document.pages[0].pixels, document.pages[1].pixels, "相邻页内容应不同");
    }

    #[test]
    fn png_encoding_round_trips() {
        let page = raster::render(8, 4, |canvas| {
            canvas.clear(Color::WHITE);
        })
        .expect("光栅");
        let png = encode_png(&page).expect("编码");
        let decoded = decode_png(&png).expect("解码");
        assert_eq!((decoded.width, decoded.height), (8, 4));
        assert_eq!(&decoded.pixels[..4], &[255, 255, 255, 255]);
    }

    #[test]
    fn rejects_mismatched_pixel_buffers() {
        let page = Page {
            width: 2,
            height: 2,
            pixels: vec![0u8; 3],
        };
        assert!(encode_png(&page).is_err());
    }
}
