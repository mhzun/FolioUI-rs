//! P2 垂直切片：把 `fixtures/p2-card.html` 的卡片离屏渲染成 PNG，
//! 并与 Edge headless 抓取的浏览器基线做像素对比。
//!
//! ```text
//! cargo run -p folio-slice -- render  [输出.png]
//! cargo run -p folio-slice -- compare [基线.png]
//! ```
//!
//! 基线用 `cargo run -p xtask -- baseline fixtures/p2-card.html` 抓取。
//! 树结构与 `fixtures/p2-card.html` 一一对应（HTML 里的纯空白文本节点在 CSS 中
//! 会被折叠，不产生盒，因此不在树里建模）。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use folio_layout::{LayoutEngine, LayoutOptions};
use folio_paint::{PaintOptions, Painter};
use folio_regress::{
    crop, decode_png, diff_rgba, encode_png, render_rgba, side_by_side, text_mask, DiffOptions,
    Image,
};
use folio_style::{Environment, NodeId, StyleEngine, Tree};
use folio_text::TextEngine;

const WIDTH: u32 = 1440;
const HEIGHT: u32 = 1000;
/// 卡片所在区域（含阴影），用于并排对比。
const CROP: (u32, u32, u32, u32) = (0, 0, 480, 96);
/// 文本掩码外扩（像素）。
const TEXT_PAD: f32 = 2.0;

struct Scene {
    image: Image,
    /// 文本块矩形（x, y, w, h），用于对比时掩掉字形差异。
    text_rects: Vec<(f32, f32, f32, f32)>,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = workspace_root();
    match args.first().map(String::as_str).unwrap_or("compare") {
        "render" => {
            let out = args
                .get(1)
                .map(PathBuf::from)
                .unwrap_or_else(|| root.join("target/p2-card-rs.png"));
            run(|| {
                let scene = render_scene()?;
                write_png(&out, &scene.image)?;
                println!("ok      {} ({WIDTH}x{HEIGHT})", out.display());
                Ok(())
            })
        }
        "compare" => {
            let baseline = args
                .get(1)
                .map(PathBuf::from)
                .unwrap_or_else(|| root.join("fixtures/baselines/p2-card.png"));
            run(|| compare(&root, &baseline))
        }
        "dump" => {
            dump_layout();
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!(
                "用法：\n  folio-slice render [输出.png]\n  folio-slice compare [基线.png]\n  folio-slice dump"
            );
            ExitCode::FAILURE
        }
    }
}

fn run(task: impl FnOnce() -> Result<(), String>) -> ExitCode {
    match task() {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("失败：{reason}");
            ExitCode::FAILURE
        }
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("apps/folio-slice 位于 workspace 根目录下")
        .to_path_buf()
}

/// 按 `fixtures/p2-card.html` 的结构建树。
fn build_tree() -> Tree {
    let mut tree = Tree::new();

    let html = tree.element("html");
    tree.set_attr(html, "lang", "zh-CN");
    tree.set_attr(html, "data-folio-theme", "light");

    let body = tree.element("body");
    tree.class(body, "f-body");

    let card = tree.element("div");
    tree.classes(card, &["f-card", "f-card--accent"]);
    tree.set_style(card, "width: 460px");

    let main = tree.element("div");
    tree.class(main, "f-card__main");

    let title = tree.element("div");
    tree.class(title, "f-card__title");

    let name = tree.element("span");
    tree.class(name, "f-card__name");
    let name_text = tree.text("以太网");

    let badge = tree.element("span");
    tree.classes(badge, &["f-badge", "f-badge--success"]);
    let badge_text = tree.text("已连接");

    let meta = tree.element("div");
    tree.class(meta, "f-card__meta");

    let desc = tree.element("span");
    tree.class(desc, "f-card__desc");
    let desc_text = tree.text("物理适配器 · 192.168.1.20");

    let side = tree.element("div");
    tree.class(side, "f-card__side");

    let value = tree.element("div");
    tree.class(value, "f-value");
    let value_text = tree.text("35");

    let unit = tree.element("span");
    tree.class(unit, "f-unit");
    let unit_text = tree.text("ms");

    let button = tree.element("button");
    tree.classes(button, &["f-btn", "f-btn--primary"]);
    tree.set_attr(button, "type", "button");
    let button_text = tree.text("应用设置");

    tree.append(html, body);
    tree.append(body, card);
    tree.append(card, main);
    tree.append(main, title);
    tree.append(title, name);
    tree.append(name, name_text);
    tree.append(title, badge);
    tree.append(badge, badge_text);
    tree.append(main, meta);
    tree.append(meta, desc);
    tree.append(desc, desc_text);
    tree.append(card, side);
    tree.append(side, value);
    tree.append(value, value_text);
    tree.append(side, unit);
    tree.append(unit, unit_text);
    tree.append(card, button);
    tree.append(button, button_text);
    tree.set_root(html);

    tree
}

