//! 文本编辑：光标、选区、输入 / 删除、IME 组合、剪贴板。
//!
//! 偏移一律是 **UTF-8 字节偏移**，且总是落在字符边界上。

use std::borrow::Cow;

/// IME 组合串（未提交）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Composition {
    /// 组合串。
    pub text: String,
    /// 组合串内的光标字节偏移。
    pub cursor: usize,
}

/// 可编辑元素的编辑状态。
#[derive(Debug, Clone, Default)]
pub struct TextEditing {
    text: String,
    caret: usize,
    anchor: usize,
    composition: Option<Composition>,
}

impl TextEditing {
    /// 以初始文本创建（光标在末尾）。
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        let caret = text.len();
        Self {
            text,
            caret,
            anchor: caret,
            composition: None,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// 光标位置（字节偏移）。
    pub fn caret(&self) -> usize {
        self.caret
    }

    /// 选区锚点（字节偏移）。
    pub fn anchor(&self) -> usize {
        self.anchor
    }

    /// 选区 `(start, end)`，升序。
    pub fn selection(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    pub fn has_selection(&self) -> bool {
        self.caret != self.anchor
    }

    pub fn selected_text(&self) -> &str {
        let (start, end) = self.selection();
        &self.text[start..end]
    }

    pub fn composition(&self) -> Option<&Composition> {
        self.composition.as_ref()
    }

    pub fn is_composing(&self) -> bool {
        self.composition.is_some()
    }

    /// 屏幕上显示的文本（组合串插在光标处）。
    pub fn displayed_text(&self) -> Cow<'_, str> {
        match &self.composition {
            None => Cow::Borrowed(&self.text),
            Some(composition) => {
                let mut out = String::with_capacity(self.text.len() + composition.text.len());
                out.push_str(&self.text[..self.caret]);
                out.push_str(&composition.text);
                out.push_str(&self.text[self.caret..]);
                Cow::Owned(out)
            }
        }
    }

    /// 显示用的光标位置（组合期间 = 文本光标 + 组合串内光标）。
    pub fn displayed_caret(&self) -> usize {
        match &self.composition {
            None => self.caret,
            Some(composition) => self.caret + composition.cursor.min(composition.text.len()),
        }
    }

    /// 整体替换文本（与 DOM 同步时用），光标落在末尾。
    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.caret = self.text.len();
        self.anchor = self.caret;
        self.composition = None;
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.text.len();
    }

    /// 设置光标；`extend` 为真时保留锚点（扩展选区）。
    pub fn set_caret(&mut self, offset: usize, extend: bool) {
        let offset = clamp_boundary(&self.text, offset);
        self.caret = offset;
        if !extend {
            self.anchor = offset;
        }
    }

    pub fn move_left(&mut self, extend: bool) {
        let target = if !extend && self.has_selection() {
            self.selection().0
        } else {
            prev_boundary(&self.text, self.caret)
        };
        self.set_caret(target, extend);
    }

    pub fn move_right(&mut self, extend: bool) {
        let target = if !extend && self.has_selection() {
            self.selection().1
        } else {
            next_boundary(&self.text, self.caret)
        };
        self.set_caret(target, extend);
    }

    pub fn move_home(&mut self, extend: bool) {
        let target = line_start(&self.text, self.caret);
        self.set_caret(target, extend);
    }

    pub fn move_end(&mut self, extend: bool) {
        let target = line_end(&self.text, self.caret);
        self.set_caret(target, extend);
    }

    /// 在光标处插入文本（替换选区）。
    pub fn insert(&mut self, text: &str) {
        self.delete_selection();
        self.text.insert_str(self.caret, text);
        self.caret += text.len();
        self.anchor = self.caret;
    }

    /// 退格：删选区，否则删光标前一个字符。
    pub fn delete_backward(&mut self) {
        if self.delete_selection() {
            return;
        }
        let start = prev_boundary(&self.text, self.caret);
        if start == self.caret {
            return;
        }
        self.text.replace_range(start..self.caret, "");
        self.caret = start;
        self.anchor = start;
    }

    /// Delete：删选区，否则删光标后一个字符。
    pub fn delete_forward(&mut self) {
        if self.delete_selection() {
            return;
        }
        let end = next_boundary(&self.text, self.caret);
        if end == self.caret {
            return;
        }
        self.text.replace_range(self.caret..end, "");
        self.anchor = self.caret;
    }

    /// 删除选区；没有选区时返回 `false`。
    pub fn delete_selection(&mut self) -> bool {
        if !self.has_selection() {
            return false;
        }
        let (start, end) = self.selection();
        self.text.replace_range(start..end, "");
        self.caret = start;
        self.anchor = start;
        true
    }

    /// 复制：返回选区文本。
    pub fn copy(&self) -> Option<String> {
        self.has_selection()
            .then(|| self.selected_text().to_string())
    }

    /// 剪切：返回选区文本并删除它。
    pub fn cut(&mut self) -> Option<String> {
        let text = self.copy()?;
        self.delete_selection();
        Some(text)
    }

