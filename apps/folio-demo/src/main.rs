//! P3：把 `fixtures/p3-demo.html`（原版 demo 的前三个 section）离屏渲染成 PNG，
//! 并与 Edge headless 抓取的浏览器基线做像素对比。
//!
//! ```text
//! cargo run -p folio-demo -- render  [输出.png]
//! cargo run -p folio-demo -- compare [基线.png]
//! cargo run -p folio-demo -- probe   [探针.json]
//! cargo run -p folio-demo -- dump    [类名或标签名过滤]
//! cargo run -p folio-demo -- interact
//! cargo run -p folio-demo -- stats
//! ```
//!
//! 基线用 `cargo run -p xtask -- baseline fixtures/p3-demo.html --height 1400` 抓取，
//! 几何探针用 `cargo run -p xtask -- probe fixtures/p3-demo.html --height 1400` 抓取。
//! 节点树直接由 `folio-html` 解析 fixture 得到，与 Chromium 的 DOM 形状一致；
//! 样式表是 `reference/folio.css`（内嵌令牌快照）+ `reference/demo.css`（运行时解析），
//! 顺序与 fixture 里 `<link>` 的顺序一致。

mod interact;
mod json;
mod layoutcheck;
mod themes;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use folio_anim::Animator;
use folio_css::{parse_stylesheet, Stylesheet};
use folio_layout::{LayoutEngine, LayoutId, LayoutKind, LayoutNode, LayoutOptions, LayoutTree};
use folio_paint::{PaintOptions, Painter};
use folio_regress::{
    decode_png, diff_rgba, encode_png, render_rgba, side_by_side, text_mask, DiffOptions, Image,
};
use folio_style::{Environment, NodeId, StyleEngine, StyledNode, Tree};
use folio_text::TextEngine;
use folio_values::Affine;

/// 文本掩码外扩（像素）。
const TEXT_PAD: f32 = 2.0;

/// 一个 demo 场景：fixture HTML、视口与对应的浏览器基线 / 探针。
#[derive(Clone, Copy)]
struct Fixture {
    html: &'static str,
    width: u32,
    height: u32,
    baseline: &'static str,
    probe: &'static str,
    /// 追加的样式表（p7 用它关掉动画 / 过渡，让浏览器基线与静态渲染一致）。
    extra_css: &'static str,
}

const P3: Fixture = Fixture {
    html: include_str!("../../../fixtures/p3-demo.html"),
    width: 1440,
    height: 1400,
    baseline: "fixtures/baselines/p3-demo.png",
    probe: "fixtures/probes/p3-demo.json",
    extra_css: "",
};

const P7: Fixture = Fixture {
    html: include_str!("../../../fixtures/p7-demo.html"),
    width: 1440,
    height: 8000,
    baseline: "fixtures/baselines/p7-demo.png",
    probe: "fixtures/probes/p7-demo.json",
    extra_css: "*,*::before,*::after{animation:none!important;transition:none!important}",
};

static ACTIVE: std::sync::OnceLock<Fixture> = std::sync::OnceLock::new();

/// 当前场景（`--p7` 切换到完整组件总览）。
fn fx() -> Fixture {
    *ACTIVE.get().unwrap_or(&P3)
}

const DEMO_CSS: &str = include_str!("../../../reference/demo.css");