fn render_scene() -> Result<Scene, String> {
    let tree = build_tree();
    let engine = StyleEngine::folio();
    let env = Environment {
        viewport_width: WIDTH as f32,
        viewport_height: HEIGHT as f32,
        ..Environment::default()
    };
    let styled = engine.compute(&tree, &env);

    let mut text = TextEngine::new();
    let mut layout_engine = LayoutEngine::new();
    let layout = layout_engine.layout(
        &tree,
        &styled,
        &LayoutOptions {
            viewport_width: WIDTH as f32,
            viewport_height: HEIGHT as f32,
            device_scale: 1.0,
        },
        &mut text,
    );

    let mut painter = Painter::new();
    let image = render_rgba(WIDTH, HEIGHT, |canvas| {
        painter.paint(canvas, &tree, &styled, &layout, &PaintOptions::default())
    })
    .map_err(|err| format!("离屏渲染失败：{err:?}"))?;

    let text_rects = layout
        .nodes
        .iter()
        .filter_map(|node| node.text.as_ref().map(|text| (node.text_x, node.text_y, text)))
        .flat_map(|(x, y, text)| {
            // 按行盒掩码：右对齐 / 居中时行盒并不在文本块左上角。
            text.lines()
                .iter()
                .map(move |line| (x + line.x, y + line.top, line.width, line.height))
        })
        .collect();

    Ok(Scene { image, text_rects })
}

fn compare(root: &Path, baseline_path: &Path) -> Result<(), String> {
    let scene = render_scene()?;
    let bytes = fs::read(baseline_path)
        .map_err(|err| format!("基线不可读（{}）：{err}", baseline_path.display()))?;
    let baseline = decode_png(&bytes).map_err(|err| format!("基线解码失败：{err:?}"))?;

    let mask = text_mask(&scene.text_rects, WIDTH, HEIGHT, TEXT_PAD);
    let report = diff_rgba(
        &scene.image,
        &baseline,
        &DiffOptions {
            mask: Some(mask),
            ..Default::default()
        },
    )
    .map_err(|err| format!("对比失败：{err:?}"))?;

    println!(
        "差异像素 {}/{} = {:.4}%  {}",
        report.diff_pixels,
        report.total_pixels,
        report.ratio * 100.0,
        if report.passed { "PASS" } else { "FAIL" }
    );

    let ours = crop(&scene.image, CROP.0, CROP.1, CROP.2, CROP.3)
        .map_err(|err| format!("裁剪失败：{err:?}"))?;
    let theirs =
        crop(&baseline, CROP.0, CROP.1, CROP.2, CROP.3).map_err(|err| format!("裁剪失败：{err:?}"))?;
    let side = side_by_side(&ours, &theirs, 8);

    write_png(&root.join("target/p2-card-rs.png"), &scene.image)?;
    write_png(&root.join("target/p2-card-compare.png"), &side)?;
    write_png(&root.join("target/p2-card-heatmap.png"), &report.heatmap)?;
    println!("输出：target/p2-card-rs.png");
    println!("      target/p2-card-compare.png（左：本机 / 右：浏览器）");
    println!("      target/p2-card-heatmap.png");

    if report.passed {
        Ok(())
    } else {
        Err(format!("差异占比 {:.4}% 超过阈值", report.ratio * 100.0))
    }
}

fn write_png(path: &Path, image: &Image) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|err| format!("无法创建目录 {}：{err}", dir.display()))?;
    }
    let bytes = encode_png(image).map_err(|err| format!("PNG 编码失败：{err:?}"))?;
    fs::write(path, bytes).map_err(|err| format!("无法写入 {}：{err}", path.display()))
}

/// 调试用：打印每个布局盒（`cargo run -p folio-slice -- dump`）。
fn dump_layout() {
    let tree = build_tree();
    let engine = StyleEngine::folio();
    let env = Environment {
        viewport_width: WIDTH as f32,
        viewport_height: HEIGHT as f32,
        ..Environment::default()
    };
    let styled = engine.compute(&tree, &env);
    let mut text = TextEngine::new();
    let mut layout_engine = LayoutEngine::new();
    let layout = layout_engine.layout(
        &tree,
        &styled,
        &LayoutOptions {
            viewport_width: WIDTH as f32,
            viewport_height: HEIGHT as f32,
            device_scale: 1.0,
        },
        &mut text,
    );
    for (id, node) in layout.nodes.iter().enumerate() {
        let label = describe(&tree, node.source, node.kind);
        let text = match &node.text {
            Some(text) => format!(
                "text {:?} w={:.2} h={:.2} base={:.2} lines={}",
                text.text(),
                text.width(),
                text.height(),
                text.baseline(),
                text.lines().len()
            ),
            None => String::new(),
        };
        println!(
            "{id:>3} {label:<28} x={:>7.2} y={:>7.2} w={:>7.2} h={:>7.2} pad={:?} bdr={:?} kids={:?} {text}",
            node.x,
            node.y,
            node.width,
            node.height,
            node.padding,
            node.border,
            node.children
        );
    }
}

fn describe(tree: &Tree, source: NodeId, kind: folio_layout::LayoutKind) -> String {
    let node = tree.node(source);
    let tag = if node.tag.is_empty() {
        "#text"
    } else {
        node.tag.as_str()
    };
    let class = node.classes.first().map(String::as_str).unwrap_or("");
    format!("{kind:?} {tag}.{class}")
}
