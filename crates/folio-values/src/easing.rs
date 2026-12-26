//! 缓动：transition / animation 的时间函数。

use crate::scan::{split_top_level, Scanner};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Easing {
    Linear,
    CubicBezier { x1: f32, y1: f32, x2: f32, y2: f32 },
    StepStart,
    StepEnd,
}

impl Easing {
    pub const EASE: Easing = Easing::CubicBezier {
        x1: 0.25,
        y1: 0.1,
        x2: 0.25,
        y2: 1.0,
    };
    pub const EASE_IN: Easing = Easing::CubicBezier {
        x1: 0.42,
        y1: 0.0,
        x2: 1.0,
        y2: 1.0,
    };
    pub const EASE_OUT: Easing = Easing::CubicBezier {
        x1: 0.0,
        y1: 0.0,
        x2: 0.58,
        y2: 1.0,
    };
    pub const EASE_IN_OUT: Easing = Easing::CubicBezier {
        x1: 0.42,
        y1: 0.0,
        x2: 0.58,
        y2: 1.0,
    };

    /// 把线性进度 `t`（0..1）映射成缓动后的进度。
    pub fn apply(&self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match *self {
            Easing::Linear => t,
            Easing::StepStart => {
                if t <= 0.0 {
                    0.0
                } else {
                    1.0
                }
            }
            Easing::StepEnd => {
                if t >= 1.0 {
                    1.0
                } else {
                    0.0
                }
            }
            Easing::CubicBezier { x1, y1, x2, y2 } => {
                if t <= 0.0 {
                    return 0.0;
                }
                if t >= 1.0 {
                    return 1.0;
                }
                let mut lo = 0.0f32;
                let mut hi = 1.0f32;
                for _ in 0..24 {
                    let mid = (lo + hi) * 0.5;
                    if bezier(mid, x1, x2) < t {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                bezier((lo + hi) * 0.5, y1, y2)
            }
        }
    }
}

/// 三次贝塞尔在参数 `u` 处的分量（控制点 0 与 1 固定）。
fn bezier(u: f32, p1: f32, p2: f32) -> f32 {
    let inv = 1.0 - u;
    3.0 * inv * inv * u * p1 + 3.0 * inv * u * u * p2 + u * u * u
}

pub fn parse_easing(src: &str) -> Option<Easing> {
    let src = src.trim();
    let mut s = Scanner::new(src);
    let save = s.pos();
    if let Some((name, inner)) = s.function() {
        s.skip_ws();
        if !s.is_eof() || !name.eq_ignore_ascii_case("cubic-bezier") {
            return None;
        }
        let args = split_top_level(inner, ',');
        if args.len() != 4 {
            return None;
        }
        let mut v = [0.0f32; 4];
        for (slot, arg) in v.iter_mut().zip(args.iter()) {
            let mut sc = Scanner::new(arg);
            let (value, unit) = sc.number()?;
            if !sc.is_eof() || !unit.is_empty() {
                return None;
            }
            *slot = value;
        }
        if !(0.0..=1.0).contains(&v[0]) || !(0.0..=1.0).contains(&v[2]) {
            return None;
        }
        return Some(Easing::CubicBezier {
            x1: v[0],
            y1: v[1],
            x2: v[2],
            y2: v[3],
        });
    }
    s.set_pos(save);
    if src.eq_ignore_ascii_case("linear") {
        Some(Easing::Linear)
    } else if src.eq_ignore_ascii_case("ease") {
        Some(Easing::EASE)
    } else if src.eq_ignore_ascii_case("ease-in") {
        Some(Easing::EASE_IN)
    } else if src.eq_ignore_ascii_case("ease-out") {
        Some(Easing::EASE_OUT)
    } else if src.eq_ignore_ascii_case("ease-in-out") {
        Some(Easing::EASE_IN_OUT)
    } else if src.eq_ignore_ascii_case("step-start") {
        Some(Easing::StepStart)
    } else if src.eq_ignore_ascii_case("step-end") {
        Some(Easing::StepEnd)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_keywords_and_bezier() {
        assert_eq!(parse_easing("linear"), Some(Easing::Linear));
        assert_eq!(parse_easing("ease"), Some(Easing::EASE));
        assert_eq!(parse_easing("ease-in-out"), Some(Easing::EASE_IN_OUT));
        assert_eq!(
            parse_easing("cubic-bezier(.22, 1, .36, 1)"),
            Some(Easing::CubicBezier {
                x1: 0.22,
                y1: 1.0,
                x2: 0.36,
                y2: 1.0
            })
        );
        assert_eq!(parse_easing("cubic-bezier(2, 0, 0, 1)"), None);
        assert_eq!(parse_easing("cubic-bezier(.22, 1, .36)"), None);
        assert_eq!(parse_easing("steps(2)"), None);
        assert_eq!(parse_easing("linear x"), None);
    }

    #[test]
    fn apply_hits_endpoints_and_is_monotonic() {
        let e = parse_easing("cubic-bezier(.22, 1, .36, 1)").unwrap();
        assert_eq!(e.apply(0.0), 0.0);
        assert!((e.apply(1.0) - 1.0).abs() < 1e-4);
        assert!(e.apply(0.5) > 0.5);
        let mut prev = 0.0f32;
        for i in 0..=20 {
            let v = e.apply(i as f32 / 20.0);
            assert!(v >= prev - 1e-4);
            prev = v;
        }
        assert_eq!(Easing::Linear.apply(0.37), 0.37);
        assert_eq!(Easing::StepEnd.apply(0.5), 0.0);
        assert_eq!(Easing::StepStart.apply(0.5), 1.0);
    }
}
