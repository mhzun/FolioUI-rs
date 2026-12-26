//! 简写属性展开。
//!
//! 输入必须是**已完成 `var()` 替换**的 token 流：CSS 规范要求含 `var()` 的简写
//! 在替换之后才能展开（例如 `background: var(--f-brand-grad)` 替换后才知道是图像而非颜色）。
//!
//! 覆盖 FolioUI 实际用到的简写：margin / padding / inset / border-* / border /
//! background / flex / gap / overflow / outline / place-items / transition /
//! animation / text-decoration / font。

use crate::lexer::Token;
use crate::util::{split_commas, split_whitespace, strip_ws};
use crate::value::parse_color;

const GLOBAL_KEYWORDS: [&str; 5] = ["inherit", "initial", "unset", "revert", "revert-layer"];

const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];
const CORNERS: [&str; 4] = [
    "border-top-left-radius",
    "border-top-right-radius",
    "border-bottom-right-radius",
    "border-bottom-left-radius",
];
const BORDER_STYLES: [&str; 10] = [
    "none", "hidden", "dotted", "dashed", "solid", "double", "groove", "ridge", "inset", "outset",
];

/// 该属性是否为简写（需要展开）。
pub fn is_shorthand(property: &str) -> bool {
    matches!(
        property,
        "margin"
            | "padding"
            | "inset"
            | "border-width"
            | "border-style"
            | "border-color"
            | "border-radius"
            | "border"
            | "border-top"
            | "border-right"
            | "border-bottom"
            | "border-left"
            | "background"
            | "flex"
            | "gap"
            | "overflow"
            | "outline"
            | "place-items"
            | "transition"
            | "animation"
            | "text-decoration"
            | "font"
    )
}

/// 展开简写。属性不是简写时返回 `None`。
pub fn expand(property: &str, value: &[Token]) -> Option<Vec<(String, Vec<Token>)>> {
    let value = strip_ws(value);
    if value.is_empty() {
        return None;
    }
    if let Some(keyword) = global_keyword(value) {
        let longhands = longhands_of(property);
        if longhands.is_empty() {
            return None;
        }
        return Some(
            longhands
                .into_iter()
                .map(|p| (p.to_string(), vec![Token::Ident(keyword.to_string())]))
                .collect(),
        );
    }
    let out = match property {
        "margin" => expand_box("margin", "", value),
        "padding" => expand_box("padding", "", value),
        "inset" => expand_box("", "", value),
        "border-width" => expand_box("border", "-width", value),
        "border-style" => expand_box("border", "-style", value),
        "border-color" => expand_box("border", "-color", value),
        "border-radius" => expand_radius(value),
        "border" | "border-top" | "border-right" | "border-bottom" | "border-left" => {
            expand_border(property, value)
        }
        "background" => expand_background(value),
        "flex" => expand_flex(value),
        "gap" => expand_gap(value),
        "overflow" => expand_overflow(value),
        "outline" => expand_outline(value),
        "place-items" => expand_place_items(value),
        "transition" => expand_transition(value),
        "animation" => expand_animation(value),
        "text-decoration" => expand_text_decoration(value),
        "font" => expand_font(value),
        _ => return None,
    };
    Some(out)
}

fn global_keyword(value: &[Token]) -> Option<&'static str> {
    if value.len() != 1 {
        return None;
    }
    let Token::Ident(name) = &value[0] else {
        return None;
    };
    GLOBAL_KEYWORDS
        .iter()
        .find(|k| name.eq_ignore_ascii_case(k))
        .copied()
}

/// 简写展开后的长属性列表；非简写返回空。
pub fn longhands(property: &str) -> Vec<&'static str> {
    longhands_of(property)
}

