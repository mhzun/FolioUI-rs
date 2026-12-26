//! 值层：`var()` 替换、`calc()` / `min()` / `max()` 求值、颜色 / 时间 / 角度解析。
//!
//! 这些函数都不依赖具体属性语义，因此放在 CSS 层；属性语义在样式引擎里。

use crate::lexer::Token;
use crate::util::{first_top_level_comma, function_inner, split_commas, strip_ws, to_text};

#[derive(Debug, Clone, PartialEq)]
pub enum VarError {
    /// `var()` 结构不合法
    Malformed,
    /// 自定义属性未定义且没有 fallback
    Undefined(String),
    /// 嵌套过深（通常意味着循环引用）
    TooDeep,
}

/// 替换 token 流中的所有 `var()`。
///
/// `lookup` 返回自定义属性的原始 token 流（可以含 `var()`，这里会递归替换）。
/// 循环引用通过深度上限拦截。
pub fn subst_var(
    tokens: &[Token],
    lookup: &mut dyn FnMut(&str) -> Option<Vec<Token>>,
) -> Result<Vec<Token>, VarError> {
    subst_var_depth(tokens, lookup, 0)
}

fn subst_var_depth(
    tokens: &[Token],
    lookup: &mut dyn FnMut(&str) -> Option<Vec<Token>>,
    depth: usize,
) -> Result<Vec<Token>, VarError> {
    if depth > 32 {
        return Err(VarError::TooDeep);
    }
    let mut out = Vec::with_capacity(tokens.len());
    let mut i = 0usize;
    while i < tokens.len() {
        match &tokens[i] {
            Token::Function(name) if name.eq_ignore_ascii_case("var") => {
                let (inner, next) = function_inner(tokens, i).ok_or(VarError::Malformed)?;
                i = next;
                let (name_arg, fallback) = match first_top_level_comma(inner) {
                    Some(idx) => (&inner[..idx], Some(&inner[idx + 1..])),
                    None => (inner, None),
                };
                let prop = single_ident(name_arg).ok_or(VarError::Malformed)?;
                if !prop.starts_with("--") {
                    return Err(VarError::Malformed);
                }
                match lookup(prop) {
                    Some(value) => {
                        let sub = subst_var_depth(&value, lookup, depth + 1)?;
                        out.extend(sub);
                    }
                    None => match fallback {
                        Some(f) => {
                            // 逗号后的首尾空白不属于 fallback 值（与浏览器一致）
                            let sub = subst_var_depth(strip_ws(f), lookup, depth + 1)?;
                            out.extend(sub);
                        }
                        None => return Err(VarError::Undefined(prop.to_string())),
                    },
                }
            }
            Token::Function(name) => {
                let (inner, next) = function_inner(tokens, i).ok_or(VarError::Malformed)?;
                out.push(Token::Function(name.clone()));
                let sub = subst_var_depth(inner, lookup, depth + 1)?;
                out.extend(sub);
                out.push(Token::RParen);
                i = next;
            }
            Token::Eof => break,
            other => {
                out.push(other.clone());
                i += 1;
            }
        }
    }
    Ok(out)
}

fn single_ident(tokens: &[Token]) -> Option<&str> {
    let t = strip_ws(tokens);
    if t.len() == 1 {
        t[0].as_ident()
    } else {
        None
    }
}

/// `calc()` / `min()` / `max()` 求值所需的上下文。
#[derive(Debug, Clone, Copy)]
pub struct CalcCtx {
    /// 当前元素的 `font-size`（用于 `em`）
    pub font_size: f32,
    /// 根元素 `font-size`（用于 `rem`）
    pub root_font_size: f32,
    pub viewport_width: f32,
    pub viewport_height: f32,
    /// 百分比基准（父容器对应轴的尺寸）；`None` 时百分比无法求值
    pub percent_base: Option<f32>,
}

