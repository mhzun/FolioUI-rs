//! 快照差分：把两次无障碍树之间的变化翻译成要通知 UIA 的事件。
//!
//! 纯数据层，宿主据此决定是否 `UiaRaise*`（见 [`crate::provider`]）。

use folio_style::NodeId;

use crate::tree::{A11yTree, Checked};

/// 两次快照之间的一处变化。
#[derive(Debug, Clone, PartialEq)]
pub enum A11yChange {
    /// 新增节点。
    Added { source: NodeId },
    /// 移除节点。
    Removed { source: NodeId },
    Name { source: NodeId, old: String, new: String },
    Value {
        source: NodeId,
        old: Option<String>,
        new: Option<String>,
    },
    Enabled { source: NodeId, old: bool, new: bool },
    Checked {
        source: NodeId,
        old: Option<Checked>,
        new: Option<Checked>,
    },
    Selected { source: NodeId, old: bool, new: bool },
    Expanded {
        source: NodeId,
        old: Option<bool>,
        new: Option<bool>,
    },
    /// 焦点迁移。
    Focus {
        old: Option<NodeId>,
        new: Option<NodeId>,
    },
}

/// 计算两次快照之间的变化（新增 / 移除 / 名称 / 值 / 状态 / 焦点）。
pub fn diff(old: &A11yTree, new: &A11yTree) -> Vec<A11yChange> {
    let mut changes = Vec::new();
    for (source, slot) in new.index.iter().enumerate() {
        let Some(index) = *slot else {
            continue;
        };
        let node = &new.nodes[index];
        let Some(previous) = old.index.get(source).copied().flatten() else {
            changes.push(A11yChange::Added { source });
            continue;
        };
        let before = &old.nodes[previous];
        if before.name != node.name {
            changes.push(A11yChange::Name {
                source,
                old: before.name.clone(),
                new: node.name.clone(),
            });
        }
        if before.value != node.value {
            changes.push(A11yChange::Value {
                source,
                old: before.value.clone(),
                new: node.value.clone(),
            });
        }
        if before.enabled != node.enabled {
            changes.push(A11yChange::Enabled {
                source,
                old: before.enabled,
                new: node.enabled,
            });
        }
        if before.checked != node.checked {
            changes.push(A11yChange::Checked {
                source,
                old: before.checked,
                new: node.checked,
            });
        }
        if before.selected != node.selected {
            changes.push(A11yChange::Selected {
                source,
                old: before.selected,
                new: node.selected,
            });
        }
        if before.expanded != node.expanded {
            changes.push(A11yChange::Expanded {
                source,
                old: before.expanded,
                new: node.expanded,
            });
        }
    }
    for (source, slot) in old.index.iter().enumerate() {
        if slot.is_some() && new.index.get(source).copied().flatten().is_none() {
            changes.push(A11yChange::Removed { source });
        }
    }
    let (old_focus, new_focus) = (old.focused_source(), new.focused_source());
    if old_focus != new_focus {
        changes.push(A11yChange::Focus {
            old: old_focus,
            new: new_focus,
        });
    }
    changes
}
