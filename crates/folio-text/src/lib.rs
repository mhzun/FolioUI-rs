//! folio-text：文本引擎。
//!
//! 封装 SkParagraph，负责三件事：
//!
//! 1. **度量**：把 CSS 语义（字体栈、字重、行高、对齐）翻译成 SkParagraph 样式，
//!    并给出逐行行盒与基线。
//! 2. **绘制**：`TextLayout::paint`。
//! 3. **缓存**：以（文本、样式、宽度、对齐、最大行数）为键的 LRU，命中不重建 Paragraph。
//!
//! 行盒与基线口径：行高用 `TextStyle::set_height` + `set_half_leading(true)` 交给 SkParagraph
//! 计算，本 crate 读回 `LineMetrics::ascent/descent` 后自行堆叠行盒，并做第一行基线的整像素取整。
//! 详细原因见 `engine.rs` 顶部注释。

mod bitmap;
mod engine;
mod fallback;
mod fallback_data;
mod grapheme;
mod layout;
mod style;

#[cfg(test)]
mod tests;

pub use engine::TextEngine;
pub use layout::{TextLayout, TextLine};
pub use style::{parse_font_stack, LineHeight, TextAlign, TextStyleSpec};
