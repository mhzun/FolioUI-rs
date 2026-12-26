//! 变换：CSS `transform` 函数列表、2D 仿射矩阵与插值。

use crate::length::{Length, LengthCtx};
use crate::scan::{angle_to_deg, split_top_level, Scanner};

#[derive(Debug, Clone, PartialEq)]
pub enum TransformFn {
    TranslateX(Length),
    TranslateY(Length),
    Translate(Length, Length),
    Scale(f32, f32),
    ScaleX(f32),
    ScaleY(f32),
    /// 角度（度）。
    Rotate(f32),
    SkewX(f32),
    SkewY(f32),
    /// `matrix(a, b, c, d, e, f)`。
    Matrix([f32; 6]),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Transform {
    pub ops: Vec<TransformFn>,
}

/// 2D 仿射：`x' = a·x + c·y + e`，`y' = b·x + d·y + f`（与 Skia `Matrix` 字段同序）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Affine {
    pub const IDENTITY: Affine = Affine {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    pub fn translate(x: f32, y: f32) -> Affine {
        Affine {
            e: x,
            f: y,
            ..Affine::IDENTITY
        }
    }

    pub fn scale(sx: f32, sy: f32) -> Affine {
        Affine {
            a: sx,
            d: sy,
            ..Affine::IDENTITY
        }
    }

    pub fn rotate_deg(deg: f32) -> Affine {
        let (sin, cos) = deg.to_radians().sin_cos();
        Affine {
            a: cos,
            b: sin,
            c: -sin,
            d: cos,
            e: 0.0,
            f: 0.0,
        }
    }

    pub fn skew(deg_x: f32, deg_y: f32) -> Affine {
        Affine {
            a: 1.0,
            b: deg_y.to_radians().tan(),
            c: deg_x.to_radians().tan(),
            d: 1.0,
            e: 0.0,
            f: 0.0,
        }
    }

    pub fn map_point(&self, x: f32, y: f32) -> (f32, f32) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }

    /// 逆矩阵；退化（行列式为 0，例如 `scale(0)`）时返回 `None`。
    pub fn inverse(&self) -> Option<Affine> {
        let determinant = self.a * self.d - self.b * self.c;
        if !determinant.is_finite() || determinant.abs() < 1e-9 {
            return None;
        }
        let inverse = 1.0 / determinant;
        Some(Affine {
            a: self.d * inverse,
            b: -self.b * inverse,
            c: -self.c * inverse,
            d: self.a * inverse,
            e: (self.c * self.f - self.d * self.e) * inverse,
            f: (self.b * self.e - self.a * self.f) * inverse,
        })
    }
}

impl std::ops::Mul for Affine {
    type Output = Affine;

    /// `self ∘ other`：先应用 `other`，再应用 `self`。
    fn mul(self, other: Affine) -> Affine {
        Affine {
            a: self.a * other.a + self.c * other.b,
            b: self.b * other.a + self.d * other.b,
            c: self.a * other.c + self.c * other.d,
            d: self.b * other.c + self.d * other.d,
            e: self.a * other.e + self.c * other.f + self.e,
            f: self.b * other.e + self.d * other.f + self.f,
        }
    }
}

impl TransformFn {
    /// 单个函数转仿射；百分比位移按参考盒尺寸折算。
    pub fn to_affine(&self, reference_width: f32, reference_height: f32) -> Affine {
        let resolve = |len: &Length, base: f32| {
            len.resolve(&LengthCtx::with_base(Some(base)))
                .unwrap_or(0.0)
        };
        match self {
            TransformFn::TranslateX(x) => Affine::translate(resolve(x, reference_width), 0.0),
            TransformFn::TranslateY(y) => Affine::translate(0.0, resolve(y, reference_height)),
            TransformFn::Translate(x, y) => Affine::translate(
                resolve(x, reference_width),
                resolve(y, reference_height),
            ),
            TransformFn::Scale(sx, sy) => Affine::scale(*sx, *sy),
            TransformFn::ScaleX(sx) => Affine::scale(*sx, 1.0),
            TransformFn::ScaleY(sy) => Affine::scale(1.0, *sy),
            TransformFn::Rotate(deg) => Affine::rotate_deg(*deg),
            TransformFn::SkewX(deg) => Affine::skew(*deg, 0.0),
            TransformFn::SkewY(deg) => Affine::skew(0.0, *deg),
            TransformFn::Matrix(m) => Affine {
                a: m[0],
                b: m[1],
                c: m[2],
                d: m[3],
                e: m[4],
                f: m[5],
            },
        }
    }
}

impl Transform {
    pub fn is_identity(&self) -> bool {
        self.ops.is_empty()
    }

