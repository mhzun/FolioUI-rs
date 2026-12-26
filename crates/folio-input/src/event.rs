//! 输入事件：指针、滚轮、键盘、文本、IME、剪贴板。
//!
//! 事件是"已经由宿主解释过"的值：坐标是视口像素，文本是已确认的字符串，
//! IME 的组合串由宿主给出（`CompositionUpdate`）。

/// 修饰键。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
}

impl Modifiers {
    pub const NONE: Modifiers = Modifiers {
        ctrl: false,
        shift: false,
        alt: false,
        meta: false,
    };

    pub fn ctrl() -> Self {
        Self {
            ctrl: true,
            ..Self::NONE
        }
    }

    pub fn shift() -> Self {
        Self {
            shift: true,
            ..Self::NONE
        }
    }

    /// 平台无关的"主修饰键"（Windows / Linux 是 Ctrl，macOS 是 Meta）。
    pub fn primary(&self) -> bool {
        self.ctrl || self.meta
    }
}

/// 指针按键。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerButton {
    Primary,
    Secondary,
    Middle,
}

/// 键盘按键（已归一化：字符键走 [`Key::Char`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Tab,
    Escape,
    Backspace,
    Delete,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowDown,
    Home,
    End,
    PageUp,
    PageDown,
}

/// 输入事件。
#[derive(Debug, Clone, PartialEq)]
pub enum InputEvent {
    /// 指针移动（视口坐标）。
    PointerMove { x: f32, y: f32 },
    PointerDown {
        x: f32,
        y: f32,
        button: PointerButton,
        modifiers: Modifiers,
    },
    PointerUp {
        x: f32,
        y: f32,
        button: PointerButton,
    },
    /// 指针离开窗口。
    PointerLeave,
    /// 滚轮（`dx` / `dy` 为像素增量，正值向右 / 向下）。
    Wheel { x: f32, y: f32, dx: f32, dy: f32 },
    KeyDown {
        key: Key,
        modifiers: Modifiers,
        repeat: bool,
    },
    KeyUp { key: Key, modifiers: Modifiers },
    /// 已确认的文本输入（含 IME 提交）。
    Text(String),
    /// IME 开始组合。
    CompositionStart,
    /// IME 组合串更新（`cursor` 是组合串内的光标字节偏移）。
    CompositionUpdate { text: String, cursor: usize },
    /// IME 提交（`text` 为空表示取消）。
    CompositionEnd { text: String },
    /// 剪贴板：复制 / 剪切 / 粘贴。
    Copy,
    Cut,
    Paste(String),
    /// 窗口获得 / 失去焦点。
    FocusIn,
    FocusOut,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_helpers() {
        assert!(Modifiers::ctrl().ctrl);
        assert!(Modifiers::ctrl().primary());
        assert!(!Modifiers::shift().primary());
        assert_eq!(Modifiers::default(), Modifiers::NONE);
        let both = Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::NONE
        };
        assert!(both.ctrl && both.shift && !both.alt && !both.meta);
    }

    #[test]
    fn events_are_comparable() {
        let a = InputEvent::PointerMove { x: 1.0, y: 2.0 };
        let b = InputEvent::PointerMove { x: 1.0, y: 2.0 };
        assert_eq!(a, b);
        assert_ne!(a, InputEvent::PointerLeave);
        assert_eq!(
            InputEvent::Text("中".into()),
            InputEvent::Text("中".into())
        );
    }
}
