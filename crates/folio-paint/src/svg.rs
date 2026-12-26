//! SVG 图标渲染（子集）。
//!
//! FolioUI 的图标全部是内联 `<svg viewBox>` + `<path>` / `<circle>`，只用到下面这些特性：
//!
//! - 元素：`svg` `g` `path` `circle` `rect` `ellipse` `line` `polyline` `polygon`
//!   （`defs` / `use` / `title` / `desc` / `symbol` 忽略，不产生绘制）
//! - 路径数据：`M m L l H h V v C c S s Q q T t A a Z z`，含隐式重复与紧凑数字写法（`1.5.5`、`.01`、`1e-3`）
//! - 表现属性：`fill` `stroke` `stroke-width` `stroke-linecap` `stroke-linejoin` `stroke-miterlimit`
//!   `fill-rule` `opacity`；值支持 `none` / `currentColor` / 颜色字面量，按 SVG 继承规则从 `<svg>` 向下传递
//! - 视口：`viewBox` + `preserveAspectRatio`（默认 `xMidYMid meet`），外层 `<svg>` 默认 `overflow: hidden`
//!
//! CSS 侧的 `fill` 属性走 `ComputedStyle::fill`（已由样式引擎解析并继承）。**表现属性优先于 CSS `fill`**：
//! 原版只在 `.f-page-icon svg` 上用 CSS 设 `fill`，而那几处图标都没有 `fill` 属性，所以两者不会冲突。
//! 原版 CSS / JS 从不设置 `stroke*`，因此这里只从表现属性读取它们。

use std::f32::consts::PI;

use folio_style::{ComputedStyle, NodeId, Tree};
use folio_values::{parse_color, Color};
use skia_safe::{
    Canvas, ClipOp, Matrix, Paint, PaintCap, PaintJoin, PaintStyle, Path, PathBuilder, PathFillType,
    Point, Rect,
};

/// 一层 `<svg>` / `<g>` 传下来的表现属性。
#[derive(Clone, Copy)]
struct Inherited {
    fill: Option<Color>,
    stroke: Option<Color>,
    stroke_width: f32,
    cap: PaintCap,
    join: PaintJoin,
    miter: f32,
    fill_rule: PathFillType,
    opacity: f32,
}

impl Inherited {
    fn root(style: &ComputedStyle, current: Color) -> Self {
        Self {
            fill: Some(style.fill.resolve(current)),
            stroke: None,
            stroke_width: 1.0,
            cap: PaintCap::Butt,
            join: PaintJoin::Miter,
            miter: 4.0,
            fill_rule: PathFillType::Winding,
            opacity: 1.0,
        }
    }

    /// 用一个元素的属性覆盖继承值。
    fn apply(self, tree: &Tree, id: NodeId, current: Color) -> Self {
        let mut next = self;
        if let Some(v) = tree.attr(id, "fill") {
            next.fill = parse_paint(v, current);
        }
        if let Some(v) = tree.attr(id, "stroke") {
            next.stroke = parse_paint(v, current);
        }
        if let Some(v) = tree.attr(id, "stroke-width").and_then(parse_number) {
            next.stroke_width = v.max(0.0);
        }
        if let Some(v) = tree.attr(id, "stroke-linecap") {
            next.cap = match v.trim().to_ascii_lowercase().as_str() {
                "round" => PaintCap::Round,
                "square" => PaintCap::Square,
                _ => PaintCap::Butt,
            };
        }
        if let Some(v) = tree.attr(id, "stroke-linejoin") {
            next.join = match v.trim().to_ascii_lowercase().as_str() {
                "round" => PaintJoin::Round,
                "bevel" => PaintJoin::Bevel,
                _ => PaintJoin::Miter,
            };
        }
        if let Some(v) = tree.attr(id, "stroke-miterlimit").and_then(parse_number) {
            next.miter = v.max(1.0);
        }
        if let Some(v) = tree.attr(id, "fill-rule") {
            next.fill_rule = if v.trim().eq_ignore_ascii_case("evenodd") {
                PathFillType::EvenOdd
            } else {
                PathFillType::Winding
            };
        }
        if let Some(v) = tree.attr(id, "opacity").and_then(parse_number) {
            next.opacity = v.clamp(0.0, 1.0);
        }
        next
    }
}