struct Scene {
    image: Image,
    /// 文本行盒矩形（x, y, w, h），对比时掩掉字形差异。
    text_rects: Vec<(f32, f32, f32, f32)>,
    tree: Tree,
    styled: Vec<StyledNode>,
    layout: LayoutTree,
}

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--p7") {
        let _ = ACTIVE.set(P7);
        args.retain(|arg| arg != "--p7");
    }
    let root = workspace_root();
    match args.first().map(String::as_str).unwrap_or("compare") {
        "render" => {
            let out = args
                .get(1)
                .map(PathBuf::from)
                .unwrap_or_else(|| root.join("target/demo-rs.png"));
            run(|| {
                let scene = build_scene()?;
                write_png(&out, &scene.image)?;
                println!("ok      {} ({}x{})", out.display(), fx().width, fx().height);
                Ok(())
            })
        }
        "compare" => {
            let baseline = args
                .get(1)
                .map(PathBuf::from)
                .unwrap_or_else(|| root.join(fx().baseline));
            run(|| compare(&root, &baseline))
        }
        "probe" => {
            let probe = args
                .get(1)
                .map(PathBuf::from)
                .unwrap_or_else(|| root.join(fx().probe));
            run(|| compare_geometry(&probe, args.get(2).map(String::as_str) == Some("doc")))
        }
        "dump" => run(|| dump(args.get(1).map(String::as_str))),
        "lines" => {
            let probe = args
                .get(1)
                .map(PathBuf::from)
                .unwrap_or_else(|| root.join(fx().probe));
            run(|| compare_lines(&probe))
        }
        "row" => run(|| {
            let numbers: Vec<u32> = args[1..].iter().filter_map(|v| v.parse().ok()).collect();
            if numbers.len() < 3 {
                return Err("用法：folio-demo row y x0 x1".into());
            }
            row(&root, numbers[0], numbers[1], numbers[2])
        }),
        "crop" => run(|| {
            let numbers: Vec<u32> = args[1..].iter().filter_map(|v| v.parse().ok()).collect();
            if numbers.len() < 4 {
                return Err("用法：folio-demo crop x0 y0 w h [放大倍数]".into());
            }
            let zoom = numbers.get(4).copied().unwrap_or(8).max(1);
            crop(&root, numbers[0], numbers[1], numbers[2], numbers[3], zoom)
        }),
        "stats" => run(stats),
        "anim" => {
            let at_ms: f64 = args.get(1).and_then(|v| v.parse().ok()).unwrap_or(3500.0);
            run(|| compare_animated(at_ms))
        }
        "interact" => run(interact::run),
        "layout-check" => run(layoutcheck::run),
        "themes" => run(|| themes::run(args.get(1).map(PathBuf::from))),
        _ => {
            eprintln!(
                "用法：\n  folio-demo render  [输出.png]\n  folio-demo compare [基线.png]\n  folio-demo probe   [探针.json]\n  folio-demo dump    [过滤子串]\n  folio-demo anim    [冻结时钟毫秒]\n  folio-demo interact\n  folio-demo layout-check\n  folio-demo themes  [输出目录]\n  folio-demo stats"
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

pub(crate) fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("apps/folio-demo 位于 workspace 根目录下")
        .to_path_buf()
}

/// demo 自己的样式表（运行时解析；解析错误只报告不中断，与浏览器一致）。
fn demo_sheet() -> (Stylesheet, usize) {
    let (sheet, errors) = parse_stylesheet(DEMO_CSS);
    (sheet, errors.len())
}

fn build_scene() -> Result<Scene, String> {
    build_scene_with(None)
}

/// `at_ms` 为 `Some` 时按冻结时钟跑一遍动画（`sync` + `tick`）再布局绘制。
fn build_scene_with(at_ms: Option<f64>) -> Result<Scene, String> {
    let tree = folio_html::parse(fx().html);
    let (demo, parse_errors) = demo_sheet();
    if parse_errors > 0 {
        eprintln!("提示：demo.css 有 {parse_errors} 处解析错误（已按浏览器行为忽略）");
    }
    let engine = if fx().extra_css.is_empty() {
        StyleEngine::new(folio_tokens::tokens(), &[folio_tokens::sheet(), &demo])
    } else {
        let (extra, _) = parse_stylesheet(fx().extra_css);
        StyleEngine::new(folio_tokens::tokens(), &[folio_tokens::sheet(), &demo, &extra])
    };
    let env = Environment {
        viewport_width: fx().width as f32,
        viewport_height: fx().height as f32,
        ..Environment::default()
    };
    let mut styled = engine.compute(&tree, &env);
    if let Some(at_ms) = at_ms {
        let mut animator = Animator::new(folio_tokens::keyframes(), folio_tokens::tokens());
        animator.set_environment(env);
        animator.sync(&tree, &styled, at_ms);
        let active = animator.tick(&mut styled, at_ms);
        println!(
            "动画：冻结时钟 {at_ms}ms，槽位 {}，仍在活动 {}",
            animator.slot_count(),
            if active { "是" } else { "否" }
        );
    }

    let mut text = TextEngine::new();
    let mut layout_engine = LayoutEngine::new();
    let layout = layout_engine.layout(
        &tree,
        &styled,
        &LayoutOptions {
            viewport_width: fx().width as f32,
            viewport_height: fx().height as f32,
            device_scale: 1.0,
        },
        &mut text,
    );

    let mut painter = Painter::new();
    let image = render_rgba(fx().width, fx().height, |canvas| {
        painter.paint(canvas, &tree, &styled, &layout, &PaintOptions::default())
    })
    .map_err(|err| format!("离屏渲染失败：{err:?}"))?;

    let text_rects = layout
        .nodes
        .iter()
        .filter_map(|node| {
            node.text
                .as_ref()
                .map(|text| (node.text_x, node.text_y, text))
        })
        .flat_map(|(x, y, text)| {
            // 按行盒掩码：右对齐 / 居中时行盒并不在文本块左上角。
            text.lines()
                .iter()
                .map(move |line| (x + line.x, y + line.top, line.width, line.height))
        })
        .collect();

    Ok(Scene {
        image,
        text_rects,
        tree,
        styled,
        layout,
    })
}

fn compare(root: &Path, baseline_path: &Path) -> Result<(), String> {
    let scene = build_scene()?;
    let bytes = fs::read(baseline_path)
        .map_err(|err| format!("基线不可读（{}）：{err}", baseline_path.display()))?;
    let baseline = decode_png(&bytes).map_err(|err| format!("基线解码失败：{err:?}"))?;

    let mask = text_mask(&scene.text_rects, fx().width, fx().height, TEXT_PAD);
    let report = diff_rgba(
        &scene.image,
        &baseline,
        &DiffOptions {
            mask: Some(mask.clone()),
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

    // 差异定位：把每个未掩码的差异像素归到「包含它的最深层布局盒」上
    report_diff_nodes(&scene, &baseline, &mask);

    let side = side_by_side(&scene.image, &baseline, 8);
    write_png(&root.join("target/p3-demo-rs.png"), &scene.image)?;
    write_png(&root.join("target/p3-demo-compare.png"), &side)?;
    write_png(&root.join("target/p3-demo-heatmap.png"), &report.heatmap)?;
    println!("输出：target/p3-demo-rs.png");
    println!("      target/p3-demo-compare.png（左：本机 / 右：浏览器）");
    println!("      target/p3-demo-heatmap.png");

    if report.passed {
        Ok(())
    } else {
        Err(format!("差异占比 {:.4}% 超过阈值", report.ratio * 100.0))
    }
}

/// 动画与静态渲染的差异：冻结时钟跑到 `at_ms` 后与"不跑动画"的结果逐像素比对。
fn compare_animated(at_ms: f64) -> Result<(), String> {
    let base = build_scene_with(None)?;
    let animated = build_scene_with(Some(at_ms))?;
    let report = diff_rgba(&animated.image, &base.image, &DiffOptions::default())
        .map_err(|err| format!("对比失败：{err:?}"))?;
    println!(
        "动画渲染 vs 静态渲染：差异像素 {}/{} = {:.4}%",
        report.diff_pixels,
        report.total_pixels,
        report.ratio * 100.0
    );
    Ok(())
}

fn write_png(path: &Path, image: &Image) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|err| format!("无法创建目录 {}：{err}", dir.display()))?;
    }
    let bytes = encode_png(image).map_err(|err| format!("PNG 编码失败：{err:?}"))?;
    fs::write(path, bytes).map_err(|err| format!("无法写入 {}：{err}", path.display()))
}

/// 把未掩码的差异像素归到「包含它的最深层布局盒」，按像素数降序输出。
fn report_diff_nodes(scene: &Scene, baseline: &Image, mask: &[u8]) {
    const THRESHOLD: u8 = 12;
    let nodes = &scene.layout.nodes;
    let Some(root) = scene.layout.root else {
        return;
    };
    struct Group {
        count: u32,
        bbox: [u32; 4],
        ours: [u8; 4],
        theirs: [u8; 4],
    }
    let mut groups: Vec<Group> = (0..nodes.len())
        .map(|_| Group {
            count: 0,
            bbox: [u32::MAX, u32::MAX, 0, 0],
            ours: [0; 4],
            theirs: [0; 4],
        })
        .collect();
    let mut unattributed = 0u32;
    for y in 0..fx().height {
        for x in 0..fx().width {
            let pixel = (y * fx().width + x) as usize;
            if mask[pixel] != 0 {
                continue;
            }
            let at = pixel * 4;
            let ours = &scene.image.pixels[at..at + 4];
            let theirs = &baseline.pixels[at..at + 4];
            let delta = ours
                .iter()
                .zip(theirs.iter())
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap_or(0);
            if delta <= THRESHOLD {
                continue;
            }
            let Some(id) = deepest_node_at(nodes, root, x as f32 + 0.5, y as f32 + 0.5) else {
                unattributed += 1;
                continue;
            };
            let group = &mut groups[id];
            if group.count == 0 {
                group.ours = [ours[0], ours[1], ours[2], ours[3]];
                group.theirs = [theirs[0], theirs[1], theirs[2], theirs[3]];
            }
            group.count += 1;
            group.bbox = [
                group.bbox[0].min(x),
                group.bbox[1].min(y),
                group.bbox[2].max(x),
                group.bbox[3].max(y),
            ];
        }
    }
    let mut list: Vec<usize> = (0..groups.len()).filter(|&id| groups[id].count > 0).collect();
    list.sort_by(|&a, &b| groups[b].count.cmp(&groups[a].count));
    println!("差异归属（按最深层布局盒，像素数降序，前 40 个）：");
    for id in list.iter().take(40) {
        let node = &nodes[*id];
        let group = &groups[*id];
        println!(
            "  {:>5}px {:<34} box=({:>7.2},{:>7.2},{:>7.2},{:>7.2}) 差异范围=({},{})-({},{}) 本机 {:?} 浏览器 {:?}",
            group.count,
            describe(&scene.tree, node.source, node.kind),
            node.x,
            node.y,
            node.width,
            node.height,
            group.bbox[0],
            group.bbox[1],
            group.bbox[2],
            group.bbox[3],
            group.ours,
            group.theirs,
        );
    }
    if unattributed > 0 {
        println!("  另 {unattributed}px 不落在任何布局盒内");
    }
}

/// 包含点 `(px, py)` 的最深层布局盒；不落在任何盒子里时返回 `None`。
fn deepest_node_at(nodes: &[LayoutNode], root: LayoutId, px: f32, py: f32) -> Option<LayoutId> {
    let mut current = root;
    let root_node = nodes.get(root)?;
    if !contains(root_node, px, py) {
        return None;
    }
    for _ in 0..nodes.len() {
        let next = nodes[current]
            .children
            .iter()
            .copied()
            .find(|&child| nodes.get(child).is_some_and(|node| contains(node, px, py)));
        match next {
            Some(child) => current = child,
            None => break,
        }
    }
    Some(current)
}

fn contains(node: &LayoutNode, px: f32, py: f32) -> bool {
    px >= node.x && px < node.x + node.width && py >= node.y && py < node.y + node.height
}

/// L1 几何门禁：把探针里每个元素的 `getBoundingClientRect` 与本机布局逐一比对。
///
/// 元素用「只数元素子节点的下标链」定位（与 `xtask probe` 的 `path` 口径一致），
/// 因此不受空白文本节点影响。
/// 累积变换后的视觉矩形（Blink 的 `getBoundingClientRect` 含 `transform`）。
///
/// 变换只影响视觉、不参与布局；`transform-origin` 按 CSS 默认取 border box 中心，
/// 百分比位移的参考盒也是 border box（与 `folio-paint` 的绘制口径一致）。
fn visual_rect(layout: &LayoutTree, styled: &[StyledNode], id: LayoutId) -> [f64; 4] {
    let mut chain: Vec<LayoutId> = Vec::new();
    let mut current = Some(id);
    while let Some(node_id) = current {
        chain.push(node_id);
        current = layout.nodes.get(node_id).and_then(|node| node.parent);
    }
    chain.reverse();

    let mut matrix = Affine::IDENTITY;
    for node_id in chain {
        let Some(node) = layout.nodes.get(node_id) else {
            continue;
        };
        if node.kind != LayoutKind::Element {
            continue;
        }
        let Some(style) = styled.get(node.source).map(|entry| &entry.style) else {
            continue;
        };
        if style.transform.is_identity() {
            continue;
        }
        let cx = node.x + node.width / 2.0;
        let cy = node.y + node.height / 2.0;
        let affine = style.transform.to_affine(node.width, node.height);
        matrix = matrix * Affine::translate(cx, cy) * affine * Affine::translate(-cx, -cy);
    }

    let Some(node) = layout.nodes.get(id) else {
        return [0.0; 4];
    };
    let corners = [
        (node.x, node.y),
        (node.x + node.width, node.y),
        (node.x, node.y + node.height),
        (node.x + node.width, node.y + node.height),
    ];
    let (mut min_x, mut min_y) = (f32::MAX, f32::MAX);
    let (mut max_x, mut max_y) = (f32::MIN, f32::MIN);
    for (x, y) in corners {
        let (px, py) = matrix.map_point(x, y);
        min_x = min_x.min(px);
        min_y = min_y.min(py);
        max_x = max_x.max(px);
        max_y = max_y.max(py);
    }
    [
        f64::from(min_x),
        f64::from(min_y),
        f64::from(max_x - min_x),
        f64::from(max_y - min_y),
    ]
}

fn compare_geometry(probe_path: &Path, doc_order: bool) -> Result<(), String> {
    const TOLERANCE: f64 = 0.5;
    let raw = fs::read_to_string(probe_path)
        .map_err(|err| format!("探针不可读（{}）：{err}", probe_path.display()))?;
    let probe = json::parse(&raw).map_err(|err| format!("探针 JSON 解析失败：{err}"))?;
    let elements = probe
        .get("elements")
        .and_then(json::Json::as_arr)
        .ok_or("探针缺 `elements` 数组")?;

    let scene = build_scene()?;
    let root = scene.tree.root().ok_or("树没有根节点")?;

    let mut compared = 0usize;
    let mut missing = 0usize;
    let mut missing_labels: Vec<String> = Vec::new();
    let mut mismatches: Vec<(f64, String, [f64; 4], [f64; 4])> = Vec::new();
    let label_of = |element: &json::Json| -> String {
        format!(
            "{}{} path={:?}",
            element.get("tag").and_then(json::Json::as_str).unwrap_or("?"),
            element
                .get("classes")
                .and_then(json::Json::as_arr)
                .filter(|c| !c.is_empty())
                .map(|c| format!(".{}", c[0].as_str().unwrap_or("")))
                .unwrap_or_default(),
            element
                .get("path")
                .and_then(json::Json::as_arr)
                .map(|p| p.iter().filter_map(|v| v.as_f64()).collect::<Vec<_>>())
                .unwrap_or_default()
        )
    };
    for element in elements {
        if element.get("visible").and_then(json::Json::as_bool) == Some(false) {
            continue;
        }
        let Some(rect) = element.get("rect").and_then(json::Json::as_rect) else {
            continue;
        };
        // 闭合 `<select>` 的 `<option>` / `<optgroup>` 在浏览器里没有盒子（menulist 只渲染
        // 选中项标签），本机为了画标签给选中项生成了一个内部盒子，没有可对拍的几何。
        let tag = element.get("tag").and_then(json::Json::as_str).unwrap_or("");
        if (tag.eq_ignore_ascii_case("option") || tag.eq_ignore_ascii_case("optgroup"))
            && rect.iter().all(|value| value.abs() < 0.01)
        {
            continue;
        }
        let Some(path) = element.get("path").and_then(json::Json::as_arr) else {
            continue;
        };
        let indices: Vec<usize> = path
            .iter()
            .filter_map(|v| v.as_f64().map(|n| n as usize))
            .collect();
        let Some((source, in_svg)) = node_at(&scene.tree, root, &indices) else {
            missing += 1;
            missing_labels.push(format!("{} 树里没有", label_of(element)));
            continue;
        };
        if in_svg {
            continue;
        }
        let Some(Some(layout_id)) = scene.layout.index.get(source).copied() else {
            // 浏览器里同样没有盒子的元素（例如闭合 `<select>` 里的 `<option>`）不算未匹配。
            if !rect.iter().all(|value| value.abs() < 0.01) {
                missing += 1;
                missing_labels.push(format!("{} 没有布局盒", label_of(element)));
            }
            continue;
        };
        let ours = visual_rect(&scene.layout, &scene.styled, layout_id);
        compared += 1;
        let deviation = (0..4)
            .map(|i| (ours[i] - rect[i]).abs())
            .fold(0.0f64, f64::max);
        if deviation > TOLERANCE {
            let label = format!(
                "{}{}",
                element.get("tag").and_then(json::Json::as_str).unwrap_or("?"),
                element
                    .get("classes")
                    .and_then(json::Json::as_arr)
                    .filter(|c| !c.is_empty())
                    .map(|c| format!(".{}", c[0].as_str().unwrap_or("")))
                    .unwrap_or_default()
            );
            mismatches.push((deviation, label, ours, rect));
        }
    }

    if !doc_order {
        mismatches.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    }
    let worst = mismatches.first().map(|m| m.0).unwrap_or(0.0);
    println!(
        "几何比对 {compared} 个元素（阈值 {TOLERANCE}px）：超差 {} 个，未匹配 {missing} 个，最大偏差 {worst:.2}px",
        mismatches.len()
    );
    let limit = if doc_order { 40 } else { 25 };
    for (deviation, label, ours, rect) in mismatches.iter().take(limit) {
        println!(
            "  {deviation:>6.2}px {label:<28} 本机 ({:.2}, {:.2}, {:.2}, {:.2})  浏览器 ({:.2}, {:.2}, {:.2}, {:.2})",
            ours[0], ours[1], ours[2], ours[3], rect[0], rect[1], rect[2], rect[3]
        );
    }
    for label in &missing_labels {
        println!("  未匹配 {label}");
    }
    if mismatches.is_empty() && missing == 0 {
        Ok(())
    } else {
        Err(format!(
            "{} 个元素几何超差，{} 个未匹配",
            mismatches.len(),
            missing
        ))
    }
}

/// 文本行几何对拍：比对探针里每个元素的文本行盒（x / 宽度 / 首行基线 / 行数）。
///
/// 探针的 `lines` 是 `Range.getClientRects()` 的行盒（字体盒，顶部 = 基线 − ascent），
/// 这里只比 x、宽度与首行基线，字体盒的顶边由基线与字体度量共同决定。
fn compare_lines(probe_path: &Path) -> Result<(), String> {
    const TOLERANCE: f64 = 0.5;
    let raw = fs::read_to_string(probe_path)
        .map_err(|err| format!("探针不可读（{}）：{err}", probe_path.display()))?;
    let probe = json::parse(&raw).map_err(|err| format!("探针 JSON 解析失败：{err}"))?;
    let elements = probe
        .get("elements")
        .and_then(json::Json::as_arr)
        .ok_or("探针缺 `elements` 数组")?;
    let scene = build_scene()?;
    let root = scene.tree.root().ok_or("树没有根节点")?;

    let mut compared = 0usize;
    let mut missing = 0usize;
    let mut mismatches: Vec<(f64, String)> = Vec::new();
    for element in elements {
        if element.get("visible").and_then(json::Json::as_bool) == Some(false) {
            continue;
        }
        let Some(lines) = element
            .get("text")
            .and_then(|text| text.get("lines"))
            .and_then(json::Json::as_arr)
        else {
            continue;
        };
        if lines.is_empty() {
            continue;
        }
        let Some(path) = element.get("path").and_then(json::Json::as_arr) else {
            continue;
        };
        let indices: Vec<usize> = path
            .iter()
            .filter_map(|v| v.as_f64().map(|n| n as usize))
            .collect();
        let label = format!(
            "{}{} {:?}",
            element.get("tag").and_then(json::Json::as_str).unwrap_or("?"),
            element
                .get("classes")
                .and_then(json::Json::as_arr)
                .filter(|c| !c.is_empty())
                .map(|c| format!(".{}", c[0].as_str().unwrap_or("")))
                .unwrap_or_default(),
            element
                .get("text")
                .and_then(|text| text.get("content"))
                .and_then(json::Json::as_str)
                .unwrap_or("")
        );
        let Some((source, in_svg)) = node_at(&scene.tree, root, &indices) else {
            missing += 1;
            continue;
        };
        if in_svg {
            continue;
        }
        let Some(Some(layout_id)) = scene.layout.index.get(source).copied() else {
            missing += 1;
            continue;
        };
        // 本机的行：(x, 基线, 宽度)
        let mut raw: Vec<(f64, f64, f64)> = Vec::new();
        for &child in &scene.layout.nodes[layout_id].children {
            let Some(node) = scene.layout.nodes.get(child) else {
                continue;
            };
            if node.kind != LayoutKind::Text {
                continue;
            }
            let Some(text) = node.text.as_ref() else {
                continue;
            };
            for line in text.lines() {
                raw.push((
                    f64::from(node.text_x + line.x),
                    f64::from(node.text_y + line.baseline),
                    f64::from(line.width),
                ));
            }
        }
        // 同一行上的多个文本片段（行内元素会把一行切成几段）先合并成一行，
        // 口径与探针的 `lineBoxes` 一致：按行合并后取 x / 宽度的并集。
        let mut ours: Vec<(f64, f64, f64)> = Vec::new();
        for (x, baseline, width) in raw {
            if let Some(last) = ours.last_mut() {
                if (baseline - last.1).abs() < 0.5 {
                    let x1 = (last.0 + last.2).max(x + width);
                    last.0 = last.0.min(x);
                    last.2 = x1 - last.0;
                    continue;
                }
            }
            ours.push((x, baseline, width));
        }
        if ours.is_empty() {
            missing += 1;
            continue;
        }
        compared += 1;
        if ours.len() != lines.len() {
            mismatches.push((
                f64::INFINITY,
                format!("{label} 行数 本机 {} 浏览器 {}", ours.len(), lines.len()),
            ));
            continue;
        }
        let probe_baseline = element.get("baseline").and_then(json::Json::as_f64);
        for (index, line) in lines.iter().enumerate() {
            let Some(rect) = line.as_rect() else { continue };
            let (x, baseline, width) = ours[index];
            let deviation = (x - rect[0])
                .abs()
                .max((width - rect[2]).abs())
                .max(if index == 0 {
                    probe_baseline.map_or(0.0, |expected| (baseline - expected).abs())
                } else {
                    0.0
                });
            if deviation > TOLERANCE {
                mismatches.push((
                    deviation,
                    format!(
                        "{label} 第 {} 行 本机 (x={x:.2} 宽={width:.2} 基线={baseline:.2}) 浏览器 (x={:.2} 宽={:.2} 基线={})",
                        index + 1,
                        rect[0],
                        rect[2],
                        probe_baseline
                            .filter(|_| index == 0)
                            .map_or_else(|| "—".to_string(), |v| format!("{v:.2}")),
                    ),
                ));
            }
        }
    }

    mismatches.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    println!(
        "文本行比对 {compared} 个元素（阈值 {TOLERANCE}px）：超差 {} 个，未匹配 {missing} 个",
        mismatches.len()
    );
    for (deviation, detail) in mismatches.iter().take(40) {
        let deviation = if deviation.is_infinite() {
            "   行数".to_string()
        } else {
            format!("{deviation:>6.2}px")
        };
        println!("  {deviation} {detail}");
    }
    if mismatches.is_empty() && missing == 0 {
        Ok(())
    } else {
        Err(format!(
            "{} 处文本行几何超差，{missing} 个未匹配",
            mismatches.len()
        ))
    }
}

/// 沿「元素子节点下标链」找到源树节点。
/// 按「元素子节点下标链」定位源节点，并报告路径上是否穿过 `<svg>`。
///
/// SVG 子元素不参与 CSS 布局：浏览器仍会给出 rect，但本引擎把它们整体交给
/// `folio-paint` 的 SVG 渲染器，所以这些元素不参与几何比对。
fn node_at(tree: &Tree, root: NodeId, path: &[usize]) -> Option<(NodeId, bool)> {
    let mut current = root;
    let mut in_svg = false;
    for &index in path {
        let element_children: Vec<NodeId> = tree
            .children(current)
            .iter()
            .copied()
            .filter(|&child| tree.is_element(child))
            .collect();
        current = *element_children.get(index)?;
        in_svg |= tree.node(current).tag == "svg";
    }
    Some((current, in_svg))
}

/// 调试用：打印某一行上逐像素的「本机 | 浏览器」读数。
fn row(root: &Path, y: u32, x0: u32, x1: u32) -> Result<(), String> {
    let scene = build_scene()?;
    let bytes = fs::read(root.join("fixtures/baselines/p3-demo.png"))
        .map_err(|err| format!("基线不可读：{err}"))?;
    let baseline = decode_png(&bytes).map_err(|err| format!("基线解码失败：{err:?}"))?;
    println!("y={y}  x: 本机 | 浏览器");
    for x in x0..x1.min(fx().width) {
        let at = ((y * fx().width + x) * 4) as usize;
        let ours = &scene.image.pixels[at..at + 3];
        let theirs = &baseline.pixels[at..at + 3];
        let mark = if ours
            .iter()
            .zip(theirs.iter())
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0)
            > 12
        {
            " <<<"
        } else {
            ""
        };
        println!(
            "  {x:>5}: {:>3},{:>3},{:>3} | {:>3},{:>3},{:>3}{mark}",
            ours[0], ours[1], ours[2], theirs[0], theirs[1], theirs[2]
        );
    }
    Ok(())
}

