//! 渐变：`linear-gradient` / `repeating-linear-gradient` / `conic-gradient` /
//! `repeating-conic-gradient`，含硬色标（双位置）与 `to <side>` 方向关键字。
//!
//! 渐变在 CSS 里不可插值，transition 时离散切换，因此这里不提供插值函数。

use crate::color::{parse_color_from, ColorValue};
use crate::scan::{angle_to_deg, split_top_level, Scanner};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GradientLine {
    /// CSS 角度：0deg 向上、90deg 向右、180deg 向下（默认值）。
    Linear { angle_deg: f32 },
    /// 锥形：`from <angle>`（默认 0deg）与 `at <position>`。
    Conic {
        angle_deg: f32,
        center: Option<(StopPos, StopPos)>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StopPos {
    Percent(f32),
    Px(f32),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorStop {
    pub color: ColorValue,
    /// 起始位置；`None` 表示由相邻色标推算。
    pub start: Option<StopPos>,
    /// 结束位置；仅硬色标（`<color> <pos> <pos>`）有值。
    pub end: Option<StopPos>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    pub line: GradientLine,
    pub repeating: bool,
    pub stops: Vec<ColorStop>,
}

struct Direction {
    angle_deg: f32,
    center: Option<(StopPos, StopPos)>,
}

pub fn parse_gradient(src: &str) -> Option<Gradient> {
    let mut s = Scanner::new(src.trim());
    let (name, inner) = s.function()?;
    s.skip_ws();
    if !s.is_eof() {
        return None;
    }
    let (is_conic, repeating) = if name.eq_ignore_ascii_case("linear-gradient") {
        (false, false)
    } else if name.eq_ignore_ascii_case("repeating-linear-gradient") {
        (false, true)
    } else if name.eq_ignore_ascii_case("conic-gradient") {
        (true, false)
    } else if name.eq_ignore_ascii_case("repeating-conic-gradient") {
        (true, true)
    } else {
        return None;
    };

    let mut parts = split_top_level(inner, ',');
    if parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let mut direction = Direction {
        angle_deg: if is_conic { 0.0 } else { 180.0 },
        center: None,
    };
    if let Some(first) = parts.first().copied() {
        if let Some(parsed) = parse_direction(first, is_conic) {
            direction = parsed;
            parts.remove(0);
        }
    }
    if parts.len() < 2 {
        return None;
    }
    let mut stops = Vec::with_capacity(parts.len());
    for part in parts {
        stops.push(parse_stop(part)?);
    }
    let line = if is_conic {
        GradientLine::Conic {
            angle_deg: direction.angle_deg,
            center: direction.center,
        }
    } else {
        GradientLine::Linear {
            angle_deg: direction.angle_deg,
        }
    };
    Some(Gradient {
        line,
        repeating,
        stops,
    })
}

fn parse_direction(part: &str, is_conic: bool) -> Option<Direction> {
    let mut s = Scanner::new(part);
    s.skip_ws();
    let save = s.pos();
    if let Some(word) = s.ident() {
        if !is_conic && word.eq_ignore_ascii_case("to") {
            let mut sides: Vec<&str> = Vec::with_capacity(2);
            loop {
                s.skip_ws();
                match s.ident() {
                    Some(w) => sides.push(w),
                    None => break,
                }
            }
            if !s.is_eof() {
                return None;
            }
            return angle_from_sides(&sides).map(|angle_deg| Direction {
                angle_deg,
                center: None,
            });
        }
        if is_conic
            && (word.eq_ignore_ascii_case("from") || word.eq_ignore_ascii_case("at"))
        {
            return parse_conic_direction(part);
        }
    }
    s.set_pos(save);
    if is_conic {
        return None;
    }
    let (value, unit) = s.number()?;
    s.skip_ws();
    if !s.is_eof() {
        return None;
    }
    Some(Direction {
        angle_deg: angle_to_deg(value, unit)?,
        center: None,
    })
}

fn parse_conic_direction(part: &str) -> Option<Direction> {
    let mut s = Scanner::new(part);
    let mut angle_deg = 0.0f32;
    let mut center = None;
    loop {
        s.skip_ws();
        if s.is_eof() {
            break;
        }
        let keyword = s.ident()?;
        if keyword.eq_ignore_ascii_case("from") {
            s.skip_ws();
            let (value, unit) = s.number()?;
            angle_deg = angle_to_deg(value, unit)?;
        } else if keyword.eq_ignore_ascii_case("at") {
            s.skip_ws();
            let x = parse_stop_pos(&mut s)?;
            s.skip_ws();
            let y = if s.is_eof() {
                x
            } else {
                parse_stop_pos(&mut s)?
            };
            center = Some((x, y));
        } else {
            return None;
        }
    }
    Some(Direction { angle_deg, center })
}

fn angle_from_sides(sides: &[&str]) -> Option<f32> {
    let mut vertical: Option<u8> = None;
    let mut horizontal: Option<u8> = None;
    for side in sides {
        if side.eq_ignore_ascii_case("top") {
            if vertical.is_some() {
                return None;
            }
            vertical = Some(0);
        } else if side.eq_ignore_ascii_case("bottom") {
            if vertical.is_some() {
                return None;
            }
            vertical = Some(1);
        } else if side.eq_ignore_ascii_case("left") {
            if horizontal.is_some() {
                return None;
            }
            horizontal = Some(0);
        } else if side.eq_ignore_ascii_case("right") {
            if horizontal.is_some() {
                return None;
            }
            horizontal = Some(1);
        } else {
            return None;
        }
    }
    let angle = match (vertical, horizontal) {
        (None, Some(1)) => 90.0,
        (None, Some(0)) => 270.0,
        (Some(0), None) => 0.0,
        (Some(1), None) => 180.0,
        (Some(0), Some(1)) => 45.0,
        (Some(1), Some(1)) => 135.0,
        (Some(1), Some(0)) => 225.0,
        (Some(0), Some(0)) => 315.0,
        _ => return None,
    };
    Some(angle)
}

fn parse_stop(part: &str) -> Option<ColorStop> {
    let mut s = Scanner::new(part);
    let color = parse_color_from(&mut s)?;
    let mut positions: Vec<StopPos> = Vec::with_capacity(2);
    loop {
        s.skip_ws();
        if s.is_eof() {
            break;
        }
        positions.push(parse_stop_pos(&mut s)?);
        if positions.len() > 2 {
            return None;
        }
    }
    let (start, end) = match positions.len() {
        0 => (None, None),
        1 => (Some(positions[0]), None),
        _ => (Some(positions[0]), Some(positions[1])),
    };
    Some(ColorStop { color, start, end })
}

fn parse_stop_pos(s: &mut Scanner<'_>) -> Option<StopPos> {
    s.skip_ws();
    let (value, unit) = s.number()?;
    if unit == "%" {
        Some(StopPos::Percent(value))
    } else if unit.is_empty() || unit.eq_ignore_ascii_case("px") {
        Some(StopPos::Px(value))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Color;

    #[test]
    fn linear_with_angle_and_positions() {
        let g = parse_gradient("linear-gradient(135deg, #ef8a2b 0%, #dc6a12 100%)").unwrap();
        assert_eq!(g.line, GradientLine::Linear { angle_deg: 135.0 });
        assert!(!g.repeating);
        assert_eq!(g.stops.len(), 2);
        assert_eq!(
            g.stops[0].color,
            ColorValue::Rgba(Color::new(239, 138, 43, 1.0))
        );
        assert_eq!(g.stops[0].start, Some(StopPos::Percent(0.0)));
        assert_eq!(g.stops[0].end, None);
        assert_eq!(g.stops[1].start, Some(StopPos::Percent(100.0)));
    }

    #[test]
    fn linear_without_positions_defaults_to_bottom() {
        let g = parse_gradient("linear-gradient(180deg, #16a34a, #0f7a3d)").unwrap();
        assert_eq!(g.line, GradientLine::Linear { angle_deg: 180.0 });
        assert!(g.stops.iter().all(|s| s.start.is_none() && s.end.is_none()));

        let implicit = parse_gradient("linear-gradient(#f00, #00f)").unwrap();
        assert_eq!(implicit.line, GradientLine::Linear { angle_deg: 180.0 });
    }

    #[test]
    fn direction_keywords() {
        assert_eq!(
            parse_gradient("linear-gradient(to right, #f00, #00f)")
                .unwrap()
                .line,
            GradientLine::Linear { angle_deg: 90.0 }
        );
        assert_eq!(
            parse_gradient("linear-gradient(to top left, #f00, #00f)")
                .unwrap()
                .line,
            GradientLine::Linear { angle_deg: 315.0 }
        );
        assert_eq!(parse_gradient("linear-gradient(to middle, #f00, #00f)"), None);
    }

    #[test]
    fn hard_stops_in_stripes() {
        let g = parse_gradient(
            "linear-gradient(115deg, rgba(255, 255, 255, .26) 25%, transparent 25%, transparent 50%, rgba(255, 255, 255, .26) 50%, rgba(255, 255, 255, .26) 75%, transparent 75%)",
        )
        .unwrap();
        assert_eq!(g.line, GradientLine::Linear { angle_deg: 115.0 });
        assert_eq!(g.stops.len(), 6);
        assert_eq!(g.stops[0].start, Some(StopPos::Percent(25.0)));
        assert_eq!(g.stops[1].color, ColorValue::Rgba(Color::TRANSPARENT));
    }

    #[test]
    fn repeating_conic_with_double_positions() {
        let g = parse_gradient("repeating-conic-gradient(#111 0 25%, #fff 0 50%)").unwrap();
        assert!(g.repeating);
        assert_eq!(
            g.line,
            GradientLine::Conic {
                angle_deg: 0.0,
                center: None
            }
        );
        assert_eq!(g.stops.len(), 2);
        assert_eq!(g.stops[0].start, Some(StopPos::Px(0.0)));
        assert_eq!(g.stops[0].end, Some(StopPos::Percent(25.0)));
        assert_eq!(g.stops[1].end, Some(StopPos::Percent(50.0)));
    }

    #[test]
    fn conic_from_at() {
        let g = parse_gradient("conic-gradient(from 45deg at 50% 50%, #f00, #00f)").unwrap();
        assert_eq!(
            g.line,
            GradientLine::Conic {
                angle_deg: 45.0,
                center: Some((StopPos::Percent(50.0), StopPos::Percent(50.0)))
            }
        );
    }

    #[test]
    fn invalid_gradients() {
        assert_eq!(parse_gradient("linear-gradient(90deg, #f00)"), None);
        assert_eq!(parse_gradient("linear-gradient(90deg, , #f00)"), None);
        assert_eq!(parse_gradient("radial-gradient(circle, #f00, #00f)"), None);
        assert_eq!(parse_gradient("linear-gradient(90deg, #f00, #00f) x"), None);
    }
}
