//! 阴影：`box-shadow` / `text-shadow` 的多层列表与插值。

use crate::color::{parse_color_from, Color, ColorValue};
use crate::scan::{split_top_level, Scanner};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: ColorValue,
    pub inset: bool,
}

impl Shadow {
    /// 零偏移、零模糊、透明阴影（用于不同长度的列表插值补齐）。
    pub fn zero(inset: bool) -> Self {
        Self {
            offset_x: 0.0,
            offset_y: 0.0,
            blur: 0.0,
            spread: 0.0,
            color: ColorValue::Rgba(Color::TRANSPARENT),
            inset,
        }
    }
}

/// 解析逗号分隔的阴影列表；`none` 得到空列表。
pub fn parse_shadow_list(src: &str) -> Option<Vec<Shadow>> {
    let src = src.trim();
    if src.eq_ignore_ascii_case("none") {
        return Some(Vec::new());
    }
    let parts = split_top_level(src, ',');
    let mut out = Vec::with_capacity(parts.len());
    for part in parts {
        if part.is_empty() {
            return None;
        }
        out.push(parse_shadow(part)?);
    }
    Some(out)
}

/// 解析单层阴影：`[inset]? <length>{2,4} <color>?`（顺序任意）。
pub fn parse_shadow(src: &str) -> Option<Shadow> {
    let mut s = Scanner::new(src);
    let mut lengths: Vec<f32> = Vec::with_capacity(4);
    let mut color: Option<ColorValue> = None;
    let mut inset = false;
    loop {
        s.skip_ws();
        if s.is_eof() {
            break;
        }
        let save = s.pos();
        if let Some((value, unit)) = s.number() {
            if unit.is_empty() || unit.eq_ignore_ascii_case("px") {
                lengths.push(value);
                continue;
            }
            s.set_pos(save);
        }
        if let Some(word) = s.ident() {
            if word.eq_ignore_ascii_case("inset") {
                inset = true;
                continue;
            }
        }
        s.set_pos(save);
        if color.is_some() {
            return None;
        }
        color = Some(parse_color_from(&mut s)?);
    }
    if lengths.len() < 2 || lengths.len() > 4 {
        return None;
    }
    let blur = lengths.get(2).copied().unwrap_or(0.0);
    if blur < 0.0 {
        return None;
    }
    Some(Shadow {
        offset_x: lengths[0],
        offset_y: lengths[1],
        blur,
        spread: lengths.get(3).copied().unwrap_or(0.0),
        color: color.unwrap_or(ColorValue::CurrentColor),
        inset,
    })
}

/// 两组阴影按 CSS 规则插值：长度不同的列表用"零偏移 + 透明"的阴影补齐到等长，
/// `inset` 不同则离散切换。
pub fn lerp_shadows(a: &[Shadow], b: &[Shadow], t: f32) -> Vec<Shadow> {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: f32, y: f32| x + (y - x) * t;
    let len = a.len().max(b.len());
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let (sa, sb) = match (a.get(i), b.get(i)) {
            (Some(x), Some(y)) => (*x, *y),
            (Some(x), None) => (*x, Shadow::zero(x.inset)),
            (None, Some(y)) => (Shadow::zero(y.inset), *y),
            (None, None) => break,
        };
        let color = match (sa.color, sb.color) {
            (ColorValue::Rgba(x), ColorValue::Rgba(y)) => {
                ColorValue::Rgba(Color::lerp(x, y, t))
            }
            (x, y) => {
                if t < 0.5 {
                    x
                } else {
                    y
                }
            }
        };
        let inset = if sa.inset == sb.inset || t < 0.5 {
            sa.inset
        } else {
            sb.inset
        };
        out.push(Shadow {
            offset_x: mix(sa.offset_x, sb.offset_x),
            offset_y: mix(sa.offset_y, sb.offset_y),
            blur: mix(sa.blur, sb.blur),
            spread: mix(sa.spread, sb.spread),
            color,
            inset,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_shadow() {
        let s = parse_shadow("0 1px 2px rgba(16, 24, 40, .05)").unwrap();
        assert_eq!(s.offset_x, 0.0);
        assert_eq!(s.offset_y, 1.0);
        assert_eq!(s.blur, 2.0);
        assert_eq!(s.spread, 0.0);
        assert_eq!(s.color, ColorValue::Rgba(Color::new(16, 24, 40, 0.05)));
        assert!(!s.inset);
    }

    #[test]
    fn multi_shadow_with_negative_spread() {
        let list =
            parse_shadow_list("0 1px 2px rgba(16, 24, 40, .04), 0 4px 12px -6px rgba(16, 24, 40, .10)")
                .unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[1].offset_y, 4.0);
        assert_eq!(list[1].blur, 12.0);
        assert_eq!(list[1].spread, -6.0);
    }

    #[test]
    fn inset_and_footer_shadow() {
        let inset = parse_shadow("inset 0 0 0 1px #e4e9f0").unwrap();
        assert!(inset.inset);
        assert_eq!(inset.spread, 1.0);
        assert_eq!(inset.color, ColorValue::Rgba(Color::new(228, 233, 240, 1.0)));

        let footer = parse_shadow("0 -8px 20px -18px rgba(16, 24, 40, .55)").unwrap();
        assert_eq!(footer.offset_y, -8.0);
        assert_eq!(footer.spread, -18.0);
    }

    #[test]
    fn none_and_invalid() {
        assert_eq!(parse_shadow_list("none"), Some(Vec::new()));
        // 只有偏移、没有模糊与颜色是合法的
        let minimal = parse_shadow("0 1px").unwrap();
        assert_eq!(minimal.blur, 0.0);
        assert_eq!(minimal.color, ColorValue::CurrentColor);
        assert_eq!(parse_shadow("0"), None);
        assert_eq!(parse_shadow("0 1px -2px red"), None);
        assert_eq!(parse_shadow("0 1px 2px 3px 4px red"), None);
        assert_eq!(parse_shadow_list("0 1px 2px red,"), None);
    }

    #[test]
    fn lerp_pads_shorter_list() {
        let a = parse_shadow_list("0 1px 2px rgba(16, 24, 40, .04)").unwrap();
        let b = parse_shadow_list("0 1px 2px rgba(16, 24, 40, .04), 0 4px 12px -6px rgba(16, 24, 40, .10)")
            .unwrap();
        let mid = lerp_shadows(&a, &b, 0.5);
        assert_eq!(mid.len(), 2);
        assert_eq!(mid[1].offset_y, 2.0);
        assert_eq!(mid[1].spread, -3.0);
        assert_eq!(mid[1].color.rgba().unwrap().a, 0.05);
    }
}