/// 调试用：把本机与浏览器基线的同一块区域放大后并排写出，便于肉眼比对。
fn crop(root: &Path, x0: u32, y0: u32, w: u32, h: u32, zoom: u32) -> Result<(), String> {
    let scene = build_scene()?;
    let bytes = fs::read(root.join("fixtures/baselines/p3-demo.png"))
        .map_err(|err| format!("基线不可读：{err}"))?;
    let baseline = decode_png(&bytes).map_err(|err| format!("基线解码失败：{err:?}"))?;
    let cut = |image: &Image| -> Image {
        let mut pixels = Vec::with_capacity((w * zoom * h * zoom * 4) as usize);
        for y in y0..(y0 + h).min(image.height) {
            for _ in 0..zoom {
                for x in x0..(x0 + w).min(image.width) {
                    let at = ((y * image.width + x) * 4) as usize;
                    for _ in 0..zoom {
                        pixels.extend_from_slice(&image.pixels[at..at + 4]);
                    }
                }
            }
        }
        Image {
            width: w * zoom,
            height: h * zoom,
            pixels,
        }
    };
    let ours = cut(&scene.image);
    let theirs = cut(&baseline);
    let side = side_by_side(&ours, &theirs, 8);
    write_png(&root.join("target/crop-ours.png"), &ours)?;
    write_png(&root.join("target/crop-theirs.png"), &theirs)?;
    write_png(&root.join("target/crop-side.png"), &side)?;
    println!("输出：target/crop-ours.png / target/crop-theirs.png / target/crop-side.png（左本机 / 右浏览器，{zoom}x）");
    Ok(())
}