    /// 按 CSS 顺序合成矩阵（`transform: A B` 等价于 `A · B`）。
    pub fn to_affine(&self, reference_width: f32, reference_height: f32) -> Affine {
        self.ops.iter().fold(Affine::IDENTITY, |acc, op| {
            acc * op.to_affine(reference_width, reference_height)
        })
    }

    /// 仅当两边函数种类与顺序完全一致时按分量插值，否则返回 `None`（离散切换）。
    pub fn lerp(a: &Transform, b: &Transform, t: f32) -> Option<Transform> {
        if a.ops.len() != b.ops.len() {
            return None;
        }
        let t = t.clamp(0.0, 1.0);
        let mut ops = Vec::with_capacity(a.ops.len());
        for (x, y) in a.ops.iter().zip(b.ops.iter()) {
            ops.push(lerp_fn(x.clone(), y.clone(), t)?);
        }
        Some(Transform { ops })
    }
}

fn lerp_fn(a: TransformFn, b: TransformFn, t: f32) -> Option<TransformFn> {
    let mix = |x: f32, y: f32| x + (y - x) * t;
    let ctx = LengthCtx::with_base(None);
    Some(match (a, b) {
        (TransformFn::TranslateX(x), TransformFn::TranslateX(y)) => {
            TransformFn::TranslateX(Length::lerp(x, y, t, &ctx)?)
        }
        (TransformFn::TranslateY(x), TransformFn::TranslateY(y)) => {
            TransformFn::TranslateY(Length::lerp(x, y, t, &ctx)?)
        }
        (TransformFn::Translate(x1, y1), TransformFn::Translate(x2, y2)) => TransformFn::Translate(
            Length::lerp(x1, x2, t, &ctx)?,
            Length::lerp(y1, y2, t, &ctx)?,
        ),
        (TransformFn::Scale(x1, y1), TransformFn::Scale(x2, y2)) => {
            TransformFn::Scale(mix(x1, x2), mix(y1, y2))
        }
        (TransformFn::ScaleX(x), TransformFn::ScaleX(y)) => TransformFn::ScaleX(mix(x, y)),
        (TransformFn::ScaleY(x), TransformFn::ScaleY(y)) => TransformFn::ScaleY(mix(x, y)),
        (TransformFn::Rotate(x), TransformFn::Rotate(y)) => TransformFn::Rotate(mix(x, y)),
        (TransformFn::SkewX(x), TransformFn::SkewX(y)) => TransformFn::SkewX(mix(x, y)),
        (TransformFn::SkewY(x), TransformFn::SkewY(y)) => TransformFn::SkewY(mix(x, y)),
        (TransformFn::Matrix(x), TransformFn::Matrix(y)) => {
            let mut m = [0.0f32; 6];
            for (slot, (p, q)) in m.iter_mut().zip(x.iter().zip(y.iter())) {
                *slot = mix(*p, *q);
            }
            TransformFn::Matrix(m)
        }
        _ => return None,
    })
}

/// 解析 `transform` 值；`none` 得到空列表。
///
/// 参数里的 `calc()` 需由上层先求值成具体长度。
pub fn parse_transform(src: &str) -> Option<Transform> {
    let src = src.trim();
    if src.eq_ignore_ascii_case("none") {
        return Some(Transform::default());
    }
    let mut s = Scanner::new(src);
    let mut ops = Vec::new();
    loop {
        s.skip_ws();
        if s.is_eof() {
            break;
        }
        let (name, inner) = s.function()?;
        ops.push(parse_fn(name, inner)?);
    }
    if ops.is_empty() {
        return None;
    }
    Some(Transform { ops })
}

fn args(inner: &str) -> Vec<&str> {
    let trimmed = inner.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if trimmed.contains(',') {
        split_top_level(trimmed, ',')
    } else {
        trimmed.split_whitespace().collect()
    }
}

fn num_arg(src: &str) -> Option<f32> {
    let mut s = Scanner::new(src);
    let (value, unit) = s.number()?;
    if !s.is_eof() || !unit.is_empty() {
        return None;
    }
    Some(value)
}

fn len_arg(src: &str) -> Option<Length> {
    crate::length::parse_length(src)
}

fn angle_arg(src: &str) -> Option<f32> {
    let mut s = Scanner::new(src);
    let (value, unit) = s.number()?;
    if !s.is_eof() {
        return None;
    }
    if unit.is_empty() {
        Some(value)
    } else {
        angle_to_deg(value, unit)
    }
}

