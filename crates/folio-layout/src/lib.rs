//! folio-layout：布局引擎（taffy 桥接 + 文本测量）。
//!
//! 输入是 [`folio_style::Tree`] 与每个节点的计算样式（[`folio_style::StyledNode`]），
//! 输出是 [`LayoutTree`]：每个生成盒子的节点一个 [`LayoutNode`]，
//! 所有坐标都是**视口绝对坐标**（不含任何滚动偏移）。
//!
//! ## 流程
//!
//! 1. **构建盒子树**（`tree`）：先序遍历源树。元素生成 `Element` 节点；`::before` / `::after`
//!    分别作为首个子节点 / 末个子节点；文本节点生成 `Text` 节点。`display: none` 的元素及其子树
//!    不生成节点；`display: contents` 的元素不生成节点，其子节点（含伪元素）按序接到父节点上。
//!    块容器在进入前先做一次 IFC 分类（`inline`）；只含可折叠空白的文本节点在块级格式化
//!    上下文（块级化 / flex / grid）里完全不参与布局。
//! 2. **映射样式**（`style_map`）：`ComputedStyle` → taffy `Style`。百分比原样交给 taffy
//!    （它按属性语义选基准），`calc()` 等表达式用 `LengthCtx` 求值，解析不了的退化为 auto。
//! 3. **taffy 布局**（`engine`）：文本叶子与 IFC 根通过 `compute_layout_with_measure` 的回调
//!    测量（`measure`），原子行内盒的 taffy 子树独立布局。
//! 4. **IFC 最终排版**（`inline`）：按最终内容盒宽度重排行盒，文本片段 / 行内盒片段各生成一个
//!    `LayoutNode` 追加到 `nodes` 末尾，原子行内盒只改位置。
//! 5. **绝对坐标**：把 taffy 的相对 `location` 沿「偏移父节点」累加。流内盒子的偏移父节点是父节点；
//!    绝对定位盒子的偏移父节点是它的包含块（最近的 positioned 祖先；`fixed` 与没有 positioned
//!    祖先的 `absolute` 以根为包含块），与 taffy 的 hoisted 语义一致。
//! 6. **最终排版**（`measure`）：非 IFC 的文本叶子用最终内容盒宽度与 `text-align` 再排一次，
//!    结果存进 [`LayoutNode::text`]。
//!
//! ## P2 明确不做（P3 / P7 补）
//!
//! - **块级外边距折叠**：本 crate 不做自己的折叠（taffy 的块布局自带一套规则，结果原样透出）；
//! - `float`；
//! - 表格 `display: table*`（按 block 处理）；
//! - `position: sticky` 的吸顶偏移不在布局里算（盒子留在流内，静态位置与 `static` 一致），
//!   由 [`sticky_offsets`] 按当前滚动量给出，绘制与命中时叠加。
//!
//! IFC 的已知简化见 `inline` 模块文档（`justify`、`sub` / `super`、行内盒的相对定位偏移等）。
//!
//! ## 其它约定
//!
//! - 布局坐标保持分数精度（关闭 taffy 的取整），与浏览器（Chromium 的 LayoutUnit）一致，绘制期再吸附；
//! - 滚动条不占位（`scrollbar_width = 0`），滚动内容尺寸由 [`LayoutNode::scroll_width`] /
//!   [`LayoutNode::scroll_height`] 给出；
//! - `index` 只记录**元素**自身的布局节点，文本节点与伪元素不在其中；
//! - 一个源文本节点 / 行内元素跨 N 个行盒就生成 N 个片段节点（`source` 相同），`index` 指向第一个片段。

mod engine;
mod inline;
mod measure;
pub mod scrollbar;
mod sticky;
mod style_map;
mod table;
mod tree;

#[cfg(test)]
mod tests;

use std::fmt;
use std::sync::OnceLock;

use folio_style::{ComputedStyle, NodeId, StyledNode};
use folio_text::TextLayout;

pub use engine::LayoutEngine;
pub use sticky::sticky_offsets;
pub use style_map::used_border_width;

/// 布局节点 id，等于 [`LayoutTree::nodes`] 的下标。
pub type LayoutId = usize;

/// 布局节点的种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutKind {
    /// 元素自身生成的盒子。
    Element,
    /// 文本节点。
    Text,
    /// 宿主的 `::before` 伪元素。
    Before,
    /// 宿主的 `::after` 伪元素。
    After,
    /// 宿主的 `::placeholder` 文本片段。
    Placeholder,
    /// `input[type=color]` 的 `::-webkit-color-swatch-wrapper`。
    SwatchWrapper,
    /// `input[type=color]` 的 `::-webkit-color-swatch`。
    Swatch,
}

