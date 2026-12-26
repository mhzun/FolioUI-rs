//! 长度：布局与绘制共用的长度类型。
//!
//! 需要上下文的表达式（`calc()` / `min()` / `max()` / `clamp()` / `em` / `rem` / `vw` / `vh`）
//! 保留为 [`LengthExpr`]，由布局阶段用 [`LengthCtx`] 求值；样式阶段不做百分比解析。

use crate::scan::{split_top_level, Scanner};

#[derive(Debug, Clone, PartialEq)]
pub enum Length {
    Auto,
    Px(f32),
    Percent(f32),
    Fr(f32),
    /// 需上下文求值的表达式。
    Expr(Box<LengthExpr>),
}

/// 长度表达式树（只覆盖 CSS 数学函数与相对单位）。
#[derive(Debug, Clone, PartialEq)]
pub enum LengthExpr {
    Px(f32),
    Percent(f32),
    Em(f32),
    Rem(f32),
    Vw(f32),
    Vh(f32),
    Vmin(f32),
    Vmax(f32),
    Add(Box<LengthExpr>, Box<LengthExpr>),
    Sub(Box<LengthExpr>, Box<LengthExpr>),
    Mul(Box<LengthExpr>, f32),
    Div(Box<LengthExpr>, f32),
    Min(Vec<LengthExpr>),
    Max(Vec<LengthExpr>),
    Clamp(Box<LengthExpr>, Box<LengthExpr>, Box<LengthExpr>),
}

/// 求值上下文：百分比基准与相对单位基准。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LengthCtx {
    pub percent_base: Option<f32>,
    pub font_size: f32,
    pub root_font_size: f32,
    pub viewport_width: f32,
    pub viewport_height: f32,
}

impl LengthCtx {
    pub const fn new(
        percent_base: Option<f32>,
        font_size: f32,
        root_font_size: f32,
        viewport_width: f32,
        viewport_height: f32,
    ) -> Self {
        Self {
            percent_base,
            font_size,
            root_font_size,
            viewport_width,
            viewport_height,
        }
    }

    /// 只提供百分比基准的便捷构造。
    pub const fn with_base(percent_base: Option<f32>) -> Self {
        Self::new(percent_base, 0.0, 0.0, 0.0, 0.0)
    }
}

impl LengthExpr {
    pub fn resolve(&self, ctx: &LengthCtx) -> Option<f32> {
        Some(match self {
            LengthExpr::Px(v) => *v,
            LengthExpr::Percent(p) => ctx.percent_base.map(|b| b * p / 100.0)?,
            LengthExpr::Em(v) => v * ctx.font_size,
            LengthExpr::Rem(v) => v * ctx.root_font_size,
            LengthExpr::Vw(v) => v * ctx.viewport_width / 100.0,
            LengthExpr::Vh(v) => v * ctx.viewport_height / 100.0,
            LengthExpr::Vmin(v) => v * ctx.viewport_width.min(ctx.viewport_height) / 100.0,
            LengthExpr::Vmax(v) => v * ctx.viewport_width.max(ctx.viewport_height) / 100.0,
            LengthExpr::Add(a, b) => a.resolve(ctx)? + b.resolve(ctx)?,
            LengthExpr::Sub(a, b) => a.resolve(ctx)? - b.resolve(ctx)?,
            LengthExpr::Mul(a, k) => a.resolve(ctx)? * k,
            LengthExpr::Div(a, k) => {
                if *k == 0.0 {
                    return None;
                }
                a.resolve(ctx)? / k
            }
            LengthExpr::Min(items) => {
                let mut best: Option<f32> = None;
                for item in items {
                    let v = item.resolve(ctx)?;
                    best = Some(best.map_or(v, |b| b.min(v)));
                }
                best?
            }
            LengthExpr::Max(items) => {
                let mut best: Option<f32> = None;
                for item in items {
                    let v = item.resolve(ctx)?;
                    best = Some(best.map_or(v, |b| b.max(v)));
                }
                best?
            }
            LengthExpr::Clamp(min, value, max) => {
                let lo = min.resolve(ctx)?;
                let v = value.resolve(ctx)?;
                let hi = max.resolve(ctx)?;
                v.max(lo).min(hi)
            }
        })
    }
}

impl Length {
    pub const ZERO: Length = Length::Px(0.0);

    pub fn is_auto(&self) -> bool {
        matches!(self, Length::Auto)
    }

    /// 解析成 px；`Auto` / `Fr` 无法解析，缺基准的百分比返回 `None`。
    pub fn resolve(&self, ctx: &LengthCtx) -> Option<f32> {
        match self {
            Length::Auto | Length::Fr(_) => None,
            Length::Px(v) => Some(*v),
            Length::Percent(p) => ctx.percent_base.map(|b| b * p / 100.0),
            Length::Expr(expr) => expr.resolve(ctx),
        }
    }