fn parse_fn(name: &str, inner: &str) -> Option<TransformFn> {
    let a = args(inner);
    let n = a.len();
    if name.eq_ignore_ascii_case("translateX") {
        if n != 1 {
            return None;
        }
        return Some(TransformFn::TranslateX(len_arg(a[0])?));
    }
    if name.eq_ignore_ascii_case("translateY") {
        if n != 1 {
            return None;
        }
        return Some(TransformFn::TranslateY(len_arg(a[0])?));
    }
    if name.eq_ignore_ascii_case("translate") {
        return match n {
            1 => Some(TransformFn::Translate(len_arg(a[0])?, Length::ZERO)),
            2 => Some(TransformFn::Translate(len_arg(a[0])?, len_arg(a[1])?)),
            _ => None,
        };
    }
    if name.eq_ignore_ascii_case("scale") {
        return match n {
            1 => {
                let v = num_arg(a[0])?;
                Some(TransformFn::Scale(v, v))
            }
            2 => Some(TransformFn::Scale(num_arg(a[0])?, num_arg(a[1])?)),
            _ => None,
        };
    }
    if name.eq_ignore_ascii_case("scaleX") {
        if n != 1 {
            return None;
        }
        return Some(TransformFn::ScaleX(num_arg(a[0])?));
    }
    if name.eq_ignore_ascii_case("scaleY") {
        if n != 1 {
            return None;
        }
        return Some(TransformFn::ScaleY(num_arg(a[0])?));
    }
    if name.eq_ignore_ascii_case("rotate") {
        if n != 1 {
            return None;
        }
        return Some(TransformFn::Rotate(angle_arg(a[0])?));
    }
    if name.eq_ignore_ascii_case("skewX") {
        if n != 1 {
            return None;
        }
        return Some(TransformFn::SkewX(angle_arg(a[0])?));
    }
    if name.eq_ignore_ascii_case("skewY") {
        if n != 1 {
            return None;
        }
        return Some(TransformFn::SkewY(angle_arg(a[0])?));
    }
    if name.eq_ignore_ascii_case("matrix") {
        if n != 6 {
            return None;
        }
        let mut m = [0.0f32; 6];
        for (slot, arg) in m.iter_mut().zip(a.iter()) {
            *slot = num_arg(arg)?;
        }
        return Some(TransformFn::Matrix(m));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_functions() {
        assert_eq!(
            parse_transform("translateY(-2px)").unwrap().ops,
            vec![TransformFn::TranslateY(Length::Px(-2.0))]
        );
        assert_eq!(
            parse_transform("translate(38%, -38%)").unwrap().ops,
            vec![TransformFn::Translate(
                Length::Percent(38.0),
                Length::Percent(-38.0)
            )]
        );
        assert_eq!(
            parse_transform("scale(.985)").unwrap().ops,
            vec![TransformFn::Scale(0.985, 0.985)]
        );
        assert_eq!(
            parse_transform("rotate(45deg)").unwrap().ops,
            vec![TransformFn::Rotate(45.0)]
        );
        assert_eq!(
            parse_transform("rotate(0)").unwrap().ops,
            vec![TransformFn::Rotate(0.0)]
        );
        assert_eq!(
            parse_transform("translateX(18px)").unwrap().ops,
            vec![TransformFn::TranslateX(Length::Px(18.0))]
        );
    }

    #[test]
    fn lists_and_none() {
        let t = parse_transform("translateY(10px) scale(.985)").unwrap();
        assert_eq!(t.ops.len(), 2);
        assert!(parse_transform("none").unwrap().is_identity());
        assert!(parse_transform("translateY()").is_none());
        assert!(parse_transform("rotate(45deg) x").is_none());
        assert!(parse_transform("wobble(1)").is_none());
    }

    #[test]
    fn affine_composition() {
        let t = parse_transform("translate(10px, 20px) scale(2)").unwrap();
        let m = t.to_affine(100.0, 100.0);
        assert_eq!(m.map_point(1.0, 1.0), (12.0, 22.0));

        let percent = parse_transform("translate(50%, 50%)").unwrap();
        assert_eq!(percent.to_affine(80.0, 40.0).map_point(0.0, 0.0), (40.0, 20.0));

        let rot = Affine::rotate_deg(90.0);
        let (x, y) = rot.map_point(1.0, 0.0);
        assert!((x - 0.0).abs() < 1e-6 && (y - 1.0).abs() < 1e-6);
    }

    #[test]
    fn lerp_requires_matching_shapes() {
        let a = parse_transform("translateY(0px) scale(1)").unwrap();
        let b = parse_transform("translateY(10px) scale(.985)").unwrap();
        let mid = Transform::lerp(&a, &b, 0.5).unwrap();
        assert_eq!(
            mid.ops,
            vec![
                TransformFn::TranslateY(Length::Px(5.0)),
                TransformFn::Scale(0.9925, 0.9925)
            ]
        );

        let c = parse_transform("translateY(0px)").unwrap();
        assert!(Transform::lerp(&a, &c, 0.5).is_none());
        let d = parse_transform("rotate(0deg) scale(1)").unwrap();
        assert!(Transform::lerp(&a, &d, 0.5).is_none());
    }
}