fn longhands_of(property: &str) -> Vec<&'static str> {
    match property {
        "margin" => vec![
            "margin-top",
            "margin-right",
            "margin-bottom",
            "margin-left",
        ],
        "padding" => vec![
            "padding-top",
            "padding-right",
            "padding-bottom",
            "padding-left",
        ],
        "inset" => vec!["top", "right", "bottom", "left"],
        "border-width" => vec![
            "border-top-width",
            "border-right-width",
            "border-bottom-width",
            "border-left-width",
        ],
        "border-style" => vec![
            "border-top-style",
            "border-right-style",
            "border-bottom-style",
            "border-left-style",
        ],
        "border-color" => vec![
            "border-top-color",
            "border-right-color",
            "border-bottom-color",
            "border-left-color",
        ],
        "border-radius" => CORNERS.to_vec(),
        "border" => vec![
            "border-top-width",
            "border-top-style",
            "border-top-color",
            "border-right-width",
            "border-right-style",
            "border-right-color",
            "border-bottom-width",
            "border-bottom-style",
            "border-bottom-color",
            "border-left-width",
            "border-left-style",
            "border-left-color",
        ],
        "border-top" => vec!["border-top-width", "border-top-style", "border-top-color"],
        "border-right" => vec![
            "border-right-width",
            "border-right-style",
            "border-right-color",
        ],
        "border-bottom" => vec![
            "border-bottom-width",
            "border-bottom-style",
            "border-bottom-color",
        ],
        "border-left" => vec!["border-left-width", "border-left-style", "border-left-color"],
        "background" => vec![
            "background-color",
            "background-image",
            "background-position",
            "background-size",
            "background-repeat",
            "background-attachment",
            "background-clip",
            "background-origin",
        ],
        "flex" => vec!["flex-grow", "flex-shrink", "flex-basis"],
        "gap" => vec!["row-gap", "column-gap"],
        "overflow" => vec!["overflow-x", "overflow-y"],
        "outline" => vec!["outline-width", "outline-style", "outline-color"],
        "place-items" => vec!["align-items", "justify-items"],
        "transition" => vec![
            "transition-property",
            "transition-duration",
            "transition-timing-function",
            "transition-delay",
        ],
        "animation" => vec![
            "animation-name",
            "animation-duration",
            "animation-timing-function",
            "animation-delay",
            "animation-iteration-count",
            "animation-direction",
            "animation-fill-mode",
            "animation-play-state",
        ],
        "text-decoration" => vec![
            "text-decoration-line",
            "text-decoration-style",
            "text-decoration-color",
        ],
        "font" => vec![
            "font-style",
            "font-variant",
            "font-weight",
            "font-stretch",
            "font-size",
            "line-height",
            "font-family",
        ],
        _ => vec![],
    }
}

fn side_name(prefix: &str, suffix: &str, side: &str) -> String {
    if prefix.is_empty() {
        format!("{side}{suffix}")
    } else {
        format!("{prefix}-{side}{suffix}")
    }
}

/// 1~4 值盒模型简写。
fn expand_box(prefix: &str, suffix: &str, value: &[Token]) -> Vec<(String, Vec<Token>)> {
    let parts = split_whitespace(value);
    let values: [&[Token]; 4] = match parts.len() {
        1 => [parts[0], parts[0], parts[0], parts[0]],
        2 => [parts[0], parts[1], parts[0], parts[1]],
        3 => [parts[0], parts[1], parts[2], parts[1]],
        4 => [parts[0], parts[1], parts[2], parts[3]],
        _ => return Vec::new(),
    };
    (0..4)
        .map(|i| (side_name(prefix, suffix, SIDES[i]), values[i].to_vec()))
        .collect()
}

fn split_slash(tokens: &[Token]) -> (&[Token], &[Token]) {
    let mut depth = 0usize;
    for (i, t) in tokens.iter().enumerate() {
        match t {
            Token::Function(_) | Token::LParen | Token::LBracket => depth += 1,
            Token::RParen | Token::RBracket => depth = depth.saturating_sub(1),
            Token::Delim('/') if depth == 0 => return (&tokens[..i], &tokens[i + 1..]),
            _ => {}
        }
    }
    (tokens, &[])
}

fn pick_four<'a>(parts: &[&'a [Token]], idx: usize) -> &'a [Token] {
    match parts.len() {
        1 => parts[0],
        2 => parts[if idx == 0 || idx == 3 { 0 } else { 1 }],
        3 => parts[match idx {
            0 => 0,
            1 | 3 => 1,
            _ => 2,
        }],
        _ => parts[idx],
    }
}

fn expand_radius(value: &[Token]) -> Vec<(String, Vec<Token>)> {
    let (horizontal, vertical) = split_slash(value);
    let hp = split_whitespace(horizontal);
    let vp = if vertical.is_empty() {
        hp.clone()
    } else {
        split_whitespace(vertical)
    };
    if hp.is_empty() || hp.len() > 4 || vp.is_empty() || vp.len() > 4 {
        return Vec::new();
    }
    (0..4)
        .map(|i| {
            let mut v = pick_four(&hp, i).to_vec();
            let vv = pick_four(&vp, i);
            if v != vv {
                v.push(Token::Whitespace);
                v.extend_from_slice(vv);
            }
            (CORNERS[i].to_string(), v)
        })
        .collect()
}

