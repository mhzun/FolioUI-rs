//! folio-values：值类型叶子（无依赖）。
//!
//! 颜色 / 长度 / 阴影 / 渐变 / 变换 / 缓动的**类型定义、解析与插值规则**都收在这里，
//! 上层（folio-css / folio-style / folio-anim）只负责把 token 流变成字符串后调用解析函数，
//! 保证同一个值只有一份解析实现。
//!
//! 解析输入是 CSS 值字符串（`&str`），不依赖 folio-css 的 token 流，因此本 crate 可以
//! 作为依赖链的叶子。

pub mod color;
pub mod easing;
pub mod gradient;
pub mod length;
pub mod scan;
pub mod shadow;
pub mod transform;

pub use color::{parse_color, parse_color_from, Color, ColorValue};
pub use easing::{parse_easing, Easing};
pub use gradient::{parse_gradient, ColorStop, Gradient, GradientLine, StopPos};
pub use length::{parse_length, Length, LengthCtx, LengthExpr};
pub use scan::{split_top_level, Scanner};
pub use shadow::{lerp_shadows, parse_shadow, parse_shadow_list, Shadow};
pub use transform::{parse_transform, Affine, Transform, TransformFn};
