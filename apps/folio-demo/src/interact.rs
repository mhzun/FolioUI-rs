//! P5：脚本化交互冒烟。
//!
//! 用 folio-widgets 搭一个表单场景，驱动 folio-input 的 [`Session`]，
//! 每次按副作用重算样式 / 布局 / 绘制，再逐项断言原版行为：
//! Tab 走一圈且焦点环可见、IME 输入中文、复制粘贴、点 label 勾选、
//! 分段单选、选项卡切换（方向键只移焦点）、滚轮滚动、滚动条命中与拖动。

use folio_input::{
    editable_text, init_tabs, tab_order, Effects, InputEvent, Key, Modifiers, PointerButton,
    Session,
};
use folio_layout::scrollbar::vertical_scrollbar;
use folio_layout::{LayoutEngine, LayoutId, LayoutOptions, LayoutTree};
use folio_paint::{PaintOptions, Painter, ScrollbarPaint};
use folio_regress::{diff_rgba, render_rgba, DiffOptions, Image};
use folio_style::{Environment, NodeId, StyleEngine, StyledNode, Tree};
use folio_text::TextEngine;
use folio_values::Color;
use folio_widgets::{
    checkbox, checkbox_row, field, input, label, mount, segmented, segmented_item, tab, tab_panel,
    tabs, Element, FieldState, InputKind,
};

const WIDTH: u32 = 640;
const HEIGHT: u32 = 480;

/// 场景：名称输入框、复选行、分段控件、选项卡 + 面板、滚动盒。
fn scene() -> Element {
    Element::new("div")
        .style("padding:24px;display:flex;flex-direction:column;gap:16px;width:420px")
        .child(
            field()
                .child(label("名称"))
                .child(input(InputKind::Text, FieldState::Default).attr("placeholder", "输入名称")),
        )
        .child(checkbox_row().child(checkbox("启用自动获取", false)))
        .child(segmented().children([
            segmented_item("全部", true),
            segmented_item("进行中", false),
            segmented_item("已完成", false),
        ]))
        .child(tabs().children([tab("t1", "概览", true), tab("t2", "用量", false)]))
        .child(tab_panel("t1", false).text("概览面板"))
        .child(tab_panel("t2", true).text("用量面板"))
        .child(scroll_box())
}

/// 固定高度的滚动盒（8 行 × 40px，内容高 320px > 可视 80px）。
fn scroll_box() -> Element {
    const ROWS: [&str; 8] = [
        "第 1 行", "第 2 行", "第 3 行", "第 4 行", "第 5 行", "第 6 行", "第 7 行", "第 8 行",
    ];
    Element::new("div")
        .id("scroll-box")
        .style("height:80px;overflow-y:auto;border:1px solid #d0d0d0")
        .children(
            ROWS.iter()
                .map(|row| Element::new("div").style("height:40px;padding:8px").text(row)),
        )
}

fn layout_options() -> LayoutOptions {
    LayoutOptions {
        viewport_width: WIDTH as f32,
        viewport_height: HEIGHT as f32,
        device_scale: 1.0,
    }
}

/// 一次冒烟用的运行时：会话 + 样式 / 布局 / 绘制，按副作用增量重算。
struct Harness {
    tree: Tree,
    styled: Vec<StyledNode>,
    layout: LayoutTree,
    engine: StyleEngine<'static>,
    env: Environment,
    text: TextEngine,
    layout_engine: LayoutEngine,
    session: Session,
}

impl Harness {
    fn new() -> Self {
        let mut tree = Tree::new();
        mount(&mut tree, scene());
        init_tabs(&mut tree);
        let engine = StyleEngine::new(folio_tokens::tokens(), &[folio_tokens::sheet()]);
        let env = Environment {
            viewport_width: WIDTH as f32,
            viewport_height: HEIGHT as f32,
            ..Environment::default()
        };
        let styled = engine.compute(&tree, &env);
        let mut text = TextEngine::new();
        let mut layout_engine = LayoutEngine::new();
        let layout = layout_engine.layout(&tree, &styled, &layout_options(), &mut text);
        Self {
            tree,
            styled,
            layout,
            engine,
            env,
            text,
            layout_engine,
            session: Session::new(),
        }
    }

