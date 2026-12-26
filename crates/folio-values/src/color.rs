//! 颜色：`#rgb` / `#rrggbb` / `#rrggbbaa`、`rgb()` / `rgba()`（逗号或空格+斜杠语法）、
//! `transparent`、`currentColor`。

use crate::scan::Scanner;

/// sRGB 颜色，alpha 用 0..1。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Color = Color::new(0, 0, 0, 0.0);

    pub const fn new(r: u8, g: u8, b: u8, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::new(r, g, b, 1.0)
    }

    /// 0xAARRGGBB。
    pub fn to_argb(&self) -> u32 {
        let a = (self.a.clamp(0.0, 1.0) * 255.0).round() as u32;
        (a << 24) | ((self.r as u32) << 16) | ((self.g as u32) << 8) | self.b as u32
    }

    /// 预乘 alpha 的 `[r, g, b, a]`（r/g/b 仍是 0..255 量纲）。
    pub fn premultiplied(&self) -> [f32; 4] {
        let a = self.a.clamp(0.0, 1.0);
        [
            self.r as f32 * a,
            self.g as f32 * a,
            self.b as f32 * a,
            a,
        ]
    }

    /// 按预乘 sRGB 插值（与 CSS 颜色插值一致，避免半透明中间色发灰）。
    pub fn lerp(a: Color, b: Color, t: f32) -> Color {
        let t = t.clamp(0.0, 1.0);
        let pa = a.premultiplied();
        let pb = b.premultiplied();
        let mix = |x: f32, y: f32| x + (y - x) * t;
        let alpha = mix(pa[3], pb[3]);
        if alpha <= f32::EPSILON {
            return Color::TRANSPARENT;
        }
        let un = |v: f32| (v / alpha).round().clamp(0.0, 255.0) as u8;
        Color::new(
            un(mix(pa[0], pb[0])),
            un(mix(pa[1], pb[1])),
            un(mix(pa[2], pb[2])),
            alpha,
        )
    }
}

/// 颜色值：具体颜色或 `currentColor`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColorValue {
    Rgba(Color),
    CurrentColor,
}

impl ColorValue {
    pub fn rgba(&self) -> Option<Color> {
        match self {
            ColorValue::Rgba(c) => Some(*c),
            ColorValue::CurrentColor => None,
        }
    }

    /// `currentColor` 用给定颜色替换。
    pub fn resolve(&self, current: Color) -> Color {
        match self {
            ColorValue::Rgba(c) => *c,
            ColorValue::CurrentColor => current,
        }
    }
}

/// 解析整个字符串必须恰好是一个颜色。
pub fn parse_color(src: &str) -> Option<ColorValue> {
    let mut s = Scanner::new(src);
    let value = parse_color_from(&mut s)?;
    s.skip_ws();
    if !s.is_eof() {
        return None;
    }
    Some(value)
}

/// 从扫描器当前位置读取一个颜色（成功时消费输入，失败时不保证回退）。
pub fn parse_color_from(s: &mut Scanner<'_>) -> Option<ColorValue> {
    s.skip_ws();
    if s.peek() == Some('#') {
        let hex = s.hash()?;
        return parse_hex(hex).map(ColorValue::Rgba);
    }
    let save = s.pos();
    match s.function() {
        Some((name, inner)) => {
            if name.eq_ignore_ascii_case("rgb") || name.eq_ignore_ascii_case("rgba") {
                return parse_rgb_args(inner).map(ColorValue::Rgba);
            }
            s.set_pos(save);
            return None;
        }
        // function() 失败时已经吃掉了函数名，这里必须回退才能继续按关键字解析
        None => s.set_pos(save),
    }
    let word = s.ident()?;
    if word.eq_ignore_ascii_case("transparent") {
        Some(ColorValue::Rgba(Color::TRANSPARENT))
    } else if word.eq_ignore_ascii_case("currentcolor") {
        Some(ColorValue::CurrentColor)
    } else {
        s.set_pos(save);
        None
    }
}

fn parse_hex(text: &str) -> Option<Color> {
    let bytes = text.as_bytes();
    if !bytes.iter().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let digit = |i: usize| -> Option<u8> {
        let c = *bytes.get(i)? as char;
        c.to_digit(16).map(|d| d as u8)
    };
    match bytes.len() {
        3 | 4 => {
            let a = if bytes.len() == 4 {
                digit(3)? as f32 * 17.0 / 255.0
            } else {
                1.0
            };
            Some(Color::new(digit(0)? * 17, digit(1)? * 17, digit(2)? * 17, a))
        }
        6 | 8 => {
            let a = if bytes.len() == 8 {
                (digit(6)? * 16 + digit(7)?) as f32 / 255.0
            } else {
                1.0
            };
            Some(Color::new(
                digit(0)? * 16 + digit(1)?,
                digit(2)? * 16 + digit(3)?,
                digit(4)? * 16 + digit(5)?,
                a,
            ))
        }
        _ => None,
    }
}