/// 一个生成盒子的布局结果。
#[derive(Clone)]
pub struct LayoutNode {
    pub kind: LayoutKind,
    /// 源节点；`Before` / `After` 为其宿主元素。
    pub source: NodeId,
    pub parent: Option<LayoutId>,
    /// 按绘制顺序（先序）排列。
    pub children: Vec<LayoutId>,
    /// border box 原点（视口坐标，**不含任何滚动偏移**）。
    pub x: f32,
    pub y: f32,
    /// border box 尺寸。
    pub width: f32,
    pub height: f32,
    /// 内容盒原点与尺寸（视口坐标）。
    pub content_x: f32,
    pub content_y: f32,
    pub content_width: f32,
    pub content_height: f32,
    /// `[top, right, bottom, left]`，最终解析后的像素值。
    pub padding: [f32; 4],
    /// `[top, right, bottom, left]`，最终解析后的像素值。
    pub border: [f32; 4],
    /// 滚动内容尺寸（CSS `scrollWidth` / `scrollHeight`）：从 padding box 原点量到
    /// 「自身 padding box 边界」与「后代 border box 边界 + 末尾内边距」的较大者；
    /// 无溢出时等于 padding box 尺寸。
    pub scroll_width: f32,
    pub scroll_height: f32,
    /// 文本节点（及 `content` 为非空字符串的伪元素）的最终排版结果。
    pub text: Option<TextLayout>,
    /// 文本块左上角（视口坐标）；只有带文本的节点有意义。
    pub text_x: f32,
    pub text_y: f32,
    /// 首行基线相对 border box 顶部；只有带文本的节点有意义。
    pub baseline: Option<f32>,
}

impl LayoutNode {
    /// padding box 的 `(x, y, width, height)`（视口坐标，不含滚动偏移）。
    pub fn padding_rect(&self) -> (f32, f32, f32, f32) {
        (
            self.content_x - self.padding[3],
            self.content_y - self.padding[0],
            self.content_width + self.padding[3] + self.padding[1],
            self.content_height + self.padding[0] + self.padding[2],
        )
    }

    /// 可视尺寸（CSS `clientWidth` / `clientHeight`）。
    pub fn client_size(&self) -> (f32, f32) {
        let (_, _, width, height) = self.padding_rect();
        (width, height)
    }

    /// 可滚动范围（CSS `scrollWidth - clientWidth` / `scrollHeight - clientHeight`）。
    pub fn scroll_range(&self) -> (f32, f32) {
        let (client_width, client_height) = self.client_size();
        (
            (self.scroll_width - client_width).max(0.0),
            (self.scroll_height - client_height).max(0.0),
        )
    }
}

// `folio_text::TextLayout` 内部是 `Rc<Paragraph>`，无法派生 `Debug`，这里手写。
impl fmt::Debug for LayoutNode {    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LayoutNode")
            .field("kind", &self.kind)
            .field("source", &self.source)
            .field("parent", &self.parent)
            .field("children", &self.children)
            .field("x", &self.x)
            .field("y", &self.y)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("content_x", &self.content_x)
            .field("content_y", &self.content_y)
            .field("content_width", &self.content_width)
            .field("content_height", &self.content_height)
            .field("padding", &self.padding)
            .field("border", &self.border)
            .field("scroll_width", &self.scroll_width)
            .field("scroll_height", &self.scroll_height)
            .field(
                "text",
                &self
                    .text
                    .as_ref()
                    .map(|text| (text.width(), text.height(), text.lines().len())),
            )
            .field("text_x", &self.text_x)
            .field("text_y", &self.text_y)
            .field("baseline", &self.baseline)
            .finish()
    }
}

/// 一次布局的完整结果。
#[derive(Clone, Default)]
pub struct LayoutTree {
    /// 下标即 [`LayoutId`]。
    pub nodes: Vec<LayoutNode>,
    /// 根布局节点；源根不生成盒子（`display: none` / `contents`）时为 `None` 或第一个顶层盒子。
    pub root: Option<LayoutId>,
    /// 源 `NodeId` → 该元素自身的布局节点（`display: none` / `contents` 的元素为 `None`）。
    pub index: Vec<Option<LayoutId>>,
}

impl fmt::Debug for LayoutTree {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LayoutTree")
            .field("root", &self.root)
            .field("nodes", &self.nodes)
            .field("index", &self.index)
            .finish()
    }
}

/// 布局视口尺寸与设备像素比。
#[derive(Debug, Clone, Copy)]
pub struct LayoutOptions {
    pub viewport_width: f32,
    pub viewport_height: f32,
    /// 设备像素比：边框 / 轮廓宽度的使用值按它向下取整（至少 1 设备像素）。
    pub device_scale: f32,
}

/// 取布局节点对应的计算样式：`Element` / `Text` 用宿主 style，其余用对应伪元素 style。
///
/// 样式数组比源树短（数据不一致）时退化为默认样式，不 panic。
pub fn style_of<'a>(node: &LayoutNode, styled: &'a [StyledNode]) -> &'a ComputedStyle {
    let Some(entry) = styled.get(node.source) else {
        return default_style();
    };
    match node.kind {
        LayoutKind::Before => entry.before.as_deref().unwrap_or(&entry.style),
        LayoutKind::After => entry.after.as_deref().unwrap_or(&entry.style),
        LayoutKind::Placeholder => entry.placeholder.as_deref().unwrap_or(&entry.style),
        LayoutKind::SwatchWrapper => entry.swatch_wrapper.as_deref().unwrap_or(&entry.style),
        LayoutKind::Swatch => entry.swatch.as_deref().unwrap_or(&entry.style),
        LayoutKind::Element | LayoutKind::Text => &entry.style,
    }
}

/// 样式数组缺项时的兜底样式。
pub(crate) fn default_style() -> &'static ComputedStyle {
    static DEFAULT: OnceLock<ComputedStyle> = OnceLock::new();
    DEFAULT.get_or_init(ComputedStyle::default)
}