fn parse_number(src: &str) -> Option<f32> {
    let trimmed = src.trim();
    let body = trimmed
        .strip_suffix("px")
        .or_else(|| trimmed.strip_suffix("pt"))
        .unwrap_or(trimmed);
    body.trim().parse::<f32>().ok().filter(|v| v.is_finite())
}

/// `none` / `transparent` → `None`；其余走通用颜色解析（`currentColor` 由 `ColorValue` 表达）。
fn parse_paint(src: &str, current: Color) -> Option<Color> {
    let trimmed = src.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return None;
    }
    if trimmed.eq_ignore_ascii_case("transparent") {
        return Some(Color::TRANSPARENT);
    }
    parse_color(trimmed).map(|value| value.resolve(current))
}

/// 渲染一个 `<svg>` 元素的内容。`viewport` 是它的 CSS 内容盒（已吸附设备像素）。
pub(crate) fn paint_svg(
    canvas: &Canvas,
    tree: &Tree,
    source: NodeId,
    viewport: Rect,
    style: &ComputedStyle,
) {
    if viewport.is_empty() {
        return;
    }
    let current = style.color;
    let inherited = Inherited::root(style, current).apply(tree, source, current);
    let matrix = view_box_matrix(tree, source, viewport);

    canvas.save();
    // 外层 <svg> 默认 overflow: hidden，裁到视口。
    canvas.clip_rect(viewport, ClipOp::Intersect, true);
    canvas.concat(&matrix);
    for &child in tree.children(source) {
        paint_element(canvas, tree, child, inherited, current);
    }
    canvas.restore();
}

fn paint_element(canvas: &Canvas, tree: &Tree, id: NodeId, inherited: Inherited, current: Color) {
    let attrs = Inherited::apply(inherited, tree, id, current);
    match tree.node(id).tag.as_str() {
        "g" => {
            for &child in tree.children(id) {
                paint_element(canvas, tree, child, attrs, current);
            }
        }
        "path" => {
            let Some(d) = tree.attr(id, "d") else { return };
            let Some(path) = build_path(d, attrs.fill_rule) else { return };
            draw(canvas, &path, attrs);
        }
        "circle" => {
            let cx = tree.attr(id, "cx").and_then(parse_number).unwrap_or(0.0);
            let cy = tree.attr(id, "cy").and_then(parse_number).unwrap_or(0.0);
            let r = tree.attr(id, "r").and_then(parse_number).unwrap_or(0.0);
            if r <= 0.0 {
                return;
            }
            let mut builder = PathBuilder::new_with_fill_type(attrs.fill_rule);
            builder.add_circle(Point::new(cx, cy), r, None);
            draw(canvas, &builder.detach(), attrs);
        }
        "ellipse" => {
            let cx = tree.attr(id, "cx").and_then(parse_number).unwrap_or(0.0);
            let cy = tree.attr(id, "cy").and_then(parse_number).unwrap_or(0.0);
            let rx = tree.attr(id, "rx").and_then(parse_number).unwrap_or(0.0);
            let ry = tree.attr(id, "ry").and_then(parse_number).unwrap_or(0.0);
            if rx <= 0.0 || ry <= 0.0 {
                return;
            }
            let mut builder = PathBuilder::new_with_fill_type(attrs.fill_rule);
            builder.add_oval(
                Rect::from_xywh(cx - rx, cy - ry, rx * 2.0, ry * 2.0),
                None,
                None,
            );
            draw(canvas, &builder.detach(), attrs);
        }
        "rect" => {
            let x = tree.attr(id, "x").and_then(parse_number).unwrap_or(0.0);
            let y = tree.attr(id, "y").and_then(parse_number).unwrap_or(0.0);
            let w = tree.attr(id, "width").and_then(parse_number).unwrap_or(0.0);
            let h = tree.attr(id, "height").and_then(parse_number).unwrap_or(0.0);
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let mut builder = PathBuilder::new_with_fill_type(attrs.fill_rule);
            builder.add_rect(Rect::from_xywh(x, y, w, h), None, None);
            draw(canvas, &builder.detach(), attrs);
        }
        "line" => {
            let x1 = tree.attr(id, "x1").and_then(parse_number).unwrap_or(0.0);
            let y1 = tree.attr(id, "y1").and_then(parse_number).unwrap_or(0.0);
            let x2 = tree.attr(id, "x2").and_then(parse_number).unwrap_or(0.0);
            let y2 = tree.attr(id, "y2").and_then(parse_number).unwrap_or(0.0);
            let mut builder = PathBuilder::new_with_fill_type(attrs.fill_rule);
            builder.move_to(Point::new(x1, y1));
            builder.line_to(Point::new(x2, y2));
            draw(canvas, &builder.detach(), attrs);
        }
        "polyline" | "polygon" => {
            let Some(points) = tree.attr(id, "points").and_then(parse_points) else {
                return;
            };
            if points.len() < 2 {
                return;
            }
            let mut builder = PathBuilder::new_with_fill_type(attrs.fill_rule);
            builder.move_to(points[0]);
            for p in &points[1..] {
                builder.line_to(*p);
            }
            if tree.node(id).tag == "polygon" {
                builder.close();
            }
            draw(canvas, &builder.detach(), attrs);
        }
        _ => {}
    }
}

