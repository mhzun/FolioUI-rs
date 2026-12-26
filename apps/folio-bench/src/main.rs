//! P4 基准：10 万条虚拟列表的滚动帧时间与内存占用。
//!
//! ```text
//! cargo run --release -p folio-bench              # 10 万条，600 帧
//! cargo run --release -p folio-bench -- 100000 600
//! ```
//!
//! 每一帧走完整管线：虚拟列表更新 → 样式重算（树变了才重算）→ 动画 → 布局 →
//! FLIP → 光栅绘制。帧时间从"滚动"开始计，到"画完"结束。

mod memory;

use std::process::ExitCode;
use std::time::Instant;

use folio_anim::{Animator, Clock, SystemClock};
use folio_layout::{LayoutEngine, LayoutOptions};
use folio_paint::{PaintOptions, Painter};
use folio_style::{Environment, NodeId, StyleEngine, StyledNode, Tree};
use folio_text::TextEngine;
use folio_widgets::{
    card, card_main, card_meta, card_name, card_title, CardState, CardVariant, Element,
    ListAdapter, ListOptions, Update, VirtualList,
};

const WIDTH: u32 = 1440;
const HEIGHT: u32 = 900;
/// 列表视口高度（像素）。
const VIEWPORT: f32 = 800.0;
const ITEM_HEIGHT: f32 = 72.0;
const GAP: f32 = 12.0;
/// 每帧滚动距离（像素）。
const SCROLL_STEP: f32 = 40.0;

struct Item {
    id: String,
    title: String,
    meta: String,
}

struct Adapter;

impl ListAdapter<Item> for Adapter {
    fn key(&self, item: &Item, _index: usize) -> String {
        item.id.clone()
    }

    fn fingerprint(&self, item: &Item) -> String {
        format!("{}|{}|{}", item.id, item.title, item.meta)
    }

    fn create(&self, tree: &mut Tree, item: &Item, _index: usize) -> NodeId {
        item_element(item).build_detached(tree)
    }

    fn render(&self, tree: &mut Tree, node: NodeId, item: &Item, _index: usize) {
        // 结构固定：card > main > [title > name(文本), meta(文本)]
        let mut texts = Vec::new();
        collect_text(tree, node, &mut texts);
        if let Some(&text) = texts.first() {
            tree.node_mut(text).text = item.title.clone();
        }
        if let Some(&text) = texts.get(1) {
            tree.node_mut(text).text = item.meta.clone();
        }
    }
}

fn item_element(item: &Item) -> Element {
    card(CardVariant::Plain, CardState::Default)
        .style(&format!("height: {ITEM_HEIGHT}px"))
        .child(
            card_main()
                .child(card_title().child(card_name(&item.title)))
                .child(card_meta().text(&item.meta)),
        )
}