impl Default for CalcCtx {
    fn default() -> Self {
        Self {
            font_size: 16.0,
            root_font_size: 16.0,
            viewport_width: 1440.0,
            viewport_height: 1000.0,
            percent_base: None,
        }
    }
}

fn resolve_unit(value: f32, unit: &str, ctx: &CalcCtx) -> Option<f32> {
    match unit.to_ascii_lowercase().as_str() {
        "" | "px" => Some(value),
        "em" => Some(value * ctx.font_size),
        "rem" => Some(value * ctx.root_font_size),
        "vw" => Some(value * ctx.viewport_width / 100.0),
        "vh" => Some(value * ctx.viewport_height / 100.0),
        "vmin" => Some(value * ctx.viewport_width.min(ctx.viewport_height) / 100.0),
        "vmax" => Some(value * ctx.viewport_width.max(ctx.viewport_height) / 100.0),
        "cm" => Some(value * 96.0 / 2.54),
        "mm" => Some(value * 96.0 / 25.4),
        "in" => Some(value * 96.0),
        "pt" => Some(value * 96.0 / 72.0),
        "pc" => Some(value * 16.0),
        _ => None,
    }
}

/// 求一个数值表达式的值（长度统一折算成 px）。
///
/// 支持：数字 / 长度 / 百分比、`calc()`、`min()`、`max()`、`clamp()`、括号与四则运算。
pub fn eval_number(tokens: &[Token], ctx: &CalcCtx) -> Option<f32> {
    let t = strip_ws(tokens);
    if t.is_empty() {
        return None;
    }
    let mut parser = NumParser {
        tokens: t,
        pos: 0,
        ctx,
    };
    let value = parser.expr()?;
    if parser.pos == t.len() {
        Some(value)
    } else {
        None
    }
}

struct NumParser<'a> {
    tokens: &'a [Token],
    pos: usize,
    ctx: &'a CalcCtx,
}

impl<'a> NumParser<'a> {
    fn peek(&self) -> Option<&'a Token> {
        self.tokens.get(self.pos)
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(Token::Whitespace)) {
            self.pos += 1;
        }
    }

    fn expr(&mut self) -> Option<f32> {
        let mut acc = self.term()?;
        loop {
            self.skip_ws();
            match self.peek() {
                Some(Token::Delim('+')) => {
                    self.pos += 1;
                    acc += self.term()?;
                }
                Some(Token::Delim('-')) => {
                    self.pos += 1;
                    acc -= self.term()?;
                }
                _ => break,
            }
        }
        Some(acc)
    }

    fn term(&mut self) -> Option<f32> {
        let mut acc = self.factor()?;
        loop {
            self.skip_ws();
            match self.peek() {
                Some(Token::Delim('*')) => {
                    self.pos += 1;
                    acc *= self.factor()?;
                }
                Some(Token::Delim('/')) => {
                    self.pos += 1;
                    let divisor = self.factor()?;
                    if divisor == 0.0 {
                        return None;
                    }
                    acc /= divisor;
                }
                _ => break,
            }
        }
        Some(acc)
    }

    fn factor(&mut self) -> Option<f32> {
        self.skip_ws();
        let token = self.peek()?;
        let value = match token {
            Token::Number(v) => {
                self.pos += 1;
                *v
            }
            Token::Dimension(v, unit) => {
                self.pos += 1;
                resolve_unit(*v, unit, self.ctx)?
            }
            Token::Percentage(v) => {
                self.pos += 1;
                ctx_percent(self.ctx, *v)?
            }
            Token::LParen => {
                self.pos += 1;
                let inner = self.expr()?;
                self.skip_ws();
                if !matches!(self.peek(), Some(Token::RParen)) {
                    return None;
                }
                self.pos += 1;
                inner
            }
            Token::Function(name) => {
                let lower = name.to_ascii_lowercase();
                let (inner, next) = function_inner(self.tokens, self.pos)?;
                self.pos = next;
                let inner = strip_ws(inner);
                match lower.as_str() {
                    "calc" => {
                        let mut sub = NumParser {
                            tokens: inner,
                            pos: 0,
                            ctx: self.ctx,
                        };
                        let v = sub.expr()?;
                        if sub.pos != inner.len() {
                            return None;
                        }
                        v
                    }
                    "min" | "max" => {
                        let args = split_commas(inner);
                        if args.is_empty() {
                            return None;
                        }
                        let mut values = Vec::with_capacity(args.len());
                        for a in args {
                            values.push(eval_number(a, self.ctx)?);
                        }
                        if lower == "min" {
                            values.iter().copied().fold(f32::INFINITY, f32::min)
                        } else {
                            values.iter().copied().fold(f32::NEG_INFINITY, f32::max)
                        }
                    }
                    "clamp" => {
                        let args = split_commas(inner);
                        if args.len() != 3 {
                            return None;
                        }
                        let lo = eval_number(args[0], self.ctx)?;
                        let val = eval_number(args[1], self.ctx)?;
                        let hi = eval_number(args[2], self.ctx)?;
                        val.max(lo).min(hi)
                    }
                    _ => return None,
                }
            }
            _ => return None,
        };
        self.skip_ws();
        Some(value)
    }
}

