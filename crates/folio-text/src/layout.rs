//! 排版结果：`TextLayout` / `TextLine`。

use std::rc::Rc;

use skia_safe::textlayout::Paragraph;

/// 单行的度量（坐标相对文本块左上角）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextLine {
    /// 行盒左边缘（对齐后的偏移；`text-align: right` 时不为 0）。
    pub x: f32,
    /// 行盒顶部。
    pub top: f32,
    /// 行盒高度。
    pub height: f32,
    /// 基线（相对文本块顶部；启用基线取整时已含取整偏移）。
    pub baseline: f32,
    /// 该行内容宽度。
    pub width: f32,
    /// 行首字节下标。
    pub start: usize,
    /// 行尾字节下标。
    pub end: usize,
}

/// 单行的绘制项：独立段落 + 目标基线。
pub(crate) struct LinePaint {
    pub(crate) paragraph: Paragraph,
    pub(crate) x: f32,
    /// 目标基线（相对文本块顶部）。
    pub(crate) baseline: f32,
    /// 该段落自身的 alphabetic baseline（段落原点到基线的距离）。
    pub(crate) para_baseline: f32,
}

/// 排版结果的共享内部（`Rc` 保证 `TextLayout` 克隆廉价）。
pub(crate) struct LayoutInner {
    pub(crate) text: String,
    pub(crate) lines: Vec<TextLine>,
    pub(crate) paints: Vec<LinePaint>,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) baseline: f32,
}

/// 一段排版好的文本：可度量、可绘制，克隆只增加一个引用计数。
#[derive(Clone)]
pub struct TextLayout {
    pub(crate) inner: Rc<LayoutInner>,
}

impl TextLayout {
    /// 最长行宽度。
    pub fn width(&self) -> f32 {
        self.inner.width
    }

    /// 行盒总高。
    pub fn height(&self) -> f32 {
        self.inner.height
    }

    /// 第一行基线（相对顶部）。
    pub fn baseline(&self) -> f32 {
        self.inner.baseline
    }

    /// 各行度量。
    pub fn lines(&self) -> &[TextLine] {
        &self.inner.lines
    }

    /// 实际排版的文本（省略号截断后与输入不同）。
    pub fn text(&self) -> &str {
        &self.inner.text
    }

    /// 以 `(x, y)` 为文本块左上角绘制。
    ///
    /// 每行基线在绘制时吸附到整像素（与 Chromium 的绘制期取整一致），
    /// 因此实际基线与 [`TextLine::baseline`] 最多相差半个像素。
    pub fn paint(&self, canvas: &skia_safe::Canvas, x: f32, y: f32) {
        for paint in &self.inner.paints {
            let baseline = (y + paint.baseline).round();
            paint
                .paragraph
                .paint(canvas, (x + paint.x, baseline - paint.para_baseline));
        }
    }
}