fn collect_text(tree: &Tree, node: NodeId, out: &mut Vec<NodeId>) {
    for &child in tree.children(node) {
        if tree.is_element(child) {
            collect_text(tree, child, out);
        } else {
            out.push(child);
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let count: usize = args.first().and_then(|v| v.parse().ok()).unwrap_or(100_000);
    let frames: usize = args.get(1).and_then(|v| v.parse().ok()).unwrap_or(600);

    if cfg!(debug_assertions) {
        eprintln!("提示：当前是 debug 构建，帧时间没有参考意义，请用 --release");
    }

    let items: Vec<Item> = (0..count)
        .map(|index| Item {
            id: format!("row-{index}"),
            title: format!("第 {index} 条记录"),
            meta: format!("2026-12-{:02} · 详情", index % 28 + 1),
        })
        .collect();

    let mut tree = Tree::new();
    let container = tree.element("div");
    tree.class(container, "f-list");
    tree.set_style(container, &format!("height: {VIEWPORT}px; overflow-y: auto"));
    tree.set_root(container);

    let mut list = VirtualList::new(
        container,
        ListOptions {
            item_height: ITEM_HEIGHT,
            gap: GAP,
            overscan: 4,
            stagger_cap: 12,
        },
    );
    list.set_viewport(0.0, VIEWPORT);

    let engine = StyleEngine::folio();
    let env = Environment {
        viewport_width: WIDTH as f32,
        viewport_height: HEIGHT as f32,
        ..Environment::default()
    };
    let mut styled: Vec<StyledNode> = engine.compute(&tree, &env);

    let mut text = TextEngine::new();
    let mut layout_engine = LayoutEngine::new();
    let options = LayoutOptions {
        viewport_width: WIDTH as f32,
        viewport_height: HEIGHT as f32,
        device_scale: 1.0,
    };

    let mut painter = Painter::new();
    let mut surface = match skia_safe::surfaces::raster_n32_premul((WIDTH as i32, HEIGHT as i32)) {
        Some(surface) => surface,
        None => {
            eprintln!("失败：无法创建光栅表面");
            return ExitCode::FAILURE;
        }
    };

    let clock = SystemClock::new();
    let mut animator = Animator::new(folio_tokens::keyframes(), folio_tokens::tokens());
    animator.set_environment(env);

    let baseline_memory = memory::working_set_bytes();
    let mut samples: Vec<f64> = Vec::with_capacity(frames);
    let mut updates = [0usize; 4];
    let mut flips = 0usize;
    let mut scroll_top = 0.0f32;
    let mut all = PhaseTimes::default();
    let mut changed = PhaseTimes::default();
    let mut changed_frames = 0usize;

    // 预热：首帧不计入统计
    list.update(&mut tree, &Adapter, &items);

    for _ in 0..frames {
        let started = Instant::now();

        scroll_top += SCROLL_STEP;
        if scroll_top > list.content_height() - VIEWPORT {
            scroll_top = 0.0;
        }
        list.set_viewport(scroll_top, VIEWPORT);

        let mark = Instant::now();
        let update = list.update(&mut tree, &Adapter, &items);
        updates[update_index(update)] += 1;
        let update_ms = elapsed_ms(mark);

        let mark = Instant::now();
        if update != Update::Unchanged {
            styled = engine.compute(&tree, &env);
            animator.sync(&tree, &styled, clock.now_ms());
        }
        let style_ms = elapsed_ms(mark);

        let mark = Instant::now();
        animator.tick(&mut styled, clock.now_ms());
        let anim_ms = elapsed_ms(mark);

        let mark = Instant::now();
        let layout = layout_engine.layout(&tree, &styled, &options, &mut text);
        let layout_ms = elapsed_ms(mark);

        let mark = Instant::now();
        flips += list.finish_flip(&styled, &mut animator, clock.now_ms());
        let flip_ms = elapsed_ms(mark);

        let mark = Instant::now();
        let canvas = surface.canvas();
        canvas.clear(skia_safe::Color::TRANSPARENT);
        painter.paint(canvas, &tree, &styled, &layout, &PaintOptions::default());
        let paint_ms = elapsed_ms(mark);

        let total = started.elapsed().as_secs_f64() * 1000.0;
        samples.push(total);
        let phases = PhaseTimes {
            update: update_ms,
            style: style_ms,
            anim: anim_ms,
            layout: layout_ms,
            flip: flip_ms,
            paint: paint_ms,
        };
        all.add(&phases);
        if update != Update::Unchanged {
            changed.add(&phases);
            changed_frames += 1;
        }
    }

    let peak_memory = memory::working_set_bytes();

    // 样式引擎单独计时：定位瓶颈用
    let style_samples: Vec<f64> = (0..50)
        .map(|_| {
            let mark = Instant::now();
            let _ = engine.compute(&tree, &env);
            elapsed_ms(mark)
        })
        .collect();
    let style_mean = style_samples.iter().sum::<f64>() / style_samples.len() as f64;

    report(
        count,
        frames,
        &samples,
        &updates,
        flips,
        list.mounted_len(),
        tree.len(),
        baseline_memory,
        peak_memory,
        &all,
        &changed,
        changed_frames,
        style_mean,
    );
    ExitCode::SUCCESS
}

/// 各阶段耗时累计（毫秒）。
#[derive(Default, Clone, Copy)]
struct PhaseTimes {
    update: f64,
    style: f64,
    anim: f64,
    layout: f64,
    flip: f64,
    paint: f64,
}

impl PhaseTimes {
    fn add(&mut self, other: &PhaseTimes) {
        self.update += other.update;
        self.style += other.style;
        self.anim += other.anim;
        self.layout += other.layout;
        self.flip += other.flip;
        self.paint += other.paint;
    }

    fn mean(&self, frames: usize) -> PhaseTimes {
        let frames = frames.max(1) as f64;
        PhaseTimes {
            update: self.update / frames,
            style: self.style / frames,
            anim: self.anim / frames,
            layout: self.layout / frames,
            flip: self.flip / frames,
            paint: self.paint / frames,
        }
    }
}

fn elapsed_ms(mark: Instant) -> f64 {
    mark.elapsed().as_secs_f64() * 1000.0
}

fn update_index(update: Update) -> usize {
    match update {
        Update::Unchanged => 0,
        Update::FirstBuild => 1,
        Update::Patched => 2,
        Update::Reordered => 3,
    }
}

#[allow(clippy::too_many_arguments)]
fn report(
    count: usize,
    frames: usize,
    samples: &[f64],
    updates: &[usize; 4],
    flips: usize,
    mounted: usize,
    tree_nodes: usize,
    baseline_memory: Option<usize>,
    peak_memory: Option<usize>,
    all: &PhaseTimes,
    changed: &PhaseTimes,
    changed_frames: usize,
    style_mean: f64,
) {
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let percentile = |p: f64| -> f64 {
        if sorted.is_empty() {
            return 0.0;
        }
        let index = ((sorted.len() as f64 - 1.0) * p).round() as usize;
        sorted[index.min(sorted.len() - 1)]
    };
    let mean = if sorted.is_empty() {
        0.0
    } else {
        sorted.iter().sum::<f64>() / sorted.len() as f64
    };

    println!("数据量      {count} 条");
    println!("帧数        {frames}（其中树变化的帧 {changed_frames}）");
    println!("每帧滚动    {SCROLL_STEP}px（列表视口 {VIEWPORT}px）");
    println!(
        "帧时间(ms)  P50 {:.3}  P95 {:.3}  P99 {:.3}  max {:.3}  mean {:.3}",
        percentile(0.50),
        percentile(0.95),
        percentile(0.99),
        sorted.last().copied().unwrap_or(0.0),
        mean
    );
    let all = all.mean(frames);
    let changed = changed.mean(changed_frames);
    println!(
        "阶段均值    全部帧  更新 {:.3}  样式 {:.3}  动画 {:.3}  布局 {:.3}  FLIP {:.3}  绘制 {:.3}",
        all.update, all.style, all.anim, all.layout, all.flip, all.paint
    );
    println!(
        "            变化帧  更新 {:.3}  样式 {:.3}  动画 {:.3}  布局 {:.3}  FLIP {:.3}  绘制 {:.3}",
        changed.update, changed.style, changed.anim, changed.layout, changed.flip, changed.paint
    );
    println!(
        "更新次数    未变 {}  首建 {}  patch {}  reorder {}",
        updates[0], updates[1], updates[2], updates[3]
    );
    println!("FLIP 动画   {flips} 段");
    println!("挂载项      {mounted}（树节点 {tree_nodes}）");
    println!(
        "样式单算    {style_mean:.3}ms/次（{} 节点，{:.1}µs/节点）",
        tree_nodes,
        style_mean * 1000.0 / tree_nodes.max(1) as f64
    );
    match (baseline_memory, peak_memory) {
        (Some(baseline), Some(peak)) => println!(
            "工作集      起始 {:.1}MB → 结束 {:.1}MB",
            baseline as f64 / 1_048_576.0,
            peak as f64 / 1_048_576.0
        ),
        _ => println!("工作集      不可用（非 Windows）"),
    }
}