fn parse_rgb_args(inner: &str) -> Option<Color> {
    let (channels, alpha) = if inner.contains(',') {
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.iter().any(|p| p.is_empty()) {
            return None;
        }
        match parts.len() {
            3 => (parts, None),
            4 => (parts[..3].to_vec(), Some(parts[3])),
            _ => return None,
        }
    } else {
        let mut slash = inner.splitn(2, '/');
        let left = slash.next()?.trim();
        let right = slash.next().map(str::trim);
        let parts: Vec<&str> = left.split_whitespace().collect();
        if parts.len() != 3 {
            return None;
        }
        (parts, right)
    };
    let mut rgb = [0u8; 3];
    for (slot, part) in rgb.iter_mut().zip(channels.iter()) {
        *slot = parse_channel(part)?;
    }
    let a = match alpha {
        Some(v) => parse_alpha(v)?,
        None => 1.0,
    };
    Some(Color::new(rgb[0], rgb[1], rgb[2], a))
}

fn parse_number(src: &str) -> Option<(f32, &str)> {
    let mut s = Scanner::new(src);
    let n = s.number()?;
    if !s.is_eof() {
        return None;
    }
    Some(n)
}

fn parse_channel(src: &str) -> Option<u8> {
    let (value, unit) = parse_number(src)?;
    let px = if unit == "%" {
        value / 100.0 * 255.0
    } else if unit.is_empty() {
        value
    } else {
        return None;
    };
    Some(px.round().clamp(0.0, 255.0) as u8)
}

fn parse_alpha(src: &str) -> Option<f32> {
    let (value, unit) = parse_number(src)?;
    let a = if unit == "%" {
        value / 100.0
    } else if unit.is_empty() {
        value
    } else {
        return None;
    };
    Some(a.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colors() {
        assert_eq!(
            parse_color("#f4f6fa"),
            Some(ColorValue::Rgba(Color::new(244, 246, 250, 1.0)))
        );
        assert_eq!(
            parse_color("#fff"),
            Some(ColorValue::Rgba(Color::new(255, 255, 255, 1.0)))
        );
        assert_eq!(
            parse_color("#16202e80"),
            Some(ColorValue::Rgba(Color::new(22, 32, 46, 128.0 / 255.0)))
        );
        assert_eq!(parse_color("#12345"), None);
        assert_eq!(parse_color("#gggggg"), None);
    }

    #[test]
    fn functional_colors() {
        assert_eq!(
            parse_color("rgba(16, 24, 40, .05)"),
            Some(ColorValue::Rgba(Color::new(16, 24, 40, 0.05)))
        );
        assert_eq!(
            parse_color("rgb(1 2 3 / 50%)"),
            Some(ColorValue::Rgba(Color::new(1, 2, 3, 0.5)))
        );
        assert_eq!(
            parse_color("rgba(246, 130, 31, 0.1)"),
            Some(ColorValue::Rgba(Color::new(246, 130, 31, 0.1)))
        );
        assert_eq!(parse_color("rgb(1, 2)"), None);
        assert_eq!(parse_color("rgba(1, 2, 3, 4, 5)"), None);
        assert_eq!(parse_color("rgb(1, 2, 3) x"), None);
    }

    #[test]
    fn keywords() {
        assert_eq!(
            parse_color("transparent"),
            Some(ColorValue::Rgba(Color::TRANSPARENT))
        );
        assert_eq!(parse_color("currentColor"), Some(ColorValue::CurrentColor));
        assert_eq!(parse_color("notacolor"), None);
        assert_eq!(
            ColorValue::CurrentColor.resolve(Color::rgb(1, 2, 3)),
            Color::rgb(1, 2, 3)
        );
    }

    #[test]
    fn premultiplied_lerp_keeps_hue() {
        let solid = Color::new(229, 115, 15, 1.0);
        let clear = Color::new(229, 115, 15, 0.0);
        let mid = Color::lerp(solid, clear, 0.5);
        assert_eq!((mid.r, mid.g, mid.b), (229, 115, 15));
        assert!((mid.a - 0.5).abs() < 1e-6);
        assert_eq!(Color::lerp(solid, clear, 1.0), Color::TRANSPARENT);
        assert_eq!(Color::lerp(solid, solid, 0.5), solid);
    }

    #[test]
    fn argb_packing() {
        assert_eq!(Color::new(255, 0, 0, 1.0).to_argb(), 0xFFFF_0000);
        assert_eq!(Color::new(0, 0, 0, 0.0).to_argb(), 0x0000_0000);
    }
}
