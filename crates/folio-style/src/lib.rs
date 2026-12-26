//! folio-style：样式引擎。
//!
//! 输入是节点树（[`Tree`]）与样式表，输出是每个节点的计算样式（[`StyledNode`]）：
//! 规则索引 → 选择器匹配 → 层叠 → 自定义属性解析 → 继承 → 伪元素。

pub mod computed;
pub mod engine;
pub mod form;
pub mod index;
pub mod matcher;
pub mod tree;
pub mod ua;

pub use computed::{ComputedStyle, StyleCtx};
pub use engine::{Environment, Origin, StyleEngine, StyledNode};
pub use tree::{Node, NodeId, NodeKind, State, Tree};