fn draw(canvas: &Canvas, path: &Path, attrs: Inherited) {
    if let Some(color) = attrs.fill {
        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        paint.set_style(PaintStyle::Fill);
        paint.set_color(skia_safe::Color::new(
            with_opacity(color, attrs.opacity).to_argb(),
        ));
        canvas.draw_path(path, &paint);
    }
    if let Some(color) = attrs.stroke {
        if attrs.stroke_width > 0.0 {
            let mut paint = Paint::default();
            paint.set_anti_alias(true);
            paint.set_style(PaintStyle::Stroke);
            paint.set_stroke_width(attrs.stroke_width);
            paint.set_stroke_cap(attrs.cap);
            paint.set_stroke_join(attrs.join);
            paint.set_stroke_miter(attrs.miter);
            paint.set_color(skia_safe::Color::new(
                with_opacity(color, attrs.opacity).to_argb(),
            ));
            canvas.draw_path(path, &paint);
        }
    }
}

fn with_opacity(color: Color, opacity: f32) -> Color {
    Color::new(color.r, color.g, color.b, color.a * opacity.clamp(0.0, 1.0))
}

/// `viewBox` + `preserveAspectRatio` → 视口矩阵。
fn view_box_matrix(tree: &Tree, id: NodeId, viewport: Rect) -> Matrix {
    let identity = Matrix::new_all(
        1.0,
        0.0,
        viewport.left(),
        0.0,
        1.0,
        viewport.top(),
        0.0,
        0.0,
        1.0,
    );
    let Some(view_box) = tree.attr(id, "viewBox") else {
        // 无 viewBox：用户坐标原点即视口左上角，1 单位 = 1 CSS px。
        return identity;
    };
    let parts: Vec<f32> = view_box
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .filter_map(parse_number)
        .collect();
    if parts.len() != 4 || parts[2] <= 0.0 || parts[3] <= 0.0 {
        return identity;
    }
    let (min_x, min_y, vb_w, vb_h) = (parts[0], parts[1], parts[2], parts[3]);
    let par = tree.attr(id, "preserveAspectRatio").unwrap_or("xMidYMid meet");
    let mut tokens = par.split_ascii_whitespace();
    let align = tokens.next().unwrap_or("xMidYMid");
    let mode = tokens.next().unwrap_or("meet");

    let (sx, sy, ax, ay) = if align.eq_ignore_ascii_case("none") {
        (viewport.width() / vb_w, viewport.height() / vb_h, 0.0, 0.0)
    } else {
        let uniform = if mode.eq_ignore_ascii_case("slice") {
            (viewport.width() / vb_w).max(viewport.height() / vb_h)
        } else {
            (viewport.width() / vb_w).min(viewport.height() / vb_h)
        };
        let lower = align.to_ascii_lowercase();
        let ax = if lower.starts_with("xmin") {
            0.0
        } else if lower.starts_with("xmax") {
            1.0
        } else {
            0.5
        };
        let ay = if lower[1..].starts_with("ymin") {
            0.0
        } else if lower[1..].starts_with("ymax") {
            1.0
        } else {
            0.5
        };
        (uniform, uniform, ax, ay)
    };

    let tx = viewport.left() + (viewport.width() - vb_w * sx) * ax - min_x * sx;
    let ty = viewport.top() + (viewport.height() - vb_h * sy) * ay - min_y * sy;
    Matrix::new_all(sx, 0.0, tx, 0.0, sy, ty, 0.0, 0.0, 1.0)
}