    /// 线性插值：同量纲直接插值，其余在可解析时按 px 插值，无法解析返回 `None`（离散切换）。
    pub fn lerp(a: Length, b: Length, t: f32, ctx: &LengthCtx) -> Option<Length> {
        let t = t.clamp(0.0, 1.0);
        let mix = |x: f32, y: f32| x + (y - x) * t;
        match (&a, &b) {
            (Length::Auto, Length::Auto) => Some(Length::Auto),
            (Length::Fr(x), Length::Fr(y)) => Some(Length::Fr(mix(*x, *y))),
            (Length::Px(x), Length::Px(y)) => Some(Length::Px(mix(*x, *y))),
            (Length::Percent(x), Length::Percent(y)) => Some(Length::Percent(mix(*x, *y))),
            _ => {
                let x = a.resolve(ctx)?;
                let y = b.resolve(ctx)?;
                Some(Length::Px(mix(x, y)))
            }
        }
    }
}

/// 解析长度：`auto` / `none` / `px` / `%` / `fr` / 相对单位 / `calc()` / `min()` / `max()` / `clamp()`。
pub fn parse_length(src: &str) -> Option<Length> {
    let src = src.trim();
    if src.is_empty() {
        return None;
    }
    if src.eq_ignore_ascii_case("auto") || src.eq_ignore_ascii_case("none") {
        return Some(Length::Auto);
    }
    let mut s = Scanner::new(src);
    let save = s.pos();
    if let Some((value, unit)) = s.number() {
        if s.is_eof() {
            if unit.eq_ignore_ascii_case("fr") {
                return Some(Length::Fr(value));
            }
            return match unit_to_expr(value, unit)? {
                LengthExpr::Px(v) => Some(Length::Px(v)),
                LengthExpr::Percent(v) => Some(Length::Percent(v)),
                other => Some(Length::Expr(Box::new(other))),
            };
        }
        s.set_pos(save);
    }
    let (name, inner) = s.function()?;
    if !s.is_eof() {
        return None;
    }
    parse_expr_function(name, inner).map(|expr| Length::Expr(Box::new(expr)))
}

fn unit_to_expr(value: f32, unit: &str) -> Option<LengthExpr> {
    Some(if unit.is_empty() || unit.eq_ignore_ascii_case("px") {
        LengthExpr::Px(value)
    } else if unit == "%" {
        LengthExpr::Percent(value)
    } else if unit.eq_ignore_ascii_case("em") {
        LengthExpr::Em(value)
    } else if unit.eq_ignore_ascii_case("rem") {
        LengthExpr::Rem(value)
    } else if unit.eq_ignore_ascii_case("vw") {
        LengthExpr::Vw(value)
    } else if unit.eq_ignore_ascii_case("vh") {
        LengthExpr::Vh(value)
    } else if unit.eq_ignore_ascii_case("vmin") {
        LengthExpr::Vmin(value)
    } else if unit.eq_ignore_ascii_case("vmax") {
        LengthExpr::Vmax(value)
    } else {
        return None;
    })
}

fn parse_expr_function(name: &str, inner: &str) -> Option<LengthExpr> {
    if name.eq_ignore_ascii_case("calc") {
        let mut parser = ExprParser::new(inner);
        let expr = parser.sum()?;
        parser.skip_ws();
        if !parser.is_eof() {
            return None;
        }
        return Some(expr);
    }
    if name.eq_ignore_ascii_case("min") {
        return Some(LengthExpr::Min(parse_arg_list(inner)?));
    }
    if name.eq_ignore_ascii_case("max") {
        return Some(LengthExpr::Max(parse_arg_list(inner)?));
    }
    if name.eq_ignore_ascii_case("clamp") {
        let args = parse_arg_list(inner)?;
        if args.len() != 3 {
            return None;
        }
        let mut iter = args.into_iter();
        return Some(LengthExpr::Clamp(
            Box::new(iter.next()?),
            Box::new(iter.next()?),
            Box::new(iter.next()?),
        ));
    }
    None
}

fn parse_arg_list(inner: &str) -> Option<Vec<LengthExpr>> {
    let parts = split_top_level(inner, ',');
    if parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let mut out = Vec::with_capacity(parts.len());
    for part in parts {
        let mut parser = ExprParser::new(part);
        let expr = parser.sum()?;
        parser.skip_ws();
        if !parser.is_eof() {
            return None;
        }
        out.push(expr);
    }
    Some(out)
}

struct ExprParser<'a> {
    s: Scanner<'a>,
}