    /// 投喂一个事件，并按副作用重算样式 / 布局。
    fn apply(&mut self, event: InputEvent) -> Effects {
        let effects = self
            .session
            .apply(&mut self.tree, &self.styled, &self.layout, event);
        if effects.restyle {
            self.styled = self.engine.compute(&self.tree, &self.env);
        }
        if effects.relayout {
            self.layout = self.layout_engine.layout(
                &self.tree,
                &self.styled,
                &layout_options(),
                &mut self.text,
            );
        }
        effects
    }

    fn click(&mut self, x: f32, y: f32) -> Effects {
        self.apply(InputEvent::PointerDown {
            x,
            y,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        });
        self.apply(InputEvent::PointerUp {
            x,
            y,
            button: PointerButton::Primary,
        })
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) -> Effects {
        self.apply(InputEvent::KeyDown {
            key,
            modifiers,
            repeat: false,
        })
    }

    fn layout_id(&self, node: NodeId) -> LayoutId {
        self.layout
            .index
            .get(node)
            .copied()
            .flatten()
            .unwrap_or_else(|| panic!("节点 {node} 没有布局盒"))
    }

    fn center_of(&self, node: NodeId) -> (f32, f32) {
        let layout_node = &self.layout.nodes[self.layout_id(node)];
        (
            layout_node.x + layout_node.width / 2.0,
            layout_node.y + layout_node.height / 2.0,
        )
    }

    fn render(&mut self) -> Image {
        let options = PaintOptions {
            scrollbars: Some(ScrollbarPaint {
                hover_thumb: token_color("--f-text-4"),
                fallback_thumb: token_color("--f-border-strong"),
                hovered: self.session.hover_scrollbar(),
            }),
            ..PaintOptions::default()
        };
        let mut painter = Painter::new();
        let session = &self.session;
        render_rgba(WIDTH, HEIGHT, |canvas| {
            painter.paint_with_scroll(
                canvas,
                &self.tree,
                &self.styled,
                &self.layout,
                &options,
                &|node| session.scrolls().offset_of(node),
            );
        })
        .expect("离屏渲染失败")
    }
}

/// 主题里的颜色（`--f-text-4` 等）。
fn token_color(name: &str) -> Color {
    let text = folio_tokens::tokens()
        .resolve_text(name, &folio_tokens::TokenScope::LIGHT)
        .unwrap_or_default();
    folio_values::parse_color(&text)
        .and_then(|value| value.rgba())
        .unwrap_or(Color::rgb(0x80, 0x80, 0x80))
}

fn by_class(tree: &Tree, class: &str) -> Vec<NodeId> {
    let mut out = Vec::new();
    tree.walk(|id| {
        if tree.is_element(id) && tree.has_class(id, class) {
            out.push(id);
        }
    });
    out
}

fn by_id(tree: &Tree, id: &str) -> NodeId {
    let mut found = None;
    tree.walk(|node| {
        if found.is_none() && tree.node(node).id.as_deref() == Some(id) {
            found = Some(node);
        }
    });
    found.unwrap_or_else(|| panic!("场景里没有 id={id}"))
}

fn by_attr(tree: &Tree, name: &str, value: &str) -> NodeId {
    let mut found = None;
    tree.walk(|node| {
        if found.is_none() && tree.is_element(node) && tree.attr(node, name) == Some(value) {
            found = Some(node);
        }
    });
    found.unwrap_or_else(|| panic!("场景里没有 {name}={value}"))
}

fn button_children(tree: &Tree, parent: NodeId) -> Vec<NodeId> {
    tree.children(parent)
        .iter()
        .copied()
        .filter(|&child| tree.is_element(child) && tree.node(child).tag == "button")
        .collect()
}

fn child_input(tree: &Tree, parent: NodeId) -> NodeId {
    tree.children(parent)
        .iter()
        .copied()
        .find(|&child| tree.is_element(child) && tree.node(child).tag == "input")
        .expect("label 里应该有 input")
}