fn ctx_percent(ctx: &CalcCtx, value: f32) -> Option<f32> {
    ctx.percent_base.map(|base| base * value / 100.0)
}

/// 解析时间，返回秒。
///
/// 支持 `<time>`（`ms` / `s`）、无单位数字，以及 `calc()` / `min()` / `max()` / `clamp()`
/// （`animation-delay: calc(var(--i, 0) * 18ms)` 替换 `var()` 之后就是这种形态）。
pub fn parse_time(tokens: &[Token]) -> Option<f32> {
    let t = strip_ws(tokens);
    if t.is_empty() {
        return None;
    }
    let mut parser = TimeParser { tokens: t, pos: 0 };
    let value = parser.expr()?;
    parser.skip_ws();
    if parser.pos == t.len() {
        Some(value)
    } else {
        None
    }
}

fn time_unit(value: f32, unit: &str) -> Option<f32> {
    match unit.to_ascii_lowercase().as_str() {
        "ms" => Some(value / 1000.0),
        "s" => Some(value),
        _ => None,
    }
}

struct TimeParser<'a> {
    tokens: &'a [Token],
    pos: usize,
}

impl<'a> TimeParser<'a> {
    fn peek(&self) -> Option<&'a Token> {
        self.tokens.get(self.pos)
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(Token::Whitespace)) {
            self.pos += 1;
        }
    }

    fn expr(&mut self) -> Option<f32> {
        let mut acc = self.term()?;
        loop {
            self.skip_ws();
            match self.peek() {
                Some(Token::Delim('+')) => {
                    self.pos += 1;
                    acc += self.term()?;
                }
                Some(Token::Delim('-')) => {
                    self.pos += 1;
                    acc -= self.term()?;
                }
                _ => break,
            }
        }
        Some(acc)
    }

    fn term(&mut self) -> Option<f32> {
        let mut acc = self.factor()?;
        loop {
            self.skip_ws();
            match self.peek() {
                Some(Token::Delim('*')) => {
                    self.pos += 1;
                    acc *= self.factor()?;
                }
                Some(Token::Delim('/')) => {
                    self.pos += 1;
                    let divisor = self.factor()?;
                    if divisor == 0.0 {
                        return None;
                    }
                    acc /= divisor;
                }
                _ => break,
            }
        }
        Some(acc)
    }

    fn factor(&mut self) -> Option<f32> {
        self.skip_ws();
        let value = match self.peek()? {
            Token::Number(v) => {
                self.pos += 1;
                *v
            }
            Token::Dimension(v, unit) => {
                self.pos += 1;
                time_unit(*v, unit)?
            }
            Token::LParen => {
                self.pos += 1;
                let inner = self.expr()?;
                self.skip_ws();
                if !matches!(self.peek(), Some(Token::RParen)) {
                    return None;
                }
                self.pos += 1;
                inner
            }
            Token::Function(name) => {
                let lower = name.to_ascii_lowercase();
                let (inner, next) = function_inner(self.tokens, self.pos)?;
                self.pos = next;
                let inner = strip_ws(inner);
                match lower.as_str() {
                    "calc" => {
                        let mut sub = TimeParser {
                            tokens: inner,
                            pos: 0,
                        };
                        let v = sub.expr()?;
                        if sub.pos != inner.len() {
                            return None;
                        }
                        v
                    }
                    "min" | "max" => {
                        let args = split_commas(inner);
                        if args.is_empty() {
                            return None;
                        }
                        let mut values = Vec::with_capacity(args.len());
                        for arg in args {
                            values.push(parse_time(arg)?);
                        }
                        if lower == "min" {
                            values.iter().copied().fold(f32::INFINITY, f32::min)
                        } else {
                            values.iter().copied().fold(f32::NEG_INFINITY, f32::max)
                        }
                    }
                    "clamp" => {
                        let args = split_commas(inner);
                        if args.len() != 3 {
                            return None;
                        }
                        let lo = parse_time(args[0])?;
                        let value = parse_time(args[1])?;
                        let hi = parse_time(args[2])?;
                        value.max(lo).min(hi)
                    }
                    _ => return None,
                }
            }
            _ => return None,
        };
        self.skip_ws();
        Some(value)
    }
}

