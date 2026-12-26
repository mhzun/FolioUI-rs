//! 布局断言：把原版 `tools/layout-check.html` 的 `?assert=1` 断言移植成子命令。
//!
//! ```text
//! cargo run -p folio-demo -- layout-check
//! ```
//!
//! 原版用 `tools/visual-check.py --layout-check` 驱动 Edge headless（窗口 1200×820），
//! 读页面里的 `#layout-report`。这里在离屏布局上量同样的量：
//!
//! - 多列数值跨卡片对齐（每张卡片的 `.f-metric__value` x 坐标一致，容差 0.6px）；
//! - 详情面板与页面都没有横向溢出；
//! - 底部操作按钮与页脚完整可见；
//! - 指标卡里的标签没有溢出到卡片之外。

use folio_css::parse_stylesheet;
use folio_layout::{LayoutEngine, LayoutNode, LayoutOptions, LayoutTree};
use folio_style::{Environment, NodeId, StyleEngine, Tree};
use folio_text::TextEngine;

const HTML: &str = include_str!("../../../fixtures/layout-check.html");

/// 页面里的 `<style>`（原版写在 head 内联）。
const INLINE_CSS: &str = "body { margin: 0; }\n\
                          .f-app { height: 100vh; }\n\
                          .f-form-line { display: grid; grid-template-columns: 68px minmax(0, 1fr); \
                          align-items: center; gap: 8px; margin-bottom: 10px; }\n\
                          .f-form-line > span { font-size: var(--f-size-sm); color: var(--f-text-3); }";

/// 原版 `--layout-check` 的窗口尺寸。
const WIDTH: u32 = 1200;
const HEIGHT: u32 = 820;

/// 对齐容差（与原版 JS 一致）。
const TOLERANCE: f32 = 0.6;