fn changed(a: &Image, b: &Image) -> u64 {
    diff_rgba(a, b, &DiffOptions::default())
        .map(|report| report.diff_pixels)
        .unwrap_or(0)
}

/// 冒烟报告：逐项打印，通过则只留一行汇总。
#[derive(Default)]
struct Report {
    failed: Vec<String>,
}

impl Report {
    fn check(&mut self, name: &str, ok: bool, detail: String) {
        if ok {
            println!("  ✓ {name}：{detail}");
        } else {
            println!("  ✗ {name}：{detail}");
            self.failed.push(format!("{name}（{detail}）"));
        }
    }
}

/// 跑完整套脚本化交互；任何一项不通过都返回错误。
pub fn run() -> Result<(), String> {
    let mut harness = Harness::new();
    let mut report = Report::default();
    let base = harness.render();

    // 1. Tab 走一圈：焦点环可见、可聚焦项全覆盖、绕回起点
    let order = tab_order(&harness.tree, &harness.styled);
    harness.key(Key::Tab, Modifiers::NONE);
    let first_focus = harness.session.focus();
    let after_tab = harness.render();
    let ring_pixels = changed(&base, &after_tab);
    let mut cycle = vec![first_focus];
    let mut all_visible = first_focus
        .is_some_and(|node| harness.tree.node(node).state.focus_visible);
    for _ in 1..order.len() {
        harness.key(Key::Tab, Modifiers::NONE);
        let focus = harness.session.focus();
        cycle.push(focus);
        all_visible &= focus.is_some_and(|node| harness.tree.node(node).state.focus_visible);
    }
    // 再按一次应该绕回起点（这一步会清掉上一个节点的 focus-visible，所以放在统计之后）
    harness.key(Key::Tab, Modifiers::NONE);
    let wraps = harness.session.focus() == first_focus;
    let covers_all = order.iter().all(|node| cycle.contains(&Some(*node)));
    report.check(
        "Tab 走一圈",
        wraps && covers_all && all_visible && ring_pixels > 0,
        format!(
            "可聚焦 {} 个，走过 {} 个，绕回起点 {wraps}，全部 focus-visible {all_visible}，焦点环差异像素 {ring_pixels}",
            order.len(),
            cycle.len()
        ),
    );

    // 2. IME 输入中文
    let name_input = by_class(&harness.tree, "f-input")[0];
    let (x, y) = harness.center_of(name_input);
    harness.click(x, y);
    harness.apply(InputEvent::CompositionStart);
    harness.apply(InputEvent::CompositionUpdate {
        text: "ni".to_string(),
        cursor: 2,
    });
    harness.apply(InputEvent::CompositionEnd {
        text: "你好".to_string(),
    });
    let typed = editable_text(&harness.tree, name_input);
    report.check(
        "IME 输入中文",
        typed == "你好",
        format!("输入框内容 {typed:?}"),
    );

    // 3. 复制粘贴：全选 → 复制 → 粘贴替换
    harness.key(Key::Char('a'), Modifiers::ctrl());
    let copy = harness.apply(InputEvent::Copy);
    harness.apply(InputEvent::Paste("世界".to_string()));
    let pasted = editable_text(&harness.tree, name_input);
    report.check(
        "复制粘贴",
        copy.clipboard.as_deref() == Some("你好") && pasted == "世界",
        format!(
            "剪贴板 {:?}，粘贴后 {pasted:?}",
            copy.clipboard.as_deref().unwrap_or("")
        ),
    );

    // 4. 点 label 文字勾选
    let checkbox_label = by_class(&harness.tree, "f-checkbox")[0];
    let checkbox_input = child_input(&harness.tree, checkbox_label);
    let label_text = by_class(&harness.tree, "f-checkbox__label")[0];
    let (x, y) = harness.center_of(label_text);
    let before = harness.render();
    harness.click(x, y);
    let after = harness.render();
    let checked = harness.tree.node(checkbox_input).state.checked;
    let pixels = changed(&before, &after);
    report.check(
        "点 label 勾选",
        checked && pixels > 0,
        format!("checked {checked}，画面差异像素 {pixels}"),
    );

    // 5. 分段控件单选
    let segmented = by_class(&harness.tree, "f-segmented")[0];
    let items = button_children(&harness.tree, segmented);
    let (x, y) = harness.center_of(items[1]);
    harness.click(x, y);
    let moved = harness.tree.has_class(items[1], "is-active")
        && !harness.tree.has_class(items[0], "is-active");
    report.check("分段单选", moved, format!("第二项激活 {moved}"));

    // 6. 选项卡：点击切换面板，方向键只移焦点
    let tabs = by_class(&harness.tree, "f-tabs")[0];
    let tab_buttons = button_children(&harness.tree, tabs);
    let (x, y) = harness.center_of(tab_buttons[1]);
    harness.click(x, y);
    let panel_a = by_attr(&harness.tree, "data-tab-panel", "t1");
    let panel_b = by_attr(&harness.tree, "data-tab-panel", "t2");
    let switched = harness.tree.attr(panel_a, "hidden").is_some()
        && harness.tree.attr(panel_b, "hidden").is_none()
        && harness.tree.has_class(tab_buttons[1], "is-active");
    harness.key(Key::ArrowLeft, Modifiers::NONE);
    let focus_only = harness.session.focus() == Some(tab_buttons[0])
        && harness.tree.has_class(tab_buttons[1], "is-active");
    report.check(
        "选项卡切换",
        switched && focus_only,
        format!("面板切换 {switched}，方向键只移焦点 {focus_only}"),
    );

    // 7. 滚轮滚动
    let scroll_box = by_id(&harness.tree, "scroll-box");
    let (x, y) = harness.center_of(scroll_box);
    let before = harness.render();
    let wheel = harness.apply(InputEvent::Wheel {
        x,
        y,
        dx: 0.0,
        dy: 40.0,
    });
    let offset = harness.session.scrolls().offset_of(scroll_box);
    let after = harness.render();
    let pixels = changed(&before, &after);
    report.check(
        "滚轮滚动",
        wheel.repaint && offset.1 > 0.0 && pixels > 0,
        format!("纵向偏移 {}，画面差异像素 {pixels}", offset.1),
    );

    // 8. 滚动条命中与拖动
    let layout_id = harness.layout_id(scroll_box);
    let geom = vertical_scrollbar(
        &harness.layout.nodes[layout_id],
        harness.session.scrolls().offset_of(scroll_box).1,
    )
    .expect("内容溢出应该有滚动条");
    let track_x = geom.track[0] + geom.track[2] / 2.0;
    let thumb_y = geom.thumb[1] + geom.thumb[3] / 2.0;
    harness.apply(InputEvent::PointerMove {
        x: track_x,
        y: thumb_y,
    });
    let hovered = harness.session.hover_scrollbar() == Some(scroll_box);
    let before = harness.render();
    harness.apply(InputEvent::PointerDown {
        x: track_x,
        y: thumb_y,
        button: PointerButton::Primary,
        modifiers: Modifiers::NONE,
    });
    harness.apply(InputEvent::PointerMove {
        x: track_x,
        y: thumb_y + 20.0,
    });
    harness.apply(InputEvent::PointerUp {
        x: track_x,
        y: thumb_y + 20.0,
        button: PointerButton::Primary,
    });
    let dragged = harness.session.scrolls().offset_of(scroll_box).1;
    let after = harness.render();
    let pixels = changed(&before, &after);
    report.check(
        "滚动条命中与拖动",
        hovered && dragged > offset.1 && pixels > 0,
        format!(
            "悬停命中 {hovered}，拖动后偏移 {} → {dragged}，画面差异像素 {pixels}",
            offset.1
        ),
    );

    if report.failed.is_empty() {
        println!("交互冒烟：8 项全部通过");
        Ok(())
    } else {
        Err(format!("交互冒烟未通过：{}", report.failed.join("；")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_anim::Animator;
    use folio_widgets::{
        section, section_body, section_head, section_icon, section_inner, SectionIcon,
    };

    /// 折叠分区场景：头部 + 200px 高的内容。
    fn collapse_scene() -> Element {
        Element::new("div")
            .style("padding:24px;width:420px")
            .child(
                section(false)
                    .child(
                        section_head(false)
                            .child(section_icon(SectionIcon::Usage))
                            .child(Element::new("span").class("f-section__title").text("用量")),
                    )
                    .child(
                        section_body().child(
                            section_inner()
                                .child(Element::new("div").style("height:200px").text("内容")),
                        ),
                    ),
            )
    }

    /// `grid-template-rows: 1fr → 0fr` 的折叠过渡必须**每帧重排**，分区高度才会平滑收起。
    #[test]
    fn collapse_transition_relayouts_every_frame() {
        let mut tree = Tree::new();
        mount(&mut tree, collapse_scene());
        assert_eq!(folio_input::init_collapse(&mut tree), 1);

        let engine = StyleEngine::new(folio_tokens::tokens(), &[folio_tokens::sheet()]);
        let env = Environment {
            viewport_width: WIDTH as f32,
            viewport_height: HEIGHT as f32,
            ..Environment::default()
        };
        let mut styled = engine.compute(&tree, &env);
        let mut text = TextEngine::new();
        let mut layout_engine = LayoutEngine::new();
        let options = layout_options();
        let mut layout = layout_engine.layout(&tree, &styled, &options, &mut text);

        let body = by_class(&tree, "f-section__body")[0];
        let body_id = layout.index[body].expect("折叠体应有布局盒");
        let expanded = layout.nodes[body_id].height;
        assert!(expanded > 150.0, "展开高度 {expanded}");

        // 点头部 → 收起
        let head = by_class(&tree, "f-section__head")[0];
        let head_id = layout.index[head].expect("头部应有布局盒");
        let (x, y) = {
            let node = &layout.nodes[head_id];
            (node.x + node.width / 2.0, node.y + node.height / 2.0)
        };
        let mut session = Session::new();
        let mut animator = Animator::new(folio_tokens::keyframes(), folio_tokens::tokens());
        animator.set_environment(env);
        // 先同步一次：建立轨道（否则首次出现的目标值不会触发过渡）。
        animator.sync(&tree, &styled, 0.0);
        for event in [
            InputEvent::PointerDown {
                x,
                y,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
            InputEvent::PointerUp {
                x,
                y,
                button: PointerButton::Primary,
            },
        ] {
            session.apply(&mut tree, &styled, &layout, event);
        }
        assert!(
            tree.has_class(by_class(&tree, "f-section")[0], "is-collapsed"),
            "点击头部后分区应进入收起态"
        );

        // 重算目标值并再次同步 → 过渡从 1fr 走向 0fr（`--f-dur-slow` = 340ms）。
        styled = engine.compute(&tree, &env);
        animator.sync(&tree, &styled, 0.0);

        const STEPS: usize = 8;
        let mut heights = Vec::with_capacity(STEPS + 1);
        let mut relayouts = 0usize;
        for step in 0..=STEPS {
            let now = step as f64 * 340.0 / STEPS as f64;
            let active = animator.tick(&mut styled, now);
            if animator.layout_dirty() {
                relayouts += 1;
                layout = layout_engine.layout(&tree, &styled, &options, &mut text);
            }
            heights.push(layout.nodes[body_id].height);
            assert_eq!(active, step < STEPS, "第 {step} 帧的活动状态不对");
        }

        assert!(relayouts >= STEPS, "过渡帧每帧都要重排，实际 {relayouts} 次");
        assert!(
            (heights[0] - expanded).abs() < 1.0,
            "起点应等于展开高度：{heights:?}"
        );
        for pair in heights.windows(2) {
            assert!(pair[1] <= pair[0] + 1e-3, "高度应单调不增：{heights:?}");
        }
        assert!(
            heights[1] > 1.0 && heights[1] < expanded - 1.0,
            "首帧应介于展开与收起之间：{heights:?}"
        );
        assert!(heights[STEPS] < 0.5, "终点应收起：{heights:?}");
    }
}
