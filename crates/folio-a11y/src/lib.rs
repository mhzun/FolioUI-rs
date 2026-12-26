//! folio-a11y：UIA 无障碍。
//!
//! - [`role`]：角色映射（`role` 属性 → 标签 → FolioUI 组件类 → 兜底）；
//! - [`tree`]：从（源树、计算样式、布局、滚动、焦点）构建无障碍树；
//! - [`diff()`]：两次快照之间的变化，宿主据此决定是否 `UiaRaise*`；
//! - [`provider`]：UIA provider 与宿主接入（`WM_GETOBJECT`、事件上报）。

pub mod diff;
pub mod provider;
pub mod role;
pub mod tree;

pub use diff::{diff, A11yChange};
pub use provider::{
    handle_wm_getobject, node_provider, raise_event, raise_property_changed,
    raise_structure_changed, root_provider, source_provider, A11yActions, NoActions, ScrollStep,
};
pub use role::{role_of, Role};
pub use tree::{
    build, A11yInput, A11yNode, A11yTree, Checked, Patterns, RangeInfo, ScrollInfo,
    APPEND_RUNTIME_ID,
};

#[cfg(test)]
mod tests;
