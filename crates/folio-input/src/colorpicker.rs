//! 原生取色器：`input[type=color]` 的值解析、格式化与系统取色对话框。
//!
//! 颜色值统一用 8 位 RGB（[`Rgb`]）；Win32 的 `COLORREF` 是 `0x00BBGGRR`，
//! 两者互转是纯函数，可以脱离窗口单测。

use folio_style::{NodeId, Tree};

/// 8 位 RGB 颜色。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    /// 黑色（`input[type=color]` 的缺省值）。
    pub const BLACK: Self = Self::new(0, 0, 0);

    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

/// 一个十六进制数字的数值。
fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// 解析 `#rgb` / `#rrggbb` / `rrggbb`（大小写不敏感）；非法返回 `None`。
pub fn parse_hex(text: &str) -> Option<Rgb> {
    let text = text.trim();
    let digits = text.strip_prefix('#').unwrap_or(text);
    let bytes = digits.as_bytes();
    match bytes.len() {
        3 => {
            let r = hex_digit(bytes[0])?;
            let g = hex_digit(bytes[1])?;
            let b = hex_digit(bytes[2])?;
            // `#abc` 等价于 `#aabbcc`。
            Some(Rgb::new(r * 17, g * 17, b * 17))
        }
        6 => {
            let pair = |index: usize| -> Option<u8> {
                Some(hex_digit(bytes[index])? * 16 + hex_digit(bytes[index + 1])?)
            };
            Some(Rgb::new(pair(0)?, pair(2)?, pair(4)?))
        }
        _ => None,
    }
}

/// 格式化成 `#rrggbb`（小写，与浏览器 `input[type=color].value` 一致）。
pub fn format_hex(color: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
}

/// RGB → Win32 `COLORREF`（`0x00BBGGRR`）。
pub fn color_to_colorref(color: Rgb) -> u32 {
    u32::from(color.r) | (u32::from(color.g) << 8) | (u32::from(color.b) << 16)
}

/// Win32 `COLORREF` → RGB（高 8 位丢弃）。
pub fn colorref_to_color(value: u32) -> Rgb {
    Rgb::new(
        (value & 0xFF) as u8,
        ((value >> 8) & 0xFF) as u8,
        ((value >> 16) & 0xFF) as u8,
    )
}

/// 取色器当前值（`value` 属性；缺失或非法时为黑色）。
pub fn current_color(tree: &Tree, node: NodeId) -> Rgb {
    if node >= tree.len() {
        return Rgb::BLACK;
    }
    tree.attr(node, "value")
        .and_then(parse_hex)
        .unwrap_or(Rgb::BLACK)
}

/// 把颜色写回 `value` 属性；返回是否真的改了值。
pub fn apply_color(tree: &mut Tree, node: NodeId, color: Rgb) -> bool {
    if node >= tree.len() {
        return false;
    }
    let next = format_hex(color);
    if tree.attr(node, "value") == Some(next.as_str()) {
        return false;
    }
    tree.set_attr(node, "value", &next);
    true
}

/// 弹出系统取色对话框；用户取消时返回 `None`。
///
/// `owner` 是宿主窗口句柄（`0` 表示无宿主窗口）。
#[cfg(windows)]
pub fn pick_color(owner: isize, initial: Rgb) -> Option<Rgb> {
    use windows::Win32::Foundation::{COLORREF, HWND};
    use windows::Win32::UI::Controls::Dialogs::{
        ChooseColorW, CHOOSECOLORW, CC_ANYCOLOR, CC_FULLOPEN, CC_RGBINIT,
    };

    let mut custom = [COLORREF(0); 16];
    let mut params = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: HWND(owner as *mut core::ffi::c_void),
        rgbResult: COLORREF(color_to_colorref(initial)),
        lpCustColors: custom.as_mut_ptr(),
        Flags: CC_RGBINIT | CC_FULLOPEN | CC_ANYCOLOR,
        ..CHOOSECOLORW::default()
    };
    // SAFETY: 参数结构按 `CHOOSECOLORW` 的约定填好，自定义颜色数组在调用期间存活。
    let accepted = unsafe { ChooseColorW(&mut params) };
    accepted.as_bool().then(|| colorref_to_color(params.rgbResult.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_short_and_long_hex() {
        assert_eq!(parse_hex("#dc6a12"), Some(Rgb::new(220, 106, 18)));
        assert_eq!(parse_hex("dc6a12"), Some(Rgb::new(220, 106, 18)));
        assert_eq!(parse_hex("  #DC6A12  "), Some(Rgb::new(220, 106, 18)));
        assert_eq!(parse_hex("#abc"), Some(Rgb::new(170, 187, 204)));
        assert_eq!(parse_hex("#000"), Some(Rgb::BLACK));
        assert_eq!(parse_hex("#ffffff"), Some(Rgb::new(255, 255, 255)));
    }

    #[test]
    fn rejects_malformed_hex() {
        for text in ["", "#", "12", "#12345", "#1234567", "#gggggg", "#12345g", "xyz", "#-12"] {
            assert_eq!(parse_hex(text), None, "{text:?}");
        }
    }

    #[test]
    fn hex_round_trips() {
        let color = Rgb::new(220, 106, 18);
        assert_eq!(format_hex(color), "#dc6a12");
        assert_eq!(parse_hex(&format_hex(color)), Some(color));
    }

    #[test]
    fn colorref_round_trips() {
        let color = Rgb::new(220, 106, 18);
        assert_eq!(color_to_colorref(color), 0x0012_6ADC);
        assert_eq!(colorref_to_color(0x0012_6ADC), color);
        assert_eq!(color_to_colorref(Rgb::BLACK), 0);
        assert_eq!(colorref_to_color(0x00FF_FFFF), Rgb::new(255, 255, 255));
    }

    #[test]
    fn reads_and_writes_value_attribute() {
        let mut tree = Tree::new();
        let input = tree.element("input");
        tree.set_attr(input, "type", "color");
        assert_eq!(current_color(&tree, input), Rgb::BLACK, "没有 value 时是黑色");

        tree.set_attr(input, "value", "#dc6a12");
        assert_eq!(current_color(&tree, input), Rgb::new(220, 106, 18));

        assert!(apply_color(&mut tree, input, Rgb::new(59, 130, 246)));
        assert_eq!(tree.attr(input, "value"), Some("#3b82f6"));
        assert!(!apply_color(&mut tree, input, Rgb::new(59, 130, 246)), "同值不重复写");

        // 越界 id 不 panic。
        let beyond = tree.len() + 4;
        assert_eq!(current_color(&tree, beyond), Rgb::BLACK);
        assert!(!apply_color(&mut tree, beyond, Rgb::BLACK));
    }
}