fn is_length_like(part: &[Token]) -> bool {
    match part.first() {
        Some(Token::Dimension(_, unit)) => matches!(
            unit.to_ascii_lowercase().as_str(),
            "px" | "em" | "rem" | "vw" | "vh" | "pt" | "cm" | "mm" | "in" | "pc"
        ),
        Some(Token::Number(v)) => *v == 0.0,
        _ => false,
    }
}

fn is_ident_any(part: &[Token], names: &[&str]) -> bool {
    match part.first() {
        Some(Token::Ident(name)) => {
            let lower = name.to_ascii_lowercase();
            names.contains(&lower.as_str())
        }
        _ => false,
    }
}

fn expand_border(property: &str, value: &[Token]) -> Vec<(String, Vec<Token>)> {
    let mut width: Option<&[Token]> = None;
    let mut style: Option<&[Token]> = None;
    let mut color: Option<&[Token]> = None;

    for part in split_whitespace(value) {
        if part.len() == 1 {
            if let Token::Ident(name) = &part[0] {
                let lower = name.to_ascii_lowercase();
                if BORDER_STYLES.contains(&lower.as_str()) {
                    style = Some(part);
                    continue;
                }
                if matches!(lower.as_str(), "thin" | "medium" | "thick") {
                    width = Some(part);
                    continue;
                }
            }
        }
        if is_length_like(part) {
            width = Some(part);
            continue;
        }
        color = Some(part);
    }

    let w = width
        .map(|t| t.to_vec())
        .unwrap_or_else(|| vec![Token::Ident("medium".into())]);
    let s = style
        .map(|t| t.to_vec())
        .unwrap_or_else(|| vec![Token::Ident("none".into())]);
    let c = color
        .map(|t| t.to_vec())
        .unwrap_or_else(|| vec![Token::Ident("currentcolor".into())]);

    if property == "border" {
        let mut out = Vec::with_capacity(12);
        for side in SIDES {
            out.push((format!("border-{side}-width"), w.clone()));
            out.push((format!("border-{side}-style"), s.clone()));
            out.push((format!("border-{side}-color"), c.clone()));
        }
        out
    } else {
        let side = &property["border-".len()..];
        vec![
            (format!("border-{side}-width"), w),
            (format!("border-{side}-style"), s),
            (format!("border-{side}-color"), c),
        ]
    }
}

/// 背景简写专用切分：按空白和裸 `/` 切分。
///
/// `<position>/<size>` 里的 `/` 可以不带空格（`0 0/18px 18px`），`split_whitespace`
/// 会把 `0/18px` 当成一个片段，导致 `background-size` 丢失。
fn split_background_parts(value: &[Token]) -> Vec<&[Token]> {
    let mut parts: Vec<&[Token]> = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    for (index, token) in value.iter().enumerate() {
        match token {
            Token::Function(_) | Token::LParen | Token::LBracket => depth += 1,
            Token::RParen | Token::RBracket => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth != 0 {
            continue;
        }
        let slash = matches!(token, Token::Delim('/'));
        if slash || matches!(token, Token::Whitespace) {
            if start < index {
                parts.push(&value[start..index]);
            }
            start = index + 1;
            if slash {
                parts.push(&value[index..index + 1]);
            }
        }
    }
    if start < value.len() {
        parts.push(&value[start..]);
    }
    parts
}

fn expand_background(value: &[Token]) -> Vec<(String, Vec<Token>)> {
    let mut color: Option<&[Token]> = None;
    let mut image: Option<&[Token]> = None;
    let mut repeat: Option<&[Token]> = None;
    let mut attachment: Option<&[Token]> = None;
    let mut box_value: Option<&[Token]> = None;
    let mut position: Vec<&[Token]> = Vec::new();
    let mut size: Vec<&[Token]> = Vec::new();
    let mut after_slash = false;

    for part in split_background_parts(value) {
        if part.len() == 1 && part[0] == Token::Delim('/') {
            after_slash = true;
            continue;
        }
        if let Some(Token::Function(name)) = part.first() {
            let lower = name.to_ascii_lowercase();
            if lower.contains("gradient")
                || matches!(
                    lower.as_str(),
                    "url" | "image" | "image-set" | "cross-fade" | "element"
                )
            {
                image = Some(part);
                continue;
            }
        }
        if part.len() == 1 {
            if let Token::Ident(name) = &part[0] {
                let lower = name.to_ascii_lowercase();
                match lower.as_str() {
                    "none" => {
                        image = Some(part);
                        continue;
                    }
                    "repeat" | "no-repeat" | "repeat-x" | "repeat-y" | "space" | "round" => {
                        repeat = Some(part);
                        continue;
                    }
                    "scroll" | "fixed" | "local" => {
                        attachment = Some(part);
                        continue;
                    }
                    "border-box" | "padding-box" | "content-box" => {
                        box_value = Some(part);
                        continue;
                    }
                    "center" | "left" | "right" | "top" | "bottom" => {
                        if after_slash {
                            size.push(part);
                        } else {
                            position.push(part);
                        }
                        continue;
                    }
                    _ => {}
                }
            }
        }
        if parse_color(part).is_some() {
            color = Some(part);
            continue;
        }
        if after_slash {
            size.push(part);
        } else {
            position.push(part);
        }
    }

    let mut out = Vec::new();
    if let Some(c) = color {
        out.push(("background-color".to_string(), c.to_vec()));
    }
    if let Some(i) = image {
        out.push(("background-image".to_string(), i.to_vec()));
    }
    if !position.is_empty() {
        out.push(("background-position".to_string(), join_ws(&position)));
    }
    if !size.is_empty() {
        out.push(("background-size".to_string(), join_ws(&size)));
    }
    if let Some(r) = repeat {
        out.push(("background-repeat".to_string(), r.to_vec()));
    }
    if let Some(a) = attachment {
        out.push(("background-attachment".to_string(), a.to_vec()));
    }
    if let Some(b) = box_value {
        out.push(("background-clip".to_string(), b.to_vec()));
        out.push(("background-origin".to_string(), b.to_vec()));
    }
    if out.is_empty() {
        out.push(("background-color".to_string(), value.to_vec()));
    }
    out
}

fn join_ws(parts: &[&[Token]]) -> Vec<Token> {
    let mut out = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            out.push(Token::Whitespace);
        }
        out.extend_from_slice(p);
    }
    out
}