fn parse_points(src: &str) -> Option<Vec<Point>> {
    let mut scanner = Scanner::new(src);
    let mut out = Vec::new();
    while let Some(x) = scanner.number() {
        let y = scanner.number()?;
        out.push(Point::new(x, y));
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// SVG 路径数据扫描器。
struct Scanner<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Scanner<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_separators(&mut self) {
        while let Some(c) = self.peek() {
            if c == b' ' || c == b'\t' || c == b'\n' || c == b'\r' || c == 0x0C || c == b',' {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    /// 解析一个 SVG 数字。支持紧凑写法：`.01`、`1.5.5`、`-1.2e-3`。
    fn number(&mut self) -> Option<f32> {
        self.skip_separators();
        let start = self.pos;
        if matches!(self.peek(), Some(b'+') | Some(b'-')) {
            self.pos += 1;
        }
        let mut digits = 0usize;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
            digits += 1;
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1;
                digits += 1;
            }
        }
        if digits == 0 {
            self.pos = start;
            return None;
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            let save = self.pos;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.pos += 1;
            }
            let exp_start = self.pos;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1;
            }
            if self.pos == exp_start {
                self.pos = save;
            }
        }
        std::str::from_utf8(&self.bytes[start..self.pos])
            .ok()
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|v| v.is_finite())
    }

    /// 圆弧标志位只占一个字符，可以不带分隔符。
    fn flag(&mut self) -> Option<bool> {
        self.skip_separators();
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                Some(false)
            }
            Some(b'1') => {
                self.pos += 1;
                Some(true)
            }
            _ => None,
        }
    }

    fn command(&mut self) -> Option<u8> {
        self.skip_separators();
        let c = self.peek()?;
        if c.is_ascii_alphabetic() {
            self.pos += 1;
            Some(c)
        } else {
            None
        }
    }
}

/// 把路径数据编译成 Skia 路径。遇到非法数据时**保留已解析部分**（图标宁可少画一截，也不能整块消失）。
fn build_path(d: &str, fill_rule: PathFillType) -> Option<Path> {
    let mut scanner = Scanner::new(d);
    let mut builder = PathBuilder::new_with_fill_type(fill_rule);
    let mut cur = Point::new(0.0, 0.0);
    let mut start = cur;
    let mut last_cubic_ctrl: Option<Point> = None;
    let mut last_quad_ctrl: Option<Point> = None;
    let mut cmd: Option<u8> = None;
    let mut any = false;

    loop {
        scanner.skip_separators();
        let Some(c) = scanner.peek() else { break };
        if c.is_ascii_alphabetic() {
            cmd = scanner.command();
        } else if cmd.is_none() {
            break;
        }
        let Some(command) = cmd else { break };
        let relative = command.is_ascii_lowercase();
        let base = if relative { cur } else { Point::new(0.0, 0.0) };

        match command.to_ascii_uppercase() {
            b'M' => {
                let (Some(x), Some(y)) = (scanner.number(), scanner.number()) else {
                    break;
                };
                cur = Point::new(base.x + x, base.y + y);
                start = cur;
                builder.move_to(cur);
                any = true;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
                // 后续坐标对隐式当作 L/l。
                cmd = Some(if relative { b'l' } else { b'L' });
                continue;
            }
            b'L' => {
                let (Some(x), Some(y)) = (scanner.number(), scanner.number()) else {
                    break;
                };
                cur = Point::new(base.x + x, base.y + y);
                builder.line_to(cur);
            }
            b'H' => {
                let Some(x) = scanner.number() else { break };
                cur = Point::new(base.x + x, cur.y);
                builder.line_to(cur);
            }
            b'V' => {
                let Some(y) = scanner.number() else { break };
                cur = Point::new(cur.x, base.y + y);
                builder.line_to(cur);
            }
            b'C' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    scanner.number(),
                    scanner.number(),
                    scanner.number(),
                    scanner.number(),
                    scanner.number(),
                    scanner.number(),
                ) else {
                    break;
                };
                let c1 = Point::new(base.x + x1, base.y + y1);
                let c2 = Point::new(base.x + x2, base.y + y2);
                cur = Point::new(base.x + x, base.y + y);
                builder.cubic_to(c1, c2, cur);
                last_cubic_ctrl = Some(c2);
                last_quad_ctrl = None;
            }
            b'S' => {
                let (Some(x2), Some(y2), Some(x), Some(y)) = (
                    scanner.number(),
                    scanner.number(),
                    scanner.number(),
                    scanner.number(),
                ) else {
                    break;
                };
                let c1 = last_cubic_ctrl
                    .map_or(cur, |p| Point::new(2.0 * cur.x - p.x, 2.0 * cur.y - p.y));
                let c2 = Point::new(base.x + x2, base.y + y2);
                cur = Point::new(base.x + x, base.y + y);
                builder.cubic_to(c1, c2, cur);
                last_cubic_ctrl = Some(c2);
                last_quad_ctrl = None;
            }
            b'Q' => {
                let (Some(x1), Some(y1), Some(x), Some(y)) = (
                    scanner.number(),
                    scanner.number(),
                    scanner.number(),
                    scanner.number(),
                ) else {
                    break;
                };
                let c = Point::new(base.x + x1, base.y + y1);
                cur = Point::new(base.x + x, base.y + y);
                builder.quad_to(c, cur);
                last_quad_ctrl = Some(c);
                last_cubic_ctrl = None;
            }
            b'T' => {
                let (Some(x), Some(y)) = (scanner.number(), scanner.number()) else {
                    break;
                };
                let c = last_quad_ctrl
                    .map_or(cur, |p| Point::new(2.0 * cur.x - p.x, 2.0 * cur.y - p.y));
                cur = Point::new(base.x + x, base.y + y);
                builder.quad_to(c, cur);
                last_quad_ctrl = Some(c);
                last_cubic_ctrl = None;
            }
            b'A' => {
                let (Some(rx), Some(ry), Some(rot)) =
                    (scanner.number(), scanner.number(), scanner.number())
                else {
                    break;
                };
                let (Some(large), Some(sweep)) = (scanner.flag(), scanner.flag()) else {
                    break;
                };
                let (Some(x), Some(y)) = (scanner.number(), scanner.number()) else {
                    break;
                };
                let to = Point::new(base.x + x, base.y + y);
                arc_to_conics(&mut builder, cur, rx, ry, rot, large, sweep, to);
                cur = to;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            b'Z' => {
                builder.close();
                cur = start;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
                cmd = None;
                continue;
            }
            _ => break,
        }
        any = true;
    }

    if !any {
        return None;
    }
    Some(builder.detach())
}

