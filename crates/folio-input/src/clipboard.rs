//! 剪贴板：宿主接口 + 内存实现。
//!
//! 等价原版 `Folio.copy(text)`：把文本写进系统剪贴板并返回是否成功。
//! 原版有两条路径（`navigator.clipboard.writeText`，失败再用隐藏 `<textarea>` +
//! `execCommand('copy')` 兜底）；原生实现只有一条——直接写 Win32 剪贴板，
//! 由运行时提供 [`Clipboard`] 实现（见 `folio-runtime`）。

/// 宿主剪贴板接口。
pub trait Clipboard {
    /// 写入文本；成功返回 `true`。
    fn write_text(&mut self, text: &str) -> bool;
    /// 读出文本；剪贴板里没有文本时返回 `None`。
    fn read_text(&self) -> Option<String>;
}

/// 等价 `Folio.copy(text)`：写系统剪贴板，返回是否成功。
pub fn copy(clipboard: &mut impl Clipboard, text: &str) -> bool {
    clipboard.write_text(text)
}

/// 内存剪贴板（测试与离屏渲染用）。
#[derive(Debug, Default, Clone)]
pub struct MemoryClipboard {
    text: Option<String>,
}

impl MemoryClipboard {
    /// 空剪贴板。
    pub fn new() -> Self {
        Self::default()
    }

    /// 当前文本。
    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }
}

impl Clipboard for MemoryClipboard {
    fn write_text(&mut self, text: &str) -> bool {
        self.text = Some(text.to_string());
        true
    }

    fn read_text(&self) -> Option<String> {
        self.text.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_writes_and_reads_back() {
        let mut clipboard = MemoryClipboard::new();
        assert_eq!(clipboard.read_text(), None);
        assert!(copy(&mut clipboard, "vless://uuid@host:443"));
        assert_eq!(clipboard.text(), Some("vless://uuid@host:443"));
        assert_eq!(clipboard.read_text().as_deref(), Some("vless://uuid@host:443"));
    }

    #[test]
    fn copy_overwrites_previous_text() {
        let mut clipboard = MemoryClipboard::new();
        copy(&mut clipboard, "第一段");
        copy(&mut clipboard, "第二段");
        assert_eq!(clipboard.text(), Some("第二段"));
    }
}