fn join_commas(parts: Vec<Vec<Token>>) -> Vec<Token> {
    let mut out = Vec::new();
    for (i, p) in parts.into_iter().enumerate() {
        if i > 0 {
            out.push(Token::Comma);
            out.push(Token::Whitespace);
        }
        out.extend(p);
    }
    out
}

fn expand_flex(value: &[Token]) -> Vec<(String, Vec<Token>)> {
    let parts = split_whitespace(value);
    let zero_percent = vec![Token::Percentage(0.0)];
    match parts.len() {
        1 => {
            let p = parts[0];
            if p.len() == 1 {
                if let Token::Ident(name) = &p[0] {
                    if name.eq_ignore_ascii_case("none") {
                        return vec![
                            ("flex-grow".into(), vec![Token::Number(0.0)]),
                            ("flex-shrink".into(), vec![Token::Number(0.0)]),
                            ("flex-basis".into(), vec![Token::Ident("auto".into())]),
                        ];
                    }
                }
                if let Token::Number(n) = p[0] {
                    return vec![
                        ("flex-grow".into(), vec![Token::Number(n)]),
                        ("flex-shrink".into(), vec![Token::Number(1.0)]),
                        ("flex-basis".into(), zero_percent),
                    ];
                }
            }
            vec![
                ("flex-grow".into(), vec![Token::Number(1.0)]),
                ("flex-shrink".into(), vec![Token::Number(1.0)]),
                ("flex-basis".into(), p.to_vec()),
            ]
        }
        2 => vec![
            ("flex-grow".into(), parts[0].to_vec()),
            ("flex-shrink".into(), parts[1].to_vec()),
            ("flex-basis".into(), zero_percent),
        ],
        3 => vec![
            ("flex-grow".into(), parts[0].to_vec()),
            ("flex-shrink".into(), parts[1].to_vec()),
            ("flex-basis".into(), parts[2].to_vec()),
        ],
        _ => Vec::new(),
    }
}

fn expand_gap(value: &[Token]) -> Vec<(String, Vec<Token>)> {
    let parts = split_whitespace(value);
    match parts.len() {
        1 => vec![
            ("row-gap".into(), parts[0].to_vec()),
            ("column-gap".into(), parts[0].to_vec()),
        ],
        2 => vec![
            ("row-gap".into(), parts[0].to_vec()),
            ("column-gap".into(), parts[1].to_vec()),
        ],
        _ => Vec::new(),
    }
}

fn expand_overflow(value: &[Token]) -> Vec<(String, Vec<Token>)> {
    let parts = split_whitespace(value);
    match parts.len() {
        1 => vec![
            ("overflow-x".into(), parts[0].to_vec()),
            ("overflow-y".into(), parts[0].to_vec()),
        ],
        2 => vec![
            ("overflow-x".into(), parts[0].to_vec()),
            ("overflow-y".into(), parts[1].to_vec()),
        ],
        _ => Vec::new(),
    }
}