/// SVG 端点参数化圆弧 → 分段圆锥曲线（规范 F.6.5）。
///
/// 与 Skia / Chromium 同一算法：每段不超过 90°，控制点取两端切线的交点，权重 `cos(δ/2)`。
/// 圆锥曲线对圆弧是**精确**的，三次贝塞尔近似在长弧上会有可见偏差。
#[allow(clippy::too_many_arguments)]
fn arc_to_conics(
    builder: &mut PathBuilder,
    from: Point,
    rx: f32,
    ry: f32,
    rotation_deg: f32,
    large_arc: bool,
    sweep: bool,
    to: Point,
) {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0.0 || ry == 0.0 {
        builder.line_to(to);
        return;
    }
    let (sin_phi, cos_phi) = rotation_deg.to_radians().sin_cos();
    let dx2 = (from.x - to.x) / 2.0;
    let dy2 = (from.y - to.y) / 2.0;
    let x1p = cos_phi * dx2 + sin_phi * dy2;
    let y1p = -sin_phi * dx2 + cos_phi * dy2;

    // 半径不足以连接两端时按比例放大。
    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1.0 {
        let scale = lambda.sqrt();
        rx *= scale;
        ry *= scale;
    }

    let sign = if large_arc == sweep { -1.0 } else { 1.0 };
    let num = (rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p).max(0.0);
    let den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
    let coef = if den > 0.0 { sign * (num / den).sqrt() } else { 0.0 };
    let cxp = coef * (rx * y1p / ry);
    let cyp = coef * (-ry * x1p / rx);
    let cx = cos_phi * cxp - sin_phi * cyp + (from.x + to.x) / 2.0;
    let cy = sin_phi * cxp + cos_phi * cyp + (from.y + to.y) / 2.0;

    let angle = |ux: f32, uy: f32, vx: f32, vy: f32| -> f32 {
        let dot = ux * vx + uy * vy;
        let len = (ux * ux + uy * uy).sqrt() * (vx * vx + vy * vy).sqrt();
        if len == 0.0 {
            return 0.0;
        }
        let mut a = (dot / len).clamp(-1.0, 1.0).acos();
        if ux * vy - uy * vx < 0.0 {
            a = -a;
        }
        a
    };

    let theta1 = angle(1.0, 0.0, (x1p - cxp) / rx, (y1p - cyp) / ry);
    let mut dtheta = angle(
        (x1p - cxp) / rx,
        (y1p - cyp) / ry,
        (-x1p - cxp) / rx,
        (-y1p - cyp) / ry,
    );
    if !sweep && dtheta > 0.0 {
        dtheta -= 2.0 * PI;
    } else if sweep && dtheta < 0.0 {
        dtheta += 2.0 * PI;
    }
    if dtheta == 0.0 {
        return;
    }

    let segments = (dtheta.abs() / (PI / 2.0)).ceil().max(1.0) as usize;
    let delta = dtheta / segments as f32;
    let weight = (delta / 2.0).cos();
    let tangent = (delta / 2.0).tan();
    let mut theta = theta1;
    for _ in 0..segments {
        let theta2 = theta + delta;
        // 单位圆上的控制点：起点沿切线走 tan(δ/2)，再经椭圆变换映射回用户坐标。
        let (sin_t, cos_t) = theta.sin_cos();
        let control = ellipse_point(
            cx,
            cy,
            rx,
            ry,
            cos_phi,
            sin_phi,
            Point::new(cos_t - tangent * sin_t, sin_t + tangent * cos_t),
        );
        let (sin_t2, cos_t2) = theta2.sin_cos();
        let p2 = ellipse_point(
            cx,
            cy,
            rx,
            ry,
            cos_phi,
            sin_phi,
            Point::new(cos_t2, sin_t2),
        );
        builder.conic_to(control, p2, weight);
        theta = theta2;
    }
}