/// 解析角度，返回度。
pub fn parse_angle(tokens: &[Token]) -> Option<f32> {
    let t = strip_ws(tokens);
    match t.first()? {
        Token::Dimension(v, unit) => match unit.to_ascii_lowercase().as_str() {
            "deg" => Some(*v),
            "grad" => Some(*v * 0.9),
            "rad" => Some(v.to_degrees()),
            "turn" => Some(*v * 360.0),
            _ => None,
        },
        Token::Number(v) => Some(*v),
        _ => None,
    }
}

/// 颜色类型来自 folio-values（唯一解析实现），这里只做 token 流适配。
pub use folio_values::{Color as Rgba, ColorValue};

/// 解析颜色 token 流。
///
/// `rgba(var(--f-ic-rgb), .1)` 需先完成 `var()` 替换再调用本函数。
pub fn parse_color(tokens: &[Token]) -> Option<ColorValue> {
    folio_values::parse_color(&to_text(tokens))
}

/// 解析 `box-shadow` / `text-shadow` 的多层列表。
pub fn parse_shadow_list(tokens: &[Token]) -> Option<Vec<folio_values::Shadow>> {
    folio_values::parse_shadow_list(&to_text(tokens))
}

/// 解析渐变（linear / conic 及 repeating 变体）。
pub fn parse_gradient(tokens: &[Token]) -> Option<folio_values::Gradient> {
    folio_values::parse_gradient(&to_text(tokens))
}

/// 解析 `transform` 函数列表（参数里的 `calc()` 需先求值）。
pub fn parse_transform(tokens: &[Token]) -> Option<folio_values::Transform> {
    folio_values::parse_transform(&to_text(tokens))
}