fn expand_outline(value: &[Token]) -> Vec<(String, Vec<Token>)> {
    let mut width: Option<&[Token]> = None;
    let mut style: Option<&[Token]> = None;
    let mut color: Option<&[Token]> = None;
    for part in split_whitespace(value) {
        if part.len() == 1 {
            if let Token::Ident(name) = &part[0] {
                let lower = name.to_ascii_lowercase();
                if matches!(
                    lower.as_str(),
                    "none" | "auto" | "dotted" | "dashed" | "solid" | "double" | "groove"
                        | "ridge" | "inset" | "outset"
                ) {
                    style = Some(part);
                    continue;
                }
                if matches!(lower.as_str(), "thin" | "medium" | "thick") {
                    width = Some(part);
                    continue;
                }
            }
        }
        if is_length_like(part) {
            width = Some(part);
            continue;
        }
        color = Some(part);
    }
    vec![
        (
            "outline-width".into(),
            width
                .map(|t| t.to_vec())
                .unwrap_or_else(|| vec![Token::Ident("medium".into())]),
        ),
        (
            "outline-style".into(),
            style
                .map(|t| t.to_vec())
                .unwrap_or_else(|| vec![Token::Ident("none".into())]),
        ),
        (
            "outline-color".into(),
            color
                .map(|t| t.to_vec())
                .unwrap_or_else(|| vec![Token::Ident("currentcolor".into())]),
        ),
    ]
}

fn expand_place_items(value: &[Token]) -> Vec<(String, Vec<Token>)> {
    let parts = split_whitespace(value);
    match parts.len() {
        1 => vec![
            ("align-items".into(), parts[0].to_vec()),
            ("justify-items".into(), parts[0].to_vec()),
        ],
        2 => vec![
            ("align-items".into(), parts[0].to_vec()),
            ("justify-items".into(), parts[1].to_vec()),
        ],
        _ => Vec::new(),
    }
}

fn is_time_token(part: &[Token]) -> bool {
    matches!(
        part.first(),
        Some(Token::Dimension(_, unit)) if matches!(unit.to_ascii_lowercase().as_str(), "ms" | "s")
    )
}

fn is_easing_token(part: &[Token]) -> bool {
    match part.first() {
        Some(Token::Ident(name)) => matches!(
            name.to_ascii_lowercase().as_str(),
            "ease" | "linear" | "ease-in" | "ease-out" | "ease-in-out" | "step-start" | "step-end"
        ),
        Some(Token::Function(name)) => matches!(
            name.to_ascii_lowercase().as_str(),
            "cubic-bezier" | "steps" | "linear"
        ),
        _ => false,
    }
}

fn zero_time() -> Vec<Token> {
    vec![Token::Dimension(0.0, "s".into())]
}

fn ident_token(name: &str) -> Vec<Token> {
    vec![Token::Ident(name.to_string())]
}

fn expand_transition(value: &[Token]) -> Vec<(String, Vec<Token>)> {
    let mut props = Vec::new();
    let mut durations = Vec::new();
    let mut easings = Vec::new();
    let mut delays = Vec::new();

    for group in split_commas(value) {
        let parts = split_whitespace(group);
        if parts.is_empty() {
            continue;
        }
        let mut property: Option<&[Token]> = None;
        let mut duration: Option<&[Token]> = None;
        let mut timing: Option<&[Token]> = None;
        let mut delay: Option<&[Token]> = None;

        for (idx, p) in parts.iter().enumerate() {
            if is_time_token(p) {
                if duration.is_none() {
                    duration = Some(p);
                } else if delay.is_none() {
                    delay = Some(p);
                }
                continue;
            }
            if is_easing_token(p) {
                if timing.is_none() {
                    timing = Some(p);
                }
                continue;
            }
            if idx == 0 || property.is_none() {
                property = Some(p);
                continue;
            }
            // 未知类型（var()/calc()）：按位置补齐
            if duration.is_none() {
                duration = Some(p);
            } else if timing.is_none() {
                timing = Some(p);
            } else if delay.is_none() {
                delay = Some(p);
            }
        }

        props.push(property.map(|t| t.to_vec()).unwrap_or_else(|| ident_token("all")));
        durations.push(duration.map(|t| t.to_vec()).unwrap_or_else(zero_time));
        easings.push(timing.map(|t| t.to_vec()).unwrap_or_else(|| ident_token("ease")));
        delays.push(delay.map(|t| t.to_vec()).unwrap_or_else(zero_time));
    }

    if props.is_empty() {
        return Vec::new();
    }
    vec![
        ("transition-property".into(), join_commas(props)),
        ("transition-duration".into(), join_commas(durations)),
        ("transition-timing-function".into(), join_commas(easings)),
        ("transition-delay".into(), join_commas(delays)),
    ]
}

