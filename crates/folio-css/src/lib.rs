//! folio-css：FolioUI 所需 CSS 子集的词法 / 语法 / 值解析。
//!
//! 设计原则：**值保持 token 形态**，由上层（样式引擎）在完成 `var()` 替换与简写展开
//! 之后再解析成具体类型。这样 `var(--x)` 这类"类型未知"的值不会被提前误判，
//! 也与 CSS 规范"含 `var()` 的简写必须在替换之后才能展开"的要求一致。

pub mod keyframes;
pub mod lexer;
pub mod media;
pub mod parser;
pub mod selector;
pub mod shorthand;
pub mod util;
pub mod value;

pub use keyframes::KeyframeTable;
pub use lexer::{tokenize, Spanned, Token};
pub use media::{parse_media_list, MediaQuery};
pub use parser::{
    parse_declaration_list, parse_stylesheet, Declaration, KeyframeBlock, KeyframeSelector,
    Keyframes, ParseError, Rule, Stylesheet,
};
pub use selector::{
    AttrOp, AttributeSelector, Combinator, Compound, PseudoClass, PseudoElement, Selector,
    Specificity,
};
pub use shorthand::{expand, is_shorthand, longhands};
pub use util::{function_inner, split_commas, split_whitespace, strip_ws, to_text};
pub use value::{
    eval_number, parse_angle, parse_color, parse_easing, parse_gradient, parse_shadow_list,
    parse_time, parse_transform, subst_var, CalcCtx, ColorValue, Rgba, VarError,
};