/// 调试用：打印布局盒（`cargo run -p folio-demo -- dump [过滤子串]`）。
fn dump(filter: Option<&str>) -> Result<(), String> {
    let scene = build_scene()?;
    for (id, node) in scene.layout.nodes.iter().enumerate() {
        let label = describe(&scene.tree, node.source, node.kind);
        if let Some(filter) = filter {
            if !label.contains(filter) {
                continue;
            }
        }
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
            "{id:>4} {label:<34} x={:>8.2} y={:>8.2} w={:>8.2} h={:>8.2} pad={:?} bdr={:?} kids={:?} {text}",
            node.x, node.y, node.width, node.height, node.padding, node.border, node.children
        );
    }
    Ok(())
}

/// 打印树 / 样式 / 布局的规模，用于确认解析没有丢东西。
fn stats() -> Result<(), String> {
    let scene = build_scene()?;
    let mut total = 0usize;
    scene.tree.walk(|_| total += 1);
    let text_nodes = (0..scene.tree.len())
        .filter(|&id| !scene.tree.is_element(id))
        .count();
    let laid_out = scene.layout.nodes.len();
    let with_text = scene.layout.nodes.iter().filter(|n| n.text.is_some()).count();
    println!("源树节点 {total}（其中文本 {text_nodes}）");
    println!("样式节点 {}", scene.styled.len());
    println!("布局盒   {laid_out}（其中带文本 {with_text}）");
    println!("文本行盒 {}（掩码用）", scene.text_rects.len());
    Ok(())
}

fn describe(tree: &Tree, source: NodeId, kind: LayoutKind) -> String {
    let node = tree.node(source);
    let tag = if node.tag.is_empty() {
        "#text"
    } else {
        node.tag.as_str()
    };
    let class = node.classes.first().map(String::as_str).unwrap_or("");
    format!("{kind:?} {tag}.{class}")
}