    /// 粘贴：替换选区。
    pub fn paste(&mut self, text: &str) {
        self.insert(text);
    }

    /// IME 开始组合（先清掉选区）。
    pub fn composition_start(&mut self) {
        self.delete_selection();
        self.composition = Some(Composition {
            text: String::new(),
            cursor: 0,
        });
    }

    /// IME 组合串更新。
    pub fn composition_update(&mut self, text: &str, cursor: usize) {
        self.composition = Some(Composition {
            text: text.to_string(),
            cursor: clamp_boundary(text, cursor),
        });
    }

    /// IME 提交（`text` 为空表示取消）。
    pub fn composition_end(&mut self, text: &str) {
        self.composition = None;
        if !text.is_empty() {
            self.insert(text);
        }
    }
}

fn clamp_boundary(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

fn prev_boundary(text: &str, offset: usize) -> usize {
    if offset == 0 {
        return 0;
    }
    clamp_boundary(text, offset - 1)
}

fn next_boundary(text: &str, offset: usize) -> usize {
    if offset >= text.len() {
        return text.len();
    }
    let mut index = offset + 1;
    while index < text.len() && !text.is_char_boundary(index) {
        index += 1;
    }
    index
}

fn line_start(text: &str, offset: usize) -> usize {
    text[..offset].rfind('\n').map_or(0, |index| index + 1)
}

fn line_end(text: &str, offset: usize) -> usize {
    text[offset..]
        .find('\n')
        .map_or(text.len(), |index| offset + index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_and_delete() {
        let mut editing = TextEditing::new("");
        editing.insert("你好");
        assert_eq!(editing.text(), "你好");
        assert_eq!(editing.caret(), 6);
        editing.insert("世界");
        assert_eq!(editing.text(), "你好世界");
        editing.delete_backward();
        assert_eq!(editing.text(), "你好世");
        editing.move_home(false);
        editing.delete_forward();
        assert_eq!(editing.text(), "好世");
        assert_eq!(editing.caret(), 0);
    }

    #[test]
    fn selection_and_clipboard() {
        let mut editing = TextEditing::new("hello world");
        editing.set_caret(0, false);
        editing.set_caret(5, true);
        assert!(editing.has_selection());
        assert_eq!(editing.selected_text(), "hello");
        assert_eq!(editing.copy().as_deref(), Some("hello"));
        assert_eq!(editing.cut().as_deref(), Some("hello"));
        assert_eq!(editing.text(), " world");
        editing.paste("HELLO");
        assert_eq!(editing.text(), "HELLO world");
        assert!(!editing.has_selection());
        editing.select_all();
        assert_eq!(editing.selection(), (0, 11));
    }

    #[test]
    fn caret_moves_over_multibyte_characters() {
        // "a中b"：a 占 1 字节，中 占 3 字节，b 占 1 字节 → 边界在 0 / 1 / 4 / 5
        let mut editing = TextEditing::new("a中b");
        editing.move_left(false);
        assert_eq!(editing.caret(), 4);
        editing.move_left(false);
        assert_eq!(editing.caret(), 1);
        editing.move_right(false);
        assert_eq!(editing.caret(), 4);
        editing.set_caret(2, false);
        // 落在字符中间时向前对齐到边界
        assert_eq!(editing.caret(), 1);
    }

    #[test]
    fn home_and_end_respect_lines() {
        // "第一行\n第二行"：第一行 9 字节，换行在 9..10，第二行从 10 开始
        let mut editing = TextEditing::new("第一行\n第二行");
        editing.set_caret(10, false);
        editing.move_home(false);
        assert_eq!(editing.caret(), 10);
        editing.move_end(false);
        assert_eq!(editing.caret(), editing.text().len());
        editing.set_caret(3, false);
        editing.move_end(false);
        assert_eq!(editing.caret(), 9, "行尾在换行符之前");
    }

    #[test]
    fn ime_composition_then_commit() {
        let mut editing = TextEditing::new("前缀");
        editing.composition_start();
        editing.composition_update("zhong", 5);
        assert!(editing.is_composing());
        assert_eq!(editing.displayed_text(), "前缀zhong");
        assert_eq!(editing.displayed_caret(), 6 + 5);
        // 组合期间文本本身不变
        assert_eq!(editing.text(), "前缀");
        editing.composition_update("中", 3);
        assert_eq!(editing.displayed_text(), "前缀中");
        editing.composition_end("中");
        assert!(!editing.is_composing());
        assert_eq!(editing.text(), "前缀中");
        assert_eq!(editing.caret(), 9);
    }

    #[test]
    fn ime_cancel_keeps_text() {
        let mut editing = TextEditing::new("abc");
        editing.composition_start();
        editing.composition_update("x", 1);
        editing.composition_end("");
        assert_eq!(editing.text(), "abc");
        assert!(!editing.is_composing());
    }

    #[test]
    fn composition_replaces_selection() {
        let mut editing = TextEditing::new("hello");
        editing.select_all();
        editing.composition_start();
        assert_eq!(editing.text(), "");
        editing.composition_end("世界");
        assert_eq!(editing.text(), "世界");
    }
}