pub(crate) fn run() -> Result<(), String> {
    let tree = folio_html::parse(HTML);
    let (inline, errors) = parse_stylesheet(INLINE_CSS);
    if !errors.is_empty() {
        return Err(format!("内联样式有 {} 处解析错误", errors.len()));
    }
    let engine = StyleEngine::new(folio_tokens::tokens(), &[folio_tokens::sheet(), &inline]);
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

    let list = first(&tree, "f-list").ok_or("页面里没有 .f-list")?;
    let cards: Vec<NodeId> = descendants(&tree, list)
        .into_iter()
        .filter(|node| has_class(&tree, *node, "f-card"))
        .collect();
    if cards.is_empty() {
        return Err("页面里没有卡片".into());
    }

    // 多列数值 x 坐标
    let columns: Vec<Vec<f32>> = cards
        .iter()
        .map(|card| {
            descendants(&tree, *card)
                .into_iter()
                .filter(|node| has_class(&tree, *node, "f-metric__value"))
                .filter_map(|node| rect_of(&layout, node).map(|node| node.x))
                .collect()
        })
        .collect();
    let metric_aligned = columns.iter().all(|row| {
        row.len() == columns[0].len()
            && row
                .iter()
                .zip(&columns[0])
                .all(|(x, first)| (x - first).abs() < TOLERANCE)
    });

    // 指标卡里的标签不溢出
    let metrics: Vec<NodeId> = descendants(&tree, list)
        .into_iter()
        .filter(|node| has_class(&tree, *node, "f-metric"))
        .collect();
    let metric_no_overflow = metrics.iter().all(|metric| {
        let Some(card) = rect_of(&layout, *metric) else {
            return false;
        };
        descendants(&tree, *metric)
            .into_iter()
            .find(|node| has_class(&tree, *node, "f-metric__tag"))
            .and_then(|node| rect_of(&layout, node))
            .is_some_and(|tag| tag.x + tag.width <= card.x + card.width + TOLERANCE)
    });

    // 横向溢出
    let pane = by_class(&tree, "f-pane")
        .into_iter()
        .find(|node| !has_class(&tree, *node, "f-pane--bare"))
        .and_then(|pane| {
            descendants(&tree, pane)
                .into_iter()
                .find(|node| has_class(&tree, *node, "f-pane__body"))
        })
        .ok_or("页面里没有详情面板")?;
    let pane_body = rect_of(&layout, pane).ok_or("详情面板没有布局盒")?;
    let pane_overflow = pane_body.scroll_range().0;

    let html = (0..tree.len())
        .find(|node| tree.is_element(*node) && tree.node(*node).tag == "html")
        .ok_or("页面里没有 <html>")?;
    let root_box = rect_of(&layout, html).ok_or("<html> 没有布局盒")?;
    let page_overflow = (root_box.scroll_width - WIDTH as f32).max(0.0);

    // 底部可见
    let apply = by_id(&tree, "apply").and_then(|node| rect_of(&layout, node));
    let foot = by_id(&tree, "foot").and_then(|node| rect_of(&layout, node));
    let bottom_limit = HEIGHT as f32 + 1.0;
    let button_visible = apply.is_some_and(|node| node.y + node.height <= bottom_limit);
    let foot_visible = foot.is_some_and(|node| node.y + node.height <= bottom_limit);

    let card_widths: Vec<f32> = cards
        .iter()
        .filter_map(|card| rect_of(&layout, *card).map(|node| node.width))
        .collect();

    println!(
        "数字列坐标: {:?}",        columns
            .iter()
            .map(|row| row.iter().map(|x| (x * 10.0).round() / 10.0).collect::<Vec<f32>>())
            .collect::<Vec<_>>()
    );
    println!(
        "卡片宽度: {:?}",
        card_widths
            .iter()
            .map(|w| (w * 10.0).round() / 10.0)
            .collect::<Vec<f32>>()
    );
    println!("面板横向溢出: {pane_overflow} px");
    println!("页面横向溢出: {page_overflow} px");
    println!("底部按钮可见: {button_visible}");

    let mut failed = Vec::new();
    if !metric_aligned {
        failed.push("metricAligned");
    }
    if !metric_no_overflow {
        failed.push("metricNoOverflow");
    }
    if pane_overflow > 0.0 {
        failed.push("paneHorizontalOverflow");
    }
    if page_overflow > 0.0 {
        failed.push("pageHorizontalOverflow");
    }
    if !button_visible {
        failed.push("buttonVisible");
    }
    if !foot_visible {
        failed.push("footVisible");
    }
    if failed.is_empty() {
        println!("布局断言通过：数值跨卡片对齐，无横向溢出，操作按钮完整可见。");
        Ok(())
    } else {
        Err(format!("布局断言失败：{}", failed.join("、")))
    }
}

/// 第一个带该类名的元素。
fn first(tree: &Tree, class: &str) -> Option<NodeId> {    by_class(tree, class).into_iter().next()
}

/// 所有带该类名的元素（文档序）。
fn by_class(tree: &Tree, class: &str) -> Vec<NodeId> {
    (0..tree.len())
        .filter(|node| tree.is_element(*node) && has_class(tree, *node, class))
        .collect()
}

fn has_class(tree: &Tree, node: NodeId, class: &str) -> bool {
    tree.is_element(node) && tree.has_class(node, class)
}

fn by_id(tree: &Tree, id: &str) -> Option<NodeId> {
    (0..tree.len()).find(|node| {
        tree.is_element(*node)
            && (tree.node(*node).id.as_deref() == Some(id) || tree.attr(*node, "id") == Some(id))
    })
}

/// 先序后代（不含自身）。
fn descendants(tree: &Tree, root: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack: Vec<NodeId> = tree.children(root).to_vec();
    while let Some(node) = stack.pop() {
        out.push(node);
        stack.extend(tree.children(node).iter().rev().copied());
    }
    out
}

fn rect_of(layout: &LayoutTree, src: NodeId) -> Option<&LayoutNode> {
    let id = layout.index.get(src).copied().flatten()?;
    layout.nodes.get(id)
}