fn expand_animation(value: &[Token]) -> Vec<(String, Vec<Token>)> {
    let mut names = Vec::new();
    let mut durations = Vec::new();
    let mut easings = Vec::new();
    let mut delays = Vec::new();
    let mut iterations = Vec::new();
    let mut directions = Vec::new();
    let mut fills = Vec::new();
    let mut states = Vec::new();

    for group in split_commas(value) {
        let parts = split_whitespace(group);
        if parts.is_empty() {
            continue;
        }
        let mut name: Option<&[Token]> = None;
        let mut duration: Option<&[Token]> = None;
        let mut timing: Option<&[Token]> = None;
        let mut delay: Option<&[Token]> = None;
        let mut iteration: Option<&[Token]> = None;
        let mut direction: Option<&[Token]> = None;
        let mut fill: Option<&[Token]> = None;
        let mut state: Option<&[Token]> = None;

        for p in parts.iter() {
            if is_time_token(p) {
                if duration.is_none() {
                    duration = Some(p);
                } else if delay.is_none() {
                    delay = Some(p);
                }
                continue;
            }
            if is_easing_token(p) {
                if timing.is_none() {
                    timing = Some(p);
                }
                continue;
            }
            if matches!(p.first(), Some(Token::Number(_))) {
                if iteration.is_none() {
                    iteration = Some(p);
                }
                continue;
            }
            if is_ident_any(p, &["infinite"]) {
                if iteration.is_none() {
                    iteration = Some(p);
                }
                continue;
            }
            if is_ident_any(
                p,
                &["normal", "reverse", "alternate", "alternate-reverse"],
            ) {
                if direction.is_none() {
                    direction = Some(p);
                }
                continue;
            }
            if is_ident_any(p, &["none", "forwards", "backwards", "both"]) {
                if fill.is_none() {
                    fill = Some(p);
                }
                continue;
            }
            if is_ident_any(p, &["running", "paused"]) {
                if state.is_none() {
                    state = Some(p);
                }
                continue;
            }
            if name.is_none() {
                name = Some(p);
                continue;
            }
            // 未知类型（var()/calc()）：按位置补齐
            if duration.is_none() {
                duration = Some(p);
            } else if timing.is_none() {
                timing = Some(p);
            } else if delay.is_none() {
                delay = Some(p);
            } else if iteration.is_none() {
                iteration = Some(p);
            }
        }

        names.push(name.map(|t| t.to_vec()).unwrap_or_else(|| ident_token("none")));
        durations.push(duration.map(|t| t.to_vec()).unwrap_or_else(zero_time));
        easings.push(timing.map(|t| t.to_vec()).unwrap_or_else(|| ident_token("ease")));
        delays.push(delay.map(|t| t.to_vec()).unwrap_or_else(zero_time));
        iterations.push(
            iteration
                .map(|t| t.to_vec())
                .unwrap_or_else(|| vec![Token::Number(1.0)]),
        );
        directions.push(
            direction
                .map(|t| t.to_vec())
                .unwrap_or_else(|| ident_token("normal")),
        );
        fills.push(fill.map(|t| t.to_vec()).unwrap_or_else(|| ident_token("none")));
        states.push(
            state
                .map(|t| t.to_vec())
                .unwrap_or_else(|| ident_token("running")),
        );
    }

    if names.is_empty() {
        return Vec::new();
    }
    vec![
        ("animation-name".into(), join_commas(names)),
        ("animation-duration".into(), join_commas(durations)),
        ("animation-timing-function".into(), join_commas(easings)),
        ("animation-delay".into(), join_commas(delays)),
        ("animation-iteration-count".into(), join_commas(iterations)),
        ("animation-direction".into(), join_commas(directions)),
        ("animation-fill-mode".into(), join_commas(fills)),
        ("animation-play-state".into(), join_commas(states)),
    ]
}

fn expand_text_decoration(value: &[Token]) -> Vec<(String, Vec<Token>)> {
    let mut line: Option<&[Token]> = None;
    let mut style: Option<&[Token]> = None;
    let mut color: Option<&[Token]> = None;
    for part in split_whitespace(value) {
        if part.len() == 1 {
            if let Token::Ident(name) = &part[0] {
                let lower = name.to_ascii_lowercase();
                if matches!(
                    lower.as_str(),
                    "none" | "underline" | "overline" | "line-through" | "blink"
                ) {
                    line = Some(part);
                    continue;
                }
                if matches!(lower.as_str(), "solid" | "double" | "dotted" | "dashed" | "wavy") {
                    style = Some(part);
                    continue;
                }
            }
        }
        if parse_color(part).is_some() {
            color = Some(part);
            continue;
        }
        line = Some(part);
    }
    let mut out = Vec::new();
    if let Some(l) = line {
        out.push(("text-decoration-line".into(), l.to_vec()));
    }
    if let Some(s) = style {
        out.push(("text-decoration-style".into(), s.to_vec()));
    }
    if let Some(c) = color {
        out.push(("text-decoration-color".into(), c.to_vec()));
    }
    out
}

