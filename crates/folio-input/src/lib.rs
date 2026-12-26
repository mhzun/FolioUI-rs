//! folio-input：FolioUI 输入层。
//!
//! - [`event`]：指针、滚轮、键盘、文本、IME、剪贴板事件；
//! - [`hit`]：命中测试（含滚动偏移与裁剪）；
//! - [`focus`]：可聚焦判定与 Tab 顺序；
//! - [`scroll`]：滚动偏移、滚轮、边界钳制；
//! - [`editing`]：光标、选区、输入 / 删除、IME 组合、剪贴板；
//! - [`clipboard`]：宿主剪贴板接口（等价 `Folio.copy`）；
//! - [`colorpicker`]：`input[type=color]` 的颜色值与系统取色对话框；
//! - [`session`]：把事件变成状态变化（hover / active / focus / 控件激活）。

pub mod clipboard;
pub mod colorpicker;
pub mod editing;
pub mod event;
pub mod focus;
pub mod hit;
pub mod scroll;
pub mod scrollbar;
pub mod session;

pub use clipboard::{copy, Clipboard, MemoryClipboard};
pub use colorpicker::{
    apply_color, color_to_colorref, colorref_to_color, current_color, format_hex, parse_hex, Rgb,
};
#[cfg(windows)]
pub use colorpicker::pick_color;
pub use editing::{Composition, TextEditing};
pub use event::{InputEvent, Key, Modifiers, PointerButton};
pub use focus::{is_focusable, is_tabbable, next_focus, tab_order};
pub use hit::{find_in_chain, hit_chain, hit_test};
pub use scroll::ScrollState;
pub use scrollbar::scrollbar_at;
pub use session::{
    editable_text, init_collapse, init_tabs, is_editable, set_editable_text, Effects, Session,
};