/// 解析缓动函数。
pub fn parse_easing(tokens: &[Token]) -> Option<folio_values::Easing> {
    folio_values::parse_easing(&to_text(tokens))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;

    fn toks(src: &str) -> Vec<Token> {
        tokenize(src)
            .into_iter()
            .map(|s| s.token)
            .filter(|t| *t != Token::Eof)
            .collect()
    }

    fn lookup_from(pairs: Vec<(&'static str, &'static str)>) -> impl FnMut(&str) -> Option<Vec<Token>> {
        move |name: &str| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| toks(v))
        }
    }

    #[test]
    fn var_substitution() {
        let t = toks("var(--a) var(--b, 12px)");
        let mut lookup = lookup_from(vec![("--a", "red")]);
        let out = subst_var(&t, &mut lookup).unwrap();
        assert_eq!(crate::util::to_text(&out), "red 12px");
    }

    #[test]
    fn var_nested_and_fallback_chain() {
        let t = toks("var(--a, var(--b, 3px))");
        let mut lookup = lookup_from(vec![]);
        let out = subst_var(&t, &mut lookup).unwrap();
        assert_eq!(crate::util::to_text(&out), "3px");
    }

    #[test]
    fn var_undefined_without_fallback_errors() {
        let t = toks("var(--missing)");
        let mut lookup = lookup_from(vec![]);
        assert_eq!(
            subst_var(&t, &mut lookup),
            Err(VarError::Undefined("--missing".into()))
        );
    }

    #[test]
    fn var_inside_function_is_substituted() {
        let t = toks("rgba(var(--f-ic-rgb), .1)");
        let mut lookup = lookup_from(vec![("--f-ic-rgb", "246, 130, 31")]);
        let out = subst_var(&t, &mut lookup).unwrap();
        assert_eq!(crate::util::to_text(&out), "rgba(246, 130, 31, 0.1)");
        assert_eq!(
            parse_color(&out),
            Some(ColorValue::Rgba(Rgba::new(246, 130, 31, 0.1)))
        );
    }

    #[test]
    fn var_cycle_is_bounded() {
        let t = toks("var(--a)");
        let mut lookup = lookup_from(vec![("--a", "var(--b)"), ("--b", "var(--a)")]);
        assert_eq!(subst_var(&t, &mut lookup), Err(VarError::TooDeep));
    }

    #[test]
    fn calc_and_min_max() {
        let ctx = CalcCtx {
            font_size: 10.0,
            root_font_size: 16.0,
            viewport_width: 1000.0,
            viewport_height: 500.0,
            percent_base: Some(200.0),
        };
        assert_eq!(eval_number(&toks("12px"), &ctx), Some(12.0));
        assert_eq!(eval_number(&toks("1.5em"), &ctx), Some(15.0));
        assert_eq!(eval_number(&toks("1rem"), &ctx), Some(16.0));
        assert_eq!(eval_number(&toks("10vw"), &ctx), Some(100.0));
        assert_eq!(eval_number(&toks("50%"), &ctx), Some(100.0));
        assert_eq!(
            eval_number(&toks("calc(11px * 1.5)"), &ctx),
            Some(16.5)
        );
        assert_eq!(
            eval_number(&toks("calc(100% - 20px)"), &ctx),
            Some(180.0)
        );
        assert_eq!(eval_number(&toks("min(10px, 20px)"), &ctx), Some(10.0));
        assert_eq!(eval_number(&toks("max(10px, 20px)"), &ctx), Some(20.0));
        assert_eq!(
            eval_number(&toks("calc(var(--x) * 2)"), &ctx),
            None
        );
    }

    #[test]
    fn colors() {
        assert_eq!(
            parse_color(&toks("#f6f3f0")),
            Some(ColorValue::Rgba(Rgba::new(246, 243, 240, 1.0)))
        );
        assert_eq!(
            parse_color(&toks("#fff")),
            Some(ColorValue::Rgba(Rgba::new(255, 255, 255, 1.0)))
        );
        assert_eq!(
            parse_color(&toks("rgba(229, 115, 15, .12)")),
            Some(ColorValue::Rgba(Rgba::new(229, 115, 15, 0.12)))
        );
        assert_eq!(
            parse_color(&toks("rgb(1 2 3 / 50%)")),
            Some(ColorValue::Rgba(Rgba::new(1, 2, 3, 0.5)))
        );
        assert_eq!(
            parse_color(&toks("transparent")),
            Some(ColorValue::Rgba(Rgba::new(0, 0, 0, 0.0)))
        );
        assert_eq!(parse_color(&toks("currentColor")), Some(ColorValue::CurrentColor));
        assert_eq!(parse_color(&toks("notacolor")), None);
    }

    #[test]
    fn time_and_angle() {
        assert_eq!(parse_time(&toks("220ms")), Some(0.22));
        assert_eq!(parse_time(&toks("1.4s")), Some(1.4));
        assert_eq!(parse_angle(&toks("360deg")), Some(360.0));
        assert_eq!(parse_angle(&toks("0.5turn")), Some(180.0));
    }

    #[test]
    fn time_expressions() {
        let close = |src: &str, expected: f32| {
            let value = parse_time(&toks(src)).unwrap_or_else(|| panic!("{src} 应可解析"));
            assert!((value - expected).abs() < 1e-6, "{src} → {value}，期望 {expected}");
        };
        // `animation-delay: calc(var(--i, 0) * 18ms)` 替换后的形态
        close("calc(0 * 18ms)", 0.0);
        close("calc(3 * 18ms)", 0.054);
        close("calc(12 * 18ms)", 0.216);
        close("calc(1s - 220ms)", 0.78);
        close("min(1s, 220ms)", 0.22);
        close("max(1s, 220ms)", 1.0);
        close("clamp(0s, 2s, 1s)", 1.0);
        close("0", 0.0);
        assert_eq!(parse_time(&toks("220ms 1s")), None);
        assert_eq!(parse_time(&toks("12px")), None);
        assert_eq!(parse_time(&toks("calc(1s / 0)")), None);
        assert_eq!(parse_time(&toks("steps(2)")), None);
    }

    #[test]
    fn shadows_from_tokens() {
        let list = parse_shadow_list(&toks(
            "0 1px 2px rgba(16, 24, 40, .04), 0 4px 12px -6px rgba(16, 24, 40, .10)",
        ))
        .unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].color, ColorValue::Rgba(Rgba::new(16, 24, 40, 0.04)));
        assert_eq!(list[1].blur, 12.0);
        assert_eq!(list[1].spread, -6.0);

        // 含 var() 的值必须先完成替换才能解析
        assert!(parse_shadow_list(&toks("inset 0 0 0 1px var(--f-hairline)")).is_none());

        let inset =
            parse_shadow_list(&toks("inset 0 0 0 1px rgba(16, 24, 40, .06)")).unwrap();
        assert!(inset[0].inset);
        assert_eq!(inset[0].spread, 1.0);
        assert_eq!(parse_shadow_list(&toks("none")), Some(Vec::new()));
    }

    #[test]
    fn gradients_from_tokens() {
        assert!(parse_gradient(&toks(
            "linear-gradient(135deg, var(--f-brand-1) 0%, var(--f-brand-2) 100%)"
        ))
        .is_none());

        let g = parse_gradient(&toks("linear-gradient(135deg, #ef8a2b 0%, #dc6a12 100%)"))
            .unwrap();
        assert_eq!(
            g.line,
            folio_values::GradientLine::Linear { angle_deg: 135.0 }
        );
        assert!(!g.repeating);
        assert_eq!(g.stops.len(), 2);

        let conic =
            parse_gradient(&toks("repeating-conic-gradient(#111 0 25%, #fff 0 50%)")).unwrap();
        assert!(conic.repeating);
        assert_eq!(
            conic.stops[0].end,
            Some(folio_values::StopPos::Percent(25.0))
        );
    }

    #[test]
    fn transforms_and_easing_from_tokens() {
        let t = parse_transform(&toks("translateY(-2px) scale(.985)")).unwrap();
        assert_eq!(
            t.ops,
            vec![
                folio_values::TransformFn::TranslateY(folio_values::Length::Px(-2.0)),
                folio_values::TransformFn::Scale(0.985, 0.985),
            ]
        );

        let e = parse_easing(&toks("cubic-bezier(.22, 1, .36, 1)")).unwrap();
        assert_eq!(
            e,
            folio_values::Easing::CubicBezier {
                x1: 0.22,
                y1: 1.0,
                x2: 0.36,
                y2: 1.0
            }
        );
    }
}