fn expand_font(value: &[Token]) -> Vec<(String, Vec<Token>)> {
    let parts = split_whitespace(value);
    let mut idx = 0usize;
    let mut style: Option<&[Token]> = None;
    let mut variant: Option<&[Token]> = None;
    let mut weight: Option<&[Token]> = None;
    let mut stretch: Option<&[Token]> = None;

    while idx < parts.len() {
        let p = parts[idx];
        if p.len() != 1 {
            break;
        }
        match &p[0] {
            Token::Ident(name) => {
                let lower = name.to_ascii_lowercase();
                if matches!(lower.as_str(), "italic" | "oblique") && style.is_none() {
                    style = Some(p);
                } else if lower == "small-caps" && variant.is_none() {
                    variant = Some(p);
                } else if matches!(lower.as_str(), "bold" | "bolder" | "lighter")
                    && weight.is_none()
                {
                    weight = Some(p);
                } else if matches!(
                    lower.as_str(),
                    "condensed"
                        | "expanded"
                        | "semi-condensed"
                        | "semi-expanded"
                        | "extra-condensed"
                        | "extra-expanded"
                        | "ultra-condensed"
                        | "ultra-expanded"
                ) && stretch.is_none()
                {
                    stretch = Some(p);
                } else {
                    break;
                }
                idx += 1;
            }
            Token::Number(n) if (1.0..=1000.0).contains(n) && weight.is_none() => {
                weight = Some(p);
                idx += 1;
            }
            _ => break,
        }
    }

    if idx >= parts.len() {
        return Vec::new();
    }
    let (size, line_height) = split_slash(parts[idx]);
    idx += 1;
    if size.is_empty() || idx >= parts.len() {
        return Vec::new();
    }
    let family = join_ws(&parts[idx..]);

    let mut out = Vec::new();
    if let Some(s) = style {
        out.push(("font-style".into(), s.to_vec()));
    }
    if let Some(v) = variant {
        out.push(("font-variant".into(), v.to_vec()));
    }
    if let Some(w) = weight {
        out.push(("font-weight".into(), w.to_vec()));
    }
    if let Some(st) = stretch {
        out.push(("font-stretch".into(), st.to_vec()));
    }
    out.push(("font-size".into(), size.to_vec()));
    if !line_height.is_empty() {
        out.push(("line-height".into(), line_height.to_vec()));
    }
    out.push(("font-family".into(), family));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;
    use crate::util::to_text;

    fn toks(src: &str) -> Vec<Token> {
        tokenize(src)
            .into_iter()
            .map(|s| s.token)
            .filter(|t| *t != Token::Eof)
            .collect()
    }

    fn exp(property: &str, value: &str) -> Vec<(String, String)> {
        expand(property, &toks(value))
            .unwrap_or_else(|| panic!("{property} 不是简写"))
            .into_iter()
            .map(|(p, v)| (p, to_text(&v)))
            .collect()
    }

    #[test]
    fn box_shorthands() {
        assert_eq!(
            exp("padding", "12px 14px"),
            vec![
                ("padding-top".to_string(), "12px".to_string()),
                ("padding-right".to_string(), "14px".to_string()),
                ("padding-bottom".to_string(), "12px".to_string()),
                ("padding-left".to_string(), "14px".to_string()),
            ]
        );
        assert_eq!(
            exp("inset", "0 auto 0 -100%"),
            vec![
                ("top".to_string(), "0".to_string()),
                ("right".to_string(), "auto".to_string()),
                ("bottom".to_string(), "0".to_string()),
                ("left".to_string(), "-100%".to_string()),
            ]
        );
    }

    #[test]
    fn radius() {
        assert_eq!(
            exp("border-radius", "0 3px 3px 0"),
            vec![
                ("border-top-left-radius".to_string(), "0".to_string()),
                ("border-top-right-radius".to_string(), "3px".to_string()),
                ("border-bottom-right-radius".to_string(), "3px".to_string()),
                ("border-bottom-left-radius".to_string(), "0".to_string()),
            ]
        );
        assert_eq!(exp("border-radius", "50%").len(), 4);
    }

    #[test]
    fn border_side_and_all() {
        let side = exp("border-top", "1px solid #e7e5e4");
        assert_eq!(
            side,
            vec![
                ("border-top-width".to_string(), "1px".to_string()),
                ("border-top-style".to_string(), "solid".to_string()),
                ("border-top-color".to_string(), "#e7e5e4".to_string()),
            ]
        );
        let all = exp("border", "0");
        assert_eq!(all.len(), 12);
        assert_eq!(all[0], ("border-top-width".to_string(), "0".to_string()));
        assert_eq!(all[1], ("border-top-style".to_string(), "none".to_string()));
        assert_eq!(
            all[2],
            ("border-top-color".to_string(), "currentcolor".to_string())
        );
    }

    #[test]
    fn background_classification() {
        assert_eq!(
            exp("background", "#f6f3f0"),
            vec![("background-color".to_string(), "#f6f3f0".to_string())]
        );
        assert_eq!(
            exp("background", "linear-gradient(135deg, #f6a01a, #e5730f)"),
            vec![(
                "background-image".to_string(),
                "linear-gradient(135deg, #f6a01a, #e5730f)".to_string()
            )]
        );
        assert_eq!(
            exp("background", "none"),
            vec![("background-image".to_string(), "none".to_string())]
        );
        assert_eq!(
            exp("background", "rgba(246, 130, 31, .1)"),
            vec![(
                "background-color".to_string(),
                "rgba(246, 130, 31, 0.1)".to_string()
            )]
        );
    }

    #[test]
    fn flex_gap_overflow() {
        assert_eq!(
            exp("flex", "0 0 auto"),
            vec![
                ("flex-grow".to_string(), "0".to_string()),
                ("flex-shrink".to_string(), "0".to_string()),
                ("flex-basis".to_string(), "auto".to_string()),
            ]
        );
        assert_eq!(
            exp("flex", "1"),
            vec![
                ("flex-grow".to_string(), "1".to_string()),
                ("flex-shrink".to_string(), "1".to_string()),
                ("flex-basis".to_string(), "0%".to_string()),
            ]
        );
        assert_eq!(
            exp("gap", "8px 12px"),
            vec![
                ("row-gap".to_string(), "8px".to_string()),
                ("column-gap".to_string(), "12px".to_string()),
            ]
        );
        assert_eq!(
            exp("overflow", "hidden"),
            vec![
                ("overflow-x".to_string(), "hidden".to_string()),
                ("overflow-y".to_string(), "hidden".to_string()),
            ]
        );
    }

    #[test]
    fn transition_with_var_positions() {
        let out = exp("transition", "transform 220ms cubic-bezier(.22,1,.36,1), background 220ms");
        assert_eq!(
            out[0],
            (
                "transition-property".to_string(),
                "transform, background".to_string()
            )
        );
        assert_eq!(
            out[1],
            ("transition-duration".to_string(), "220ms, 220ms".to_string())
        );
        assert_eq!(
            out[2],
            (
                "transition-timing-function".to_string(),
                "cubic-bezier(0.22,1,0.36,1), ease".to_string()
            )
        );
        assert_eq!(
            out[3],
            ("transition-delay".to_string(), "0s, 0s".to_string())
        );
    }

    #[test]
    fn animation_keywords() {
        let out = exp("animation", "f-spin .8s linear infinite");
        assert_eq!(out[0], ("animation-name".to_string(), "f-spin".to_string()));
        assert_eq!(
            out[1],
            ("animation-duration".to_string(), "0.8s".to_string())
        );
        assert_eq!(
            out[2],
            ("animation-timing-function".to_string(), "linear".to_string())
        );
        assert_eq!(
            out[4],
            (
                "animation-iteration-count".to_string(),
                "infinite".to_string()
            )
        );

        let out2 = exp("animation", "f-card-in 340ms cubic-bezier(.22,1,.36,1) backwards");
        assert_eq!(out2[0], ("animation-name".to_string(), "f-card-in".to_string()));
        assert_eq!(
            out2[6],
            ("animation-fill-mode".to_string(), "backwards".to_string())
        );
    }

    #[test]
    fn global_keyword_expands_all_longhands() {
        let out = exp("font", "inherit");
        assert_eq!(out.len(), 7);
        assert!(out.iter().all(|(_, v)| v == "inherit"));
        let out2 = exp("border-radius", "inherit");
        assert_eq!(out2.len(), 4);
    }

    #[test]
    fn non_shorthand_returns_none() {
        assert!(expand("color", &toks("red")).is_none());
        assert!(!is_shorthand("width"));
        assert!(is_shorthand("transition"));
    }
}