fn ellipse_point(
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    cos_phi: f32,
    sin_phi: f32,
    unit: Point,
) -> Point {
    Point::new(
        cx + rx * unit.x * cos_phi - ry * unit.y * sin_phi,
        cy + rx * unit.x * sin_phi + ry * unit.y * cos_phi,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds_of(d: &str) -> (f32, f32, f32, f32) {
        let path = build_path(d, PathFillType::Winding).expect("路径应可解析");
        let b = path.compute_tight_bounds();
        (b.left(), b.top(), b.width(), b.height())
    }

    #[test]
    fn compact_number_forms_parse() {
        let mut s = Scanner::new("1.5.5-.75 2e1,3");
        assert_eq!(s.number(), Some(1.5));
        assert_eq!(s.number(), Some(0.5));
        assert_eq!(s.number(), Some(-0.75));
        assert_eq!(s.number(), Some(20.0));
        assert_eq!(s.number(), Some(3.0));
        assert_eq!(s.number(), None);
    }

    #[test]
    fn plain_segments_have_expected_bounds() {
        let (l, t, w, h) = bounds_of("M2 4 L10 4 L10 8 Z");
        assert!((l - 2.0).abs() < 0.01 && (t - 4.0).abs() < 0.01);
        assert!((w - 8.0).abs() < 0.01 && (h - 4.0).abs() < 0.01);
    }

    #[test]
    fn relative_and_shorthand_commands_parse() {
        // m/l/h/v 混合，最后 z 回到起点。
        let (_, _, w, h) = bounds_of("M1 1 h8 v6 z");
        assert!((w - 8.0).abs() < 0.01 && (h - 6.0).abs() < 0.01);
        let (_, _, w2, h2) = bounds_of("M10 10 l4 0 l0 4 z");
        assert!((w2 - 4.0).abs() < 0.01 && (h2 - 4.0).abs() < 0.01);
    }

    #[test]
    fn smooth_cubic_reflects_previous_control_point() {
        // S 的第一个控制点 = 上一个 C 的第二个控制点关于当前点的镜像。
        let (_, _, w, _) = bounds_of("M0 0 C0 10 10 10 10 0 S20 10 20 0");
        assert!(w > 19.0, "平滑三次应延伸到 x=20，实际宽度 {w}");
    }

    #[test]
    fn arc_flag_without_separators_parses() {
        // `a2 2 0 0 0 1.7 3`：两个标志位紧跟数字，扫描器必须能切开。
        let path = build_path("M1 2 a2 2 0 0 0 1.7 3", PathFillType::Winding);
        let b = path.expect("路径应可解析").compute_tight_bounds();
        assert!(b.width() > 0.0 && b.height() > 0.0);
    }

    #[test]
    fn full_circle_arc_matches_expected_bounds() {
        // 半径 5 的整圆：两个半圆弧。
        let (_, _, w, h) = bounds_of("M5 0 A5 5 0 1 1 5 10 A5 5 0 1 1 5 0 Z");
        assert!((w - 10.0).abs() < 0.05, "宽 {w}");
        assert!((h - 10.0).abs() < 0.05, "高 {h}");
    }

    #[test]
    fn degenerate_arc_falls_back_to_line() {
        let (_, _, w, h) = bounds_of("M0 0 A0 0 0 0 1 10 0");
        assert!((w - 10.0).abs() < 0.01 && h.abs() < 0.01);
    }

    #[test]
    fn refresh_icon_arc_is_a_near_full_circle() {
        // 原版 demo 的刷新图标：半径 8.5 的大弧，端点 (20.5,12) → (17.9,5.9)。
        // 端点并不恰好落在圆心 (12,12) 的圆上，按规范由两端点与半径反解圆心：
        // 圆心 = (12, 12.0188)，因此包围盒左/上为 3.5 / 3.5188，直径 17。
        let (l, t, w, h) = bounds_of("M20.5 12a8.5 8.5 0 1 1-2.6-6.1");
        assert!(
            (l - 3.5).abs() < 0.05
                && (t - 3.5188).abs() < 0.05
                && (w - 17.0).abs() < 0.05
                && (h - 17.0).abs() < 0.05,
            "实际包围盒 ({l}, {t}, {w}, {h})"
        );
    }

    #[test]
    fn quarter_arc_matches_equivalent_cubic() {
        // `A10 10 0 0 1` 与等价的单段三次贝塞尔必须给出同一包围盒。
        let (l, t, w, h) = bounds_of("M10 0 A10 10 0 0 1 0 10");
        assert!(
            (l - 0.0).abs() < 0.05 && (t - 0.0).abs() < 0.05 && (w - 10.0).abs() < 0.05 && (h - 10.0).abs() < 0.05,
            "实际包围盒 ({l}, {t}, {w}, {h})"
        );
    }

    #[test]
    fn invalid_data_keeps_prefix() {
        let path = build_path("M0 0 L10 0 L10 10 ???", PathFillType::Winding);
        let b = path.expect("应保留已解析部分").compute_tight_bounds();
        assert!((b.width() - 10.0).abs() < 0.01);
    }

    #[test]
    fn view_box_default_is_xmidymid_meet() {
        let mut tree = Tree::new();
        let id = tree.element("svg");
        tree.set_attr(id, "viewBox", "0 0 24 24");
        let m = view_box_matrix(&tree, id, Rect::from_xywh(10.0, 20.0, 48.0, 24.0));
        // 宽高比 2:1 → 统一缩放 1，居中后横向留白。
        let p = m.map_point(Point::new(0.0, 0.0));
        assert!((p.x - 22.0).abs() < 0.01 && (p.y - 20.0).abs() < 0.01);
        let q = m.map_point(Point::new(24.0, 24.0));
        assert!((q.x - 46.0).abs() < 0.01 && (q.y - 44.0).abs() < 0.01);
    }

    #[test]
    fn view_box_slice_and_none_modes() {
        let mut tree = Tree::new();
        let id = tree.element("svg");
        tree.set_attr(id, "viewBox", "0 0 24 24");
        tree.set_attr(id, "preserveAspectRatio", "none");
        let m = view_box_matrix(&tree, id, Rect::from_xywh(0.0, 0.0, 48.0, 24.0));
        let q = m.map_point(Point::new(24.0, 24.0));
        assert!((q.x - 48.0).abs() < 0.01 && (q.y - 24.0).abs() < 0.01);

        tree.set_attr(id, "preserveAspectRatio", "xMidYMid slice");
        let m = view_box_matrix(&tree, id, Rect::from_xywh(0.0, 0.0, 48.0, 24.0));
        let q = m.map_point(Point::new(12.0, 12.0));
        assert!((q.x - 24.0).abs() < 0.01 && (q.y - 12.0).abs() < 0.01);
    }

    #[test]
    fn paint_attribute_none_and_current_color() {
        let black = Color::rgb(0, 0, 0);
        assert_eq!(parse_paint("none", black), None);
        assert_eq!(parse_paint("NONE", black), None);
        assert_eq!(
            parse_paint("currentColor", Color::rgb(1, 2, 3)),
            Some(Color::rgb(1, 2, 3))
        );
        assert_eq!(parse_paint("#ff0000", black), Some(Color::rgb(255, 0, 0)));
    }
}