impl<'a> ExprParser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            s: Scanner::new(src),
        }
    }

    fn skip_ws(&mut self) {
        self.s.skip_ws();
    }

    fn is_eof(&self) -> bool {
        self.s.is_eof()
    }

    fn sum(&mut self) -> Option<LengthExpr> {
        let mut left = self.term()?;
        loop {
            self.skip_ws();
            match self.s.peek() {
                Some('+') => {
                    self.s.eat('+');
                    let right = self.term()?;
                    left = LengthExpr::Add(Box::new(left), Box::new(right));
                }
                Some('-') => {
                    self.s.eat('-');
                    let right = self.term()?;
                    left = LengthExpr::Sub(Box::new(left), Box::new(right));
                }
                _ => break,
            }
        }
        Some(left)
    }

    fn term(&mut self) -> Option<LengthExpr> {
        let mut left = self.factor()?;
        loop {
            self.skip_ws();
            match self.s.peek() {
                Some('*') | Some('/') => {
                    let op = self.s.peek()?;
                    self.s.eat(op);
                    self.skip_ws();
                    let (k, unit) = self.s.number()?;
                    if !unit.is_empty() {
                        return None;
                    }
                    left = if op == '*' {
                        LengthExpr::Mul(Box::new(left), k)
                    } else {
                        LengthExpr::Div(Box::new(left), k)
                    };
                }
                _ => break,
            }
        }
        Some(left)
    }

    fn factor(&mut self) -> Option<LengthExpr> {
        self.skip_ws();
        if self.s.eat('(') {
            let inner = self.sum()?;
            self.skip_ws();
            if !self.s.eat(')') {
                return None;
            }
            return Some(inner);
        }
        let save = self.s.pos();
        if let Some((name, inner)) = self.s.function() {
            if let Some(expr) = parse_expr_function(name, inner) {
                return Some(expr);
            }
            self.s.set_pos(save);
            return None;
        }
        self.s.set_pos(save);
        let (value, unit) = self.s.number()?;
        unit_to_expr(value, unit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(base: Option<f32>) -> LengthCtx {
        LengthCtx::new(base, 13.0, 16.0, 1440.0, 1000.0)
    }

    #[test]
    fn parses_simple_lengths() {
        assert_eq!(parse_length("12px"), Some(Length::Px(12.0)));
        assert_eq!(parse_length("0"), Some(Length::Px(0.0)));
        assert_eq!(parse_length("50%"), Some(Length::Percent(50.0)));
        assert_eq!(parse_length("1fr"), Some(Length::Fr(1.0)));
        assert_eq!(parse_length("auto"), Some(Length::Auto));
        assert_eq!(parse_length("none"), Some(Length::Auto));
        assert_eq!(parse_length("12px 4px"), None);
    }

    #[test]
    fn resolves_simple_lengths() {
        assert_eq!(Length::Px(8.0).resolve(&ctx(None)), Some(8.0));
        assert_eq!(Length::Percent(50.0).resolve(&ctx(Some(200.0))), Some(100.0));
        assert_eq!(Length::Percent(50.0).resolve(&ctx(None)), None);
        assert_eq!(Length::Fr(1.0).resolve(&ctx(Some(100.0))), None);
        assert_eq!(Length::Auto.resolve(&ctx(Some(100.0))), None);
    }

    #[test]
    fn relative_units() {
        let em = parse_length("1.5em").unwrap();
        assert_eq!(em.resolve(&ctx(None)), Some(19.5));
        let rem = parse_length("2rem").unwrap();
        assert_eq!(rem.resolve(&ctx(None)), Some(32.0));
        let vw = parse_length("50vw").unwrap();
        assert_eq!(vw.resolve(&ctx(None)), Some(720.0));
    }

    #[test]
    fn math_functions() {
        let calc = parse_length("calc(100% - 12px)").unwrap();
        assert_eq!(calc.resolve(&ctx(Some(200.0))), Some(188.0));
        assert_eq!(calc.resolve(&ctx(None)), None);

        let min = parse_length("min(500px, 100%)").unwrap();
        assert_eq!(min.resolve(&ctx(Some(300.0))), Some(300.0));
        assert_eq!(min.resolve(&ctx(Some(800.0))), Some(500.0));

        let max = parse_length("max(120px, 10%)").unwrap();
        assert_eq!(max.resolve(&ctx(Some(1000.0))), Some(120.0));

        let scaled = parse_length("calc(13px * 1)").unwrap();
        assert_eq!(scaled.resolve(&ctx(None)), Some(13.0));

        let viewport = parse_length("min(320px, calc(100vw - 24px))").unwrap();
        assert_eq!(viewport.resolve(&ctx(None)), Some(320.0));

        let clamp = parse_length("clamp(10px, 50%, 40px)").unwrap();
        assert_eq!(clamp.resolve(&ctx(Some(100.0))), Some(40.0));

        assert_eq!(parse_length("calc(100% - )"), None);
        assert_eq!(parse_length("calc(1px + 2px) x"), None);
    }

    #[test]
    fn lerp_same_and_mixed() {
        assert_eq!(
            Length::lerp(Length::Px(0.0), Length::Px(10.0), 0.5, &ctx(None)),
            Some(Length::Px(5.0))
        );
        assert_eq!(
            Length::lerp(
                Length::Percent(0.0),
                Length::Percent(100.0),
                0.25,
                &ctx(None)
            ),
            Some(Length::Percent(25.0))
        );
        assert_eq!(
            Length::lerp(Length::Px(0.0), Length::Percent(50.0), 0.5, &ctx(Some(100.0))),
            Some(Length::Px(25.0))
        );
        assert_eq!(
            Length::lerp(Length::Px(0.0), Length::Percent(50.0), 0.5, &ctx(None)),
            None
        );
        assert_eq!(
            Length::lerp(Length::Auto, Length::Auto, 0.5, &ctx(None)),
            Some(Length::Auto)
        );
    }
}
