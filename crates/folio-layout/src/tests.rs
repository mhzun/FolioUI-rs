//! 布局引擎测试：块级盒、盒模型、flex、文本测量 / 对齐 / 省略号、伪元素、
//! `display: none` / `contents`、健壮性与 FolioUI 卡片冒烟。

use folio_style::computed::{
    AlignItems, BorderStyle, BoxSizing, Display, Edges, FlexDirection, LineHeight, Position,
    RepeatCount, TextAlign, TextOverflow, TextTransform, TrackSize, WhiteSpace,
};
use folio_style::{ComputedStyle, Environment, NodeId, StyleEngine, StyledNode, Tree};
use folio_text::TextEngine;
use folio_values::Length;

use crate::{LayoutEngine, LayoutKind, LayoutNode, LayoutOptions, LayoutTree};

const VIEWPORT: LayoutOptions = LayoutOptions {
    viewport_width: 800.0,
    viewport_height: 600.0,
    device_scale: 1.0,
};

fn styled_of(len: usize) -> Vec<StyledNode> {
    (0..len)
        .map(|_| StyledNode {
            style: ComputedStyle::default(),
            before: None,
            after: None,
            placeholder: None,
            swatch_wrapper: None,
            swatch: None,
        })
        .collect()
}

fn run(tree: &Tree, styled: &[StyledNode]) -> LayoutTree {
    let mut engine = LayoutEngine::new();
    let mut text = TextEngine::new();
    engine.layout(tree, styled, &VIEWPORT, &mut text)
}

fn node_of(layout: &LayoutTree, src: NodeId) -> &LayoutNode {
    let id = layout.index[src].expect("元素应生成布局节点");
    &layout.nodes[id]
}

fn text_node_of(layout: &LayoutTree, src: NodeId) -> &LayoutNode {
    layout
        .nodes
        .iter()
        .find(|node| node.kind == LayoutKind::Text && node.source == src)
        .expect("文本节点应生成布局节点")
}

fn close(actual: f32, expected: f32) -> bool {
    (actual - expected).abs() < 0.01
}

#[test]
fn block_child_geometry_follows_parent_border_and_padding() {
    let mut tree = Tree::new();
    let root = tree.element("div");
    let child = tree.element("div");
    tree.append(root, child);
    tree.set_root(root);

    let mut styled = styled_of(tree.len());
    let parent = &mut styled[root].style;
    parent.width = Length::Px(200.0);
    parent.height = Length::Px(100.0);
    parent.box_sizing = BoxSizing::BorderBox;
    parent.padding = Edges::all(Length::Px(20.0));
    parent.border_width = Edges::all(10.0);
    parent.border_style = Edges::all(BorderStyle::Solid);
    styled[child].style.width = Length::Percent(50.0);
    styled[child].style.height = Length::Px(30.0);

    let layout = run(&tree, &styled);
    let parent = node_of(&layout, root);
    assert!(close(parent.width, 200.0));
    assert!(close(parent.height, 100.0));
    // 内容盒 = border box - border - padding = 200 - 20 - 40
    assert!(close(parent.content_width, 140.0));
    assert!(close(parent.content_height, 40.0));
    assert!(close(parent.border[0], 10.0));
    assert!(close(parent.padding[3], 20.0));

    let child = node_of(&layout, child);
    // 50% 的基准是父内容盒宽度；location 相对父节点 border box 原点。
    assert!(close(child.width, 70.0));
    assert!(close(child.height, 30.0));
    assert!(close(child.x, parent.x + 10.0 + 20.0));
    assert!(close(child.y, parent.y + 10.0 + 20.0));
}

#[test]
fn border_box_sizing_matches_css() {
    let mut tree = Tree::new();
    let root = tree.element("div");
    tree.set_root(root);

    let mut styled = styled_of(tree.len());
    let style = &mut styled[root].style;
    style.box_sizing = BoxSizing::BorderBox;
    style.width = Length::Px(100.0);
    style.padding = Edges::all(Length::Px(10.0));
    style.border_width = Edges::all(2.0);
    style.border_style = Edges::all(BorderStyle::Solid);

    let layout = run(&tree, &styled);
    let node = node_of(&layout, root);
    assert!(close(node.width, 100.0));
    assert!(close(node.content_width, 76.0));
    assert!(close(node.content_x, node.x + 12.0));
}

#[test]
fn flex_row_gap_and_grow() {
    let mut tree = Tree::new();
    let root = tree.element("div");
    let grow = tree.element("div");
    let fixed = tree.element("div");
    tree.append(root, grow);
    tree.append(root, fixed);
    tree.set_root(root);

    let mut styled = styled_of(tree.len());
    let container = &mut styled[root].style;
    container.display = Display::Flex;
    container.width = Length::Px(300.0);
    container.height = Length::Px(50.0);
    container.column_gap = Length::Px(10.0);
    let item = &mut styled[grow].style;
    item.flex_grow = 1.0;
    item.flex_shrink = 1.0;
    item.flex_basis = Length::Auto;
    styled[fixed].style.width = Length::Px(80.0);

    let layout = run(&tree, &styled);
    let grow = node_of(&layout, grow);
    let fixed = node_of(&layout, fixed);
    // 300 - 80 - 10（gap）= 210
    assert!(close(grow.width, 210.0));
    assert!(close(fixed.width, 80.0));
    assert!(close(fixed.x, grow.x + grow.width + 10.0));
    assert!(close(grow.y, fixed.y));
}

#[test]
fn flex_column_align_items_center() {
    let mut tree = Tree::new();
    let root = tree.element("div");
    let child = tree.element("div");
    tree.append(root, child);
    tree.set_root(root);

    let mut styled = styled_of(tree.len());
    let container = &mut styled[root].style;
    container.display = Display::Flex;
    container.flex_direction = FlexDirection::Column;
    container.align_items = AlignItems::Center;
    container.width = Length::Px(200.0);
    container.height = Length::Px(200.0);
    styled[child].style.width = Length::Px(50.0);
    styled[child].style.height = Length::Px(20.0);

    let layout = run(&tree, &styled);
    let container = node_of(&layout, root);
    let child = node_of(&layout, child);
    assert!(close(child.width, 50.0));
    assert!(close(child.height, 20.0));
    assert!(close(child.x, container.content_x + 75.0));
    assert!(close(child.y, container.content_y));
}

#[test]
fn text_measurement_uses_parent_typography() {
    let mut tree = Tree::new();
    let root = tree.element("div");
    let text = tree.text("以太网 128");
    tree.append(root, text);
    tree.set_root(root);

    let mut styled = styled_of(tree.len());
    let style = &mut styled[root].style;
    style.width = Length::Px(400.0);
    style.font_size = 13.0;
    style.line_height = LineHeight::Multiplier(1.55);

    let layout = run(&tree, &styled);
    let node = text_node_of(&layout, text);
    let text_layout = node.text.as_ref().expect("文本节点应有最终排版");
    assert!(text_layout.width() > 0.0);
    // 13px × 1.55 ≈ 20.15（按文本引擎实际行盒断言，容忍字体度量差异）。
    assert!(
        (text_layout.height() - 20.15).abs() < 1.5,
        "行盒高度 {}",
        text_layout.height()
    );
    assert!(close(node.height, text_layout.height()));
    assert!(close(node.text_x, node.content_x));
    assert!(close(node.text_y, node.content_y));
    let baseline = node.baseline.expect("文本节点应有基线");
    assert!(close(baseline, text_layout.baseline()));
}

#[test]
fn nowrap_text_does_not_wrap() {
    let mut tree = Tree::new();
    let root = tree.element("div");
    let text = tree.text("这是一段很长很长很长很长很长很长的文本内容");
    tree.append(root, text);
    tree.set_root(root);

    let mut styled = styled_of(tree.len());
    let style = &mut styled[root].style;
    style.width = Length::Px(100.0);
    style.white_space = WhiteSpace::NoWrap;

    let layout = run(&tree, &styled);
    let node = text_node_of(&layout, text);
    let text_layout = node.text.as_ref().expect("文本节点应有最终排版");
    assert_eq!(text_layout.lines().len(), 1);
    assert!(text_layout.width() > 100.0);
}

#[test]
fn ellipsis_truncates_single_line() {
    let mut tree = Tree::new();
    let root = tree.element("div");
    let text = tree.text("这是一段很长很长很长很长很长很长的文本内容");
    tree.append(root, text);
    tree.set_root(root);

    let mut styled = styled_of(tree.len());
    let style = &mut styled[root].style;
    style.width = Length::Px(60.0);
    style.white_space = WhiteSpace::NoWrap;
    style.text_overflow = TextOverflow::Ellipsis;

    let layout = run(&tree, &styled);
    let node = text_node_of(&layout, text);
    let text_layout = node.text.as_ref().expect("文本节点应有最终排版");
    assert_eq!(text_layout.lines().len(), 1);
    assert!(
        text_layout.text().ends_with('…'),
        "应被省略号截断：{}",
        text_layout.text()
    );
}

#[test]
fn text_align_right_is_resolved_inside_text_layout() {
    let mut tree = Tree::new();
    let root = tree.element("div");
    let text = tree.text("128");
    tree.append(root, text);
    tree.set_root(root);

    let mut styled = styled_of(tree.len());
    let style = &mut styled[root].style;
    style.width = Length::Px(200.0);
    style.text_align = TextAlign::Right;

    let layout = run(&tree, &styled);
    let node = text_node_of(&layout, text);
    let text_layout = node.text.as_ref().expect("文本节点应有最终排版");
    assert!(text_layout.width() < node.content_width);
    // 文本块原点就是内容盒原点，右对齐偏移在 TextLayout 内部。
    assert!(close(node.text_x, node.content_x));
    assert!(node.text_x + text_layout.width() <= node.content_x + node.content_width + 0.01);
}

#[test]
fn absolute_before_pseudo_uses_host_padding_box() {
    let mut tree = Tree::new();
    let host = tree.element("div");
    tree.set_root(host);

    let mut styled = styled_of(tree.len());
    let host_style = &mut styled[host].style;
    host_style.position = Position::Relative;
    host_style.width = Length::Px(200.0);
    host_style.height = Length::Px(100.0);
    host_style.padding = Edges::all(Length::Px(20.0));
    host_style.border_width = Edges::all(10.0);
    host_style.border_style = Edges::all(BorderStyle::Solid);

    let before = ComputedStyle {
        content: Some(String::new()),
        position: Position::Absolute,
        left: Length::Px(0.0),
        top: Length::Px(14.0),
        width: Length::Px(3.0),
        ..Default::default()
    };
    styled[host].before = Some(Box::new(before));

    let layout = run(&tree, &styled);
    let host_node = node_of(&layout, host);
    let before_id = layout
        .nodes
        .iter()
        .position(|node| node.kind == LayoutKind::Before)
        .expect("应生成 ::before 盒子");
    let before = &layout.nodes[before_id];
    assert_eq!(before.source, host);
    assert_eq!(before.parent, Some(layout.index[host].unwrap()));
    assert_eq!(host_node.children.first().copied(), Some(before_id));
    assert!(close(before.width, 3.0));
    // 包含块是宿主的 padding box：border box 原点 + border + inset。
    assert!(close(before.x, host_node.x + 10.0));
    assert!(close(before.y, host_node.y + 10.0 + 14.0));
}

#[test]
fn display_none_skips_subtree_and_contents_splices_children() {
    let mut tree = Tree::new();
    let root = tree.element("div");
    let hidden = tree.element("div");
    let hidden_child = tree.element("span");
    let wrapper = tree.element("div");
    let first = tree.element("span");
    let second = tree.element("span");
    tree.append(root, hidden);
    tree.append(hidden, hidden_child);
    tree.append(root, wrapper);
    tree.append(wrapper, first);
    tree.append(wrapper, second);
    tree.set_root(root);

    let mut styled = styled_of(tree.len());
    styled[hidden].style.display = Display::None;
    styled[wrapper].style.display = Display::Contents;

    let layout = run(&tree, &styled);
    assert!(layout.index[hidden].is_none());
    assert!(layout.index[hidden_child].is_none());
    assert!(layout.index[wrapper].is_none());

    let root_node = node_of(&layout, root);
    let expected = vec![
        layout.index[first].expect("contents 的子节点应接到父节点"),
        layout.index[second].expect("contents 的子节点应接到父节点"),
    ];
    assert_eq!(root_node.children, expected);
}

#[test]
fn empty_tree_and_missing_root_do_not_panic() {
    let empty = Tree::new();
    let layout = run(&empty, &[]);
    assert!(layout.nodes.is_empty());
    assert!(layout.root.is_none());
    assert!(layout.index.is_empty());

    let mut orphan = Tree::new();
    let node = orphan.element("div");
    let layout = run(&orphan, &styled_of(orphan.len()));
    assert!(layout.nodes.is_empty());
    assert!(layout.root.is_none());
    assert!(layout.index[node].is_none());

    // 样式数组比源树短：缺项退化为默认样式，不 panic。
    let mut tree = Tree::new();
    let root = tree.element("div");
    let text = tree.text("ok");
    tree.append(root, text);
    tree.set_root(root);
    let layout = run(&tree, &[]);
    assert_eq!(layout.root, Some(0));
    assert!(layout.nodes[0].width > 0.0);
    assert!(text_node_of(&layout, text).text.is_some());

    // 文本节点没有父元素：退化为自身 / 默认样式，不 panic。
    let mut lone = Tree::new();
    let lone_text = lone.text("孤立的文本");
    lone.set_root(lone_text);
    let layout = run(&lone, &styled_of(lone.len()));
    assert_eq!(layout.root, Some(0));
    assert!(layout.nodes[0].text.is_some());
}

#[test]
fn scroll_size_covers_overflowing_descendants() {
    let mut tree = Tree::new();
    let root = tree.element("div");
    let child = tree.element("div");
    tree.append(root, child);
    tree.set_root(root);

    let mut styled = styled_of(tree.len());
    let container = &mut styled[root].style;
    container.width = Length::Px(100.0);
    container.height = Length::Px(50.0);
    container.box_sizing = BoxSizing::BorderBox;
    container.padding = Edges::all(Length::Px(10.0));
    styled[child].style.width = Length::Px(300.0);
    styled[child].style.height = Length::Px(200.0);

    let layout = run(&tree, &styled);
    let container = node_of(&layout, root);
    let child = node_of(&layout, child);
    assert!(close(container.content_width, 80.0));
    assert!(close(container.content_height, 30.0));
    assert!(close(child.x, container.content_x));
    assert!(close(child.y, container.content_y));
    // 滚动内容尺寸 = CSS `scrollWidth` / `scrollHeight`：后代 border box 末尾 + 末尾内边距。
    assert!(close(container.scroll_width, 320.0));
    assert!(close(container.scroll_height, 220.0));
    assert!(close(container.scroll_range().0, 220.0));
    assert!(close(child.scroll_width, 300.0));
}

#[test]
fn folio_card_smoke() {
    let mut tree = Tree::new();
    let html = tree.element("html");
    let body = tree.element("body");
    let card = tree.element("div");
    let main = tree.element("div");
    let title = tree.element("div");
    let name = tree.element("span");
    let name_text = tree.text("以太网");
    let side = tree.element("div");
    let value = tree.element("div");
    let value_text = tree.text("128");
    tree.append(html, body);
    tree.append(body, card);
    tree.append(card, main);
    tree.append(card, side);
    tree.append(main, title);
    tree.append(title, name);
    tree.append(name, name_text);
    tree.append(side, value);
    tree.append(value, value_text);
    tree.set_root(html);
    tree.class(body, "f-body");
    tree.class(card, "f-card");
    tree.class(main, "f-card__main");
    tree.class(title, "f-card__title");
    tree.class(name, "f-card__name");
    tree.class(side, "f-card__side");
    tree.class(value, "f-value");

    let env = Environment::default();
    let styled = StyleEngine::folio().compute(&tree, &env);
    let mut engine = LayoutEngine::new();
    let mut text = TextEngine::new();
    let layout = engine.layout(
        &tree,
        &styled,
        &LayoutOptions {
            viewport_width: env.viewport_width,
            viewport_height: env.viewport_height,
            device_scale: 1.0,
        },
        &mut text,
    );

    let card_node = node_of(&layout, card);
    assert!(card_node.height > 0.0);
    assert!(close(card_node.width, env.viewport_width));

    let main_node = node_of(&layout, main);
    let side_node = node_of(&layout, side);
    assert!(side_node.x >= main_node.x + main_node.width);

    let value_node = node_of(&layout, value);
    let value_text_node = &layout.nodes[value_node.children[0]];
    let value_layout = value_text_node.text.as_ref().expect("f-value 应有文本");
    assert!(value_layout.width() > 0.0);
}

// —— 行内格式化上下文（IFC）——

/// 某个源文本节点的全部片段（按行盒顺序）。
fn fragments_of(layout: &LayoutTree, src: NodeId) -> Vec<&LayoutNode> {
    layout
        .nodes
        .iter()
        .filter(|node| node.kind == LayoutKind::Text && node.source == src)
        .collect()
}

/// 给样式挂一个未建模的原始值（`vertical-align` 等目前走 `extra`）。
fn set_extra(style: &mut ComputedStyle, name: &str, value: &str) {
    style.extra.push((
        name.to_string(),
        vec![folio_css::Token::Ident(value.to_string())],
    ));
}

#[test]
fn cjk_text_wraps_into_line_boxes() {
    let mut tree = Tree::new();
    let root = tree.element("div");
    let text = tree.text("一二三四五六七八九十一二三四五六七八九十一二三四五六七八九十");
    tree.append(root, text);
    tree.set_root(root);

    let mut styled = styled_of(tree.len());
    styled[root].style.width = Length::Px(100.0);
    styled[root].style.font_size = 16.0;

    let layout = run(&tree, &styled);
    let container = node_of(&layout, root);
    let fragments = fragments_of(&layout, text);

    // 期望值来源：CJK 任意两字之间可断（`word-break: normal`），内容盒 100px，
    // 所以必然折成多行；每行片段左对齐到内容盒原点，行距均匀。
    assert!(fragments.len() > 1, "100px 放 30 个汉字必须换行");
    assert!(fragments[0].y >= container.content_y - 0.01);
    for (index, fragment) in fragments.iter().enumerate() {
        assert!(close(fragment.x, container.content_x), "第 {index} 行应左对齐");
        let text_layout = fragment.text.as_ref().expect("片段应带排版结果");
        assert!(
            text_layout.width() <= container.content_width + 0.01,
            "贪心断行后每行都不应溢出内容盒"
        );
    }
    // 行距均匀：相邻片段的 y 差恒等于行盒高度。
    let step = fragments[1].y - fragments[0].y;
    assert!(step > 0.0);
    for pair in fragments.windows(2) {
        assert!(close(pair[1].y - pair[0].y, step), "行距应均匀");
    }
    // 片段拼起来必须等于源文本（断行不丢字）。
    let joined: String = fragments
        .iter()
        .map(|fragment| fragment.text.as_ref().unwrap().text().to_string())
        .collect();
    assert_eq!(joined, tree.node(text).text);
}

#[test]
fn text_align_center_and_right_offset_inline_fragments() {
    for (align, expected) in [(TextAlign::Center, 0.5), (TextAlign::Right, 1.0)] {
        let mut tree = Tree::new();
        let root = tree.element("div");
        let text = tree.text("128");
        tree.append(root, text);
        tree.set_root(root);

        let mut styled = styled_of(tree.len());
        styled[root].style.width = Length::Px(200.0);
        styled[root].style.text_align = align;

        let layout = run(&tree, &styled);
        let container = node_of(&layout, root);
        let fragment = fragments_of(&layout, text)[0];
        let text_layout = fragment.text.as_ref().unwrap();
        // 独占一行的文本片段沿用 P2 的表示：片段盒占满行宽，对齐在 TextLayout 内部解析。
        assert!(close(fragment.text_x, fragment.content_x));
        assert!(close(fragment.width, container.content_width));
        let line = &text_layout.lines()[0];
        let expected_x = container.content_x + expected * (container.content_width - line.width);
        assert!(
            close(fragment.text_x + line.x, expected_x),
            "{align:?} 应把行内容推到 {expected_x}"
        );
    }
}

#[test]
fn mixed_inline_children_share_one_line_box() {
    let mut tree = Tree::new();
    let root = tree.element("p");
    let before = tree.text("前");
    let span = tree.element("span");
    let middle = tree.text("中");
    let after = tree.text("后");
    tree.append(root, before);
    tree.append(root, span);
    tree.append(span, middle);
    tree.append(root, after);
    tree.set_root(root);

    let mut styled = styled_of(tree.len());
    styled[root].style.width = Length::Px(400.0);
    styled[span].style.display = Display::Inline;

    let layout = run(&tree, &styled);
    let head = fragments_of(&layout, before)[0];
    let body = fragments_of(&layout, middle)[0];
    let tail = fragments_of(&layout, after)[0];

    // 期望值来源：三个片段同属一个行盒，因此 y 相同；`span` 的片段盒必须包住「中」。
    assert!(close(head.y, body.y));
    assert!(close(body.y, tail.y));
    assert!(head.x < body.x && body.x < tail.x);

    let span_fragment = node_of(&layout, span);
    assert_eq!(span_fragment.kind, LayoutKind::Element);
    let inner = body.text.as_ref().unwrap();
    let inner_left = body.text_x + inner.lines()[0].x;
    let inner_right = inner_left + inner.lines()[0].width;
    assert!(span_fragment.x <= inner_left + 0.01);
    assert!(span_fragment.x + span_fragment.width >= inner_right - 0.01);
}

#[test]
fn white_space_nowrap_and_pre() {
    // `nowrap`：不换行。
    let mut tree = Tree::new();
    let root = tree.element("div");
    let text = tree.text("一二三四五六七八九十一二三四五六七八九十");
    tree.append(root, text);
    tree.set_root(root);
    let mut styled = styled_of(tree.len());
    styled[root].style.width = Length::Px(100.0);
    styled[root].style.white_space = WhiteSpace::NoWrap;
    let layout = run(&tree, &styled);
    assert_eq!(fragments_of(&layout, text).len(), 1);

    // `pre`：保留换行。
    let mut tree = Tree::new();
    let root = tree.element("div");
    let text = tree.text("a\nb");
    tree.append(root, text);
    tree.set_root(root);
    let mut styled = styled_of(tree.len());
    styled[root].style.white_space = WhiteSpace::Pre;
    let layout = run(&tree, &styled);
    let fragments = fragments_of(&layout, text);
    assert_eq!(fragments.len(), 2);
    assert_eq!(fragments[0].text.as_ref().unwrap().text(), "a");
    assert_eq!(fragments[1].text.as_ref().unwrap().text(), "b");
    assert!(fragments[1].y > fragments[0].y);
}

#[test]
fn whitespace_collapses_in_normal_mode() {
    let mut tree = Tree::new();
    let root = tree.element("div");
    let text = tree.text("  a \n  b  ");
    tree.append(root, text);
    tree.set_root(root);

    let mut styled = styled_of(tree.len());
    styled[root].style.width = Length::Px(400.0);
    styled[root].style.white_space = WhiteSpace::Normal;

    let layout = run(&tree, &styled);
    let fragments = fragments_of(&layout, text);
    assert_eq!(fragments.len(), 1);
    // 连续 ASCII 空白折叠成一个空格，行首行尾空白丢弃。
    assert_eq!(fragments[0].text.as_ref().unwrap().text(), "a b");
}

#[test]
fn text_transform_uppercase_changes_typeset_text() {
    let mut tree = Tree::new();
    let root = tree.element("div");
    let text = tree.text("abc def");
    tree.append(root, text);
    tree.set_root(root);

    let mut styled = styled_of(tree.len());
    styled[root].style.text_transform = TextTransform::Uppercase;

    let layout = run(&tree, &styled);
    let fragment = fragments_of(&layout, text)[0];
    assert_eq!(fragment.text.as_ref().unwrap().text(), "ABC DEF");
}

#[test]
fn atomic_inline_box_shares_line_and_middle_aligns() {
    let mut tree = Tree::new();
    let root = tree.element("div");
    let before = tree.text("前");
    let chip = tree.element("span");
    let chip_text = tree.text("中");
    let after = tree.text("后");
    tree.append(root, before);
    tree.append(root, chip);
    tree.append(chip, chip_text);
    tree.append(root, after);
    tree.set_root(root);

    let mut styled = styled_of(tree.len());
    styled[root].style.width = Length::Px(400.0);
    styled[root].style.font_size = 16.0;
    styled[chip].style.display = Display::InlineBlock;
    styled[chip].style.width = Length::Px(40.0);
    styled[chip].style.height = Length::Px(20.0);
    set_extra(&mut styled[chip].style, "vertical-align", "middle");

    let layout = run(&tree, &styled);
    let head = fragments_of(&layout, before)[0];
    let tail = fragments_of(&layout, after)[0];
    let chip_node = node_of(&layout, chip);

    // 原子行内盒与文本同行：水平方向夹在两段文本之间。
    assert!(head.x < chip_node.x && chip_node.x < tail.x);
    assert!(chip_node.y + chip_node.height > head.y);
    assert!(chip_node.y < head.y + head.height);

    // 期望值来源：`vertical-align: middle` 把外边距盒的垂直中点对齐到
    // 「行基线 − x-height / 2」，这里 x-height 用 0.5 × 根字号近似。
    let line_baseline = head.y + head.baseline.expect("文本片段应带基线");
    let center = chip_node.y + chip_node.height / 2.0;
    assert!(
        close(center, line_baseline - 0.25 * 16.0),
        "middle 应把原子盒中点对齐到 基线 − 0.25em（实际 {center} / 基线 {line_baseline}）"
    );
}

/// 期望值来源：`fixtures/p7-demo.html` 的 `.f-pane__foot > .f-btn--block`
/// （`display: inline-flex; overflow: hidden; height: 38px; width: 100%`）。
///
/// Chromium 实测：行盒高度正好等于按钮高度 38px——`inline-flex` 的基线是第一个
/// 带基线的子项（文本）的基线，而不是 CSS 2.1 的「行内块 + overflow ≠ visible
/// → 外边距盒底边」。
#[test]
fn inline_flex_atomic_box_uses_first_item_baseline() {
    let mut tree = Tree::new();
    let root = tree.element("div");
    let button = tree.element("button");
    let label = tree.text("应用设置");
    tree.append(root, button);
    tree.append(button, label);
    tree.set_root(root);

    let mut styled = styled_of(tree.len());
    styled[root].style.width = Length::Px(400.0);
    styled[root].style.font_size = 13.0;
    styled[root].style.line_height = LineHeight::Px(20.15);
    styled[button].style.display = Display::InlineFlex;
    styled[button].style.width = Length::Percent(100.0);
    styled[button].style.height = Length::Px(38.0);
    styled[button].style.align_items = AlignItems::Center;
    styled[button].style.font_size = 13.0;
    set_extra(&mut styled[button].style, "overflow", "hidden");

    let layout = run(&tree, &styled);
    let root_node = node_of(&layout, root);
    let button_node = node_of(&layout, button);

    // 指定宽度按包含块解析，不走 shrink-to-fit。
    assert!(close(button_node.width, 400.0), "按钮宽度 {}", button_node.width);
    // 行盒被按钮自身的 ascent / descent 完全覆盖：容器高度 = 38。
    assert!(
        close(root_node.height, 38.0),
        "容器高度 {} 应等于按钮高度 38",
        root_node.height
    );
    assert!(close(button_node.y, root_node.content_y));
}

#[test]
fn mixed_block_and_inline_children_create_anonymous_block_boxes() {
    let mut tree = Tree::new();
    let root = tree.element("div");
    let lead = tree.text("a");
    let block = tree.element("div");
    let block_text = tree.text("b");
    let trail = tree.text("c");
    tree.append(root, lead);
    tree.append(root, block);
    tree.append(block, block_text);
    tree.append(root, trail);
    tree.set_root(root);

    let mut styled = styled_of(tree.len());
    styled[root].style.width = Length::Px(400.0);
    styled[block].style.display = Display::Block;
    styled[block].style.height = Length::Px(30.0);

    let layout = run(&tree, &styled);
    let block_node = node_of(&layout, block);
    let lead_fragment = fragments_of(&layout, lead)[0];
    let trail_fragment = fragments_of(&layout, trail)[0];

    // 匿名块盒：`LayoutKind::Element`，来源是行内段里的文本节点（因此不在 `index` 里）。
    let anonymous: Vec<&LayoutNode> = layout
        .nodes
        .iter()
        .filter(|node| {
            node.kind == LayoutKind::Element
                && !tree.is_element(node.source)
                && layout.index[node.source].is_none()
        })
        .collect();
    assert_eq!(anonymous.len(), 2, "两段行内内容各包一个匿名块盒");

    // 行内内容不会跑到块级盒子旁边：前一段在块盒上方，后一段在下方。
    assert!(lead_fragment.y + lead_fragment.height <= block_node.y + 0.01);
    assert!(trail_fragment.y >= block_node.y + block_node.height - 0.01);
    // 匿名块盒不产生任何装饰：几何归零或仅作为片段的容器。
    for node in &anonymous {
        assert!(node.children.iter().all(|child| *child > 0));
    }
}

/// 规则一：块容器的子节点序列里，只含可折叠空白的连续行内内容不生成任何盒子。
///
/// 期望值来源：Chromium 在块级格式化上下文里把纯空白完全丢弃（不是「高度为 0」，
/// 是不参与布局），所以空白既不产生匿名块盒也不产生行盒，块级兄弟之间没有空隙。
#[test]
fn whitespace_only_runs_between_block_siblings_create_no_boxes() {
    let mut tree = Tree::new();
    let root = tree.element("div");
    let lead = tree.text("\n  ");
    let first = tree.element("p");
    let first_text = tree.text("甲");
    let middle = tree.text("\n  ");
    let second = tree.element("p");
    let second_text = tree.text("乙");
    let trail = tree.text("\n");
    tree.append(root, lead);
    tree.append(root, first);
    tree.append(first, first_text);
    tree.append(root, middle);
    tree.append(root, second);
    tree.append(second, second_text);
    tree.append(root, trail);
    tree.set_root(root);

    let mut styled = styled_of(tree.len());
    styled[root].style.width = Length::Px(400.0);
    styled[first].style.display = Display::Block;
    styled[first].style.height = Length::Px(30.0);
    styled[second].style.display = Display::Block;
    styled[second].style.height = Length::Px(30.0);

    let layout = run(&tree, &styled);
    let root_node = node_of(&layout, root);
    let first_node = node_of(&layout, first);
    let second_node = node_of(&layout, second);

    // 三段纯空白文本节点完全不参与布局：一个盒子都不生成。
    for src in [lead, middle, trail] {
        assert!(
            fragments_of(&layout, src).is_empty(),
            "纯空白文本节点不应生成任何盒子"
        );
    }
    // 块级兄弟之间没有空白行盒：第一个紧贴内容盒顶部，两个块盒首尾相接。
    assert!(close(first_node.y, root_node.content_y));
    assert!(close(second_node.y, first_node.y + first_node.height));
    assert!(close(root_node.height, 60.0));

    // 容器首 / 尾的纯空白同样不生成行盒：`div` 自身高度为 0。
    let mut tree = Tree::new();
    let root = tree.element("div");
    let blank = tree.text("\n  \n");
    tree.append(root, blank);
    tree.set_root(root);
    let layout = run(&tree, &styled_of(tree.len()));
    assert!(fragments_of(&layout, blank).is_empty());
    assert!(close(node_of(&layout, root).height, 0.0));
}

/// 规则二：flex / grid 容器里只含空白的匿名项不渲染（等同 `display: none`）。
///
/// 期望值来源：CSS Flexbox §4 —— 整段连续文本运行只含空白时不渲染成匿名 flex 项。
#[test]
fn whitespace_only_anonymous_flex_and_grid_items_are_not_rendered() {
    for display in [Display::Flex, Display::Grid] {
        let mut tree = Tree::new();
        let root = tree.element("div");
        let lead = tree.text("\n  ");
        let item = tree.element("div");
        let trail = tree.text("\n");
        tree.append(root, lead);
        tree.append(root, item);
        tree.append(root, trail);
        tree.set_root(root);

        let mut styled = styled_of(tree.len());
        styled[root].style.display = display;
        styled[root].style.flex_direction = FlexDirection::Column;
        styled[root].style.width = Length::Px(200.0);
        styled[root].style.height = Length::Px(100.0);
        styled[item].style.height = Length::Px(20.0);

        let layout = run(&tree, &styled);
        let root_node = node_of(&layout, root);
        let item_node = node_of(&layout, item);

        for src in [lead, trail] {
            assert!(
                fragments_of(&layout, src).is_empty(),
                "{display:?} 容器里的纯空白匿名项不应渲染"
            );
        }
        // 空白项不占位：容器只剩一个子项，且它紧贴内容盒顶部。
        assert_eq!(
            root_node.children,
            vec![layout.index[item].expect("子元素应生成布局节点")]
        );
        assert!(close(item_node.y, root_node.content_y));
    }
}

#[test]
fn degenerate_inline_inputs_do_not_panic() {
    // 空文本：不生成任何盒子，容器高度为 0。
    let mut tree = Tree::new();
    let root = tree.element("div");
    let text = tree.text("");
    tree.append(root, text);
    tree.set_root(root);
    let layout = run(&tree, &styled_of(tree.len()));
    assert!(layout.nodes[0].height >= 0.0);
    assert!(fragments_of(&layout, text).iter().all(|node| node.text.is_some()));

    // 超长不可断内容：没有断行机会时整段留在一个行盒里并溢出，不 panic。
    let mut tree = Tree::new();
    let root = tree.element("div");
    let text = tree.text(&"a".repeat(4096));
    tree.append(root, text);
    tree.set_root(root);
    let mut styled = styled_of(tree.len());
    styled[root].style.width = Length::Px(50.0);
    let layout = run(&tree, &styled);
    let fragments = fragments_of(&layout, text);
    assert_eq!(fragments.len(), 1);
    assert!(fragments[0].text.as_ref().unwrap().width() > 50.0);

    // NaN / inf 宽度：退化为 0，不 panic。
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut tree = Tree::new();
        let root = tree.element("div");
        let text = tree.text("abc");
        tree.append(root, text);
        tree.set_root(root);
        let mut styled = styled_of(tree.len());
        styled[root].style.width = Length::Px(bad);
        styled[root].style.height = Length::Px(bad);
        let layout = run(&tree, &styled);
        assert!(layout.nodes[0].width.is_finite());
        assert!(layout.nodes[0].height.is_finite());
    }

    // 循环引用：分类与构建都在深度上限处截断，不 panic 也不爆栈。
    let mut tree = Tree::new();
    let a = tree.element("div");
    let b = tree.element("span");
    tree.append(a, b);
    tree.append(b, a);
    tree.set_root(a);
    let mut styled = styled_of(tree.len());
    styled[a].style.display = Display::Block;
    styled[b].style.display = Display::Inline;
    let layout = run(&tree, &styled);
    assert!(!layout.nodes.is_empty());
}

/// 搭一个 `display: grid` 容器 + `count` 个 20px 高的块级子项并跑布局。
fn grid_layout(
    width: f32,
    columns: Vec<TrackSize>,
    gap: f32,
    count: usize,
) -> (LayoutTree, NodeId, Vec<NodeId>) {
    let mut tree = Tree::new();
    let root = tree.element("div");
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        let item = tree.element("i");
        tree.append(root, item);
        items.push(item);
    }
    tree.set_root(root);

    let mut styled = styled_of(tree.len());
    styled[root].style.display = Display::Grid;
    styled[root].style.width = Length::Px(width);
    styled[root].style.grid_columns = columns;
    styled[root].style.column_gap = Length::Px(gap);
    styled[root].style.row_gap = Length::Px(gap);
    for item in &items {
        styled[*item].style.display = Display::Block;
        styled[*item].style.height = Length::Px(20.0);
    }
    (run(&tree, &styled), root, items)
}

/// 期望值来源：`fixtures/grid-calib.html` + `xtask probe`（Chromium 实测）。
///
/// 覆盖 `repeat(auto-fill | auto-fit, …)`：重复次数按「容器内容宽 + gap」除以
/// 「单次重复占用（含 gap）」向下取整，auto-fit 还会把没有内容的轨道折叠掉。
#[test]
fn grid_auto_repeat_matches_chromium_probe() {
    let minmax = || TrackSize::MinMax(Length::Px(56.0), Length::Fr(1.0));

    // G1：auto-fill → 6 列，每列 60px。
    let (layout, root, items) = grid_layout(
        400.0,
        vec![TrackSize::Repeat(RepeatCount::AutoFill, vec![minmax()])],
        8.0,
        10,
    );
    let root_node = node_of(&layout, root);
    assert!(close(root_node.height, 48.0), "两行 + 行间距 = 48");
    for (i, (item, x)) in items
        .iter()
        .zip([0.0, 68.0, 136.0, 204.0, 272.0, 340.0, 0.0, 68.0, 136.0, 204.0])
        .enumerate()
    {
        let node = node_of(&layout, *item);
        assert!(close(node.width, 60.0), "第 {i} 项宽度 {}", node.width);
        assert!(close(node.x - root_node.content_x, x), "第 {i} 项 x {}", node.x);
    }

    // G2：auto-fit 只有 3 项 → 空轨道折叠，3 列各 128px。
    let (layout, root, items) = grid_layout(
        400.0,
        vec![TrackSize::Repeat(RepeatCount::AutoFit, vec![minmax()])],
        8.0,
        3,
    );
    let root_node = node_of(&layout, root);
    assert!(close(root_node.height, 20.0), "一行 = 20");
    for (i, (item, x)) in items.iter().zip([0.0, 136.0, 272.0]).enumerate() {
        let node = node_of(&layout, *item);
        assert!(close(node.width, 128.0), "第 {i} 项宽度 {}", node.width);
        assert!(close(node.x - root_node.content_x, x), "第 {i} 项 x {}", node.x);
    }

    // G3：定长列 + auto-fill → 1 + 4 列，定长列不参与余量分配。
    let (layout, root, items) = grid_layout(
        400.0,
        vec![
            TrackSize::Length(Length::Px(100.0)),
            TrackSize::Repeat(RepeatCount::AutoFill, vec![minmax()]),
        ],
        8.0,
        10,
    );
    let root_node = node_of(&layout, root);
    for (i, (item, x)) in items
        .iter()
        .zip([0.0, 108.0, 183.0, 258.0, 333.0, 0.0, 108.0, 183.0, 258.0, 333.0])
        .enumerate()
    {
        let node = node_of(&layout, *item);
        let expected = if i % 5 == 0 { 100.0 } else { 67.0 };
        assert!(close(node.width, expected), "第 {i} 项宽度 {}", node.width);
        assert!(close(node.x - root_node.content_x, x), "第 {i} 项 x {}", node.x);
    }

    // G4：gap 0 → 7 列，每列 400/7。
    let (layout, root, items) = grid_layout(
        400.0,
        vec![TrackSize::Repeat(RepeatCount::AutoFill, vec![minmax()])],
        0.0,
        10,
    );
    let root_node = node_of(&layout, root);
    assert!(close(root_node.height, 40.0), "两行 = 40");
    let column = 400.0 / 7.0;
    for (i, item) in items.iter().enumerate() {
        let node = node_of(&layout, *item);
        assert!((node.width - column).abs() < 0.05, "第 {i} 项宽度 {}", node.width);
        let expected = (i % 7) as f32 * column;
        assert!(
            (node.x - root_node.content_x - expected).abs() < 0.05,
            "第 {i} 项 x {}",
            node.x
        );
    }

    // G5：一次重复两条轨道 → 3 次重复 = 6 列。
    let (layout, root, items) = grid_layout(
        400.0,
        vec![TrackSize::Repeat(
            RepeatCount::AutoFill,
            vec![
                TrackSize::Length(Length::Px(40.0)),
                TrackSize::Length(Length::Px(80.0)),
            ],
        )],
        8.0,
        10,
    );
    let root_node = node_of(&layout, root);
    for (i, (item, (x, width))) in items
        .iter()
        .zip([
            (0.0, 40.0),
            (48.0, 80.0),
            (136.0, 40.0),
            (184.0, 80.0),
            (272.0, 40.0),
            (320.0, 80.0),
            (0.0, 40.0),
            (48.0, 80.0),
            (136.0, 40.0),
            (184.0, 80.0),
        ])
        .enumerate()
    {
        let node = node_of(&layout, *item);
        assert!(close(node.width, width), "第 {i} 项宽度 {}", node.width);
        assert!(close(node.x - root_node.content_x, x), "第 {i} 项 x {}", node.x);
    }

    // G6：容器放不下两次重复 → 仍保留一次重复，轨道撑满容器。
    let (layout, root, items) = grid_layout(
        60.0,
        vec![TrackSize::Repeat(RepeatCount::AutoFill, vec![minmax()])],
        8.0,
        2,
    );
    let root_node = node_of(&layout, root);
    assert!(close(root_node.height, 48.0), "两行 + 行间距 = 48");
    for (i, item) in items.iter().enumerate() {
        let node = node_of(&layout, *item);
        assert!(close(node.width, 60.0), "第 {i} 项宽度 {}", node.width);
        assert!(close(node.x, root_node.content_x), "第 {i} 项 x {}", node.x);
    }
}

/// 搭一个 `<select>`（`labels` 个 `<option>`）并跑布局；`selected` 是带 `selected` 属性的下标。
fn select_layout(
    labels: &[&str],
    selected: Option<usize>,
    multiple: bool,
) -> (LayoutTree, NodeId, Vec<NodeId>) {
    let mut tree = Tree::new();
    let root = tree.element("div");
    let select = tree.element("select");
    let mut options = Vec::with_capacity(labels.len());
    for (index, label) in labels.iter().enumerate() {
        let option = tree.element("option");
        let text = tree.text(label);
        tree.append(option, text);
        if selected == Some(index) {
            tree.set_attr(option, "selected", "");
        }
        tree.append(select, option);
        options.push(option);
    }
    if multiple {
        tree.set_attr(select, "multiple", "");
    }
    tree.append(root, select);
    tree.set_root(root);

    let mut styled = styled_of(tree.len());
    styled[select].style.display = Display::InlineBlock;
    styled[select].style.width = Length::Px(200.0);
    styled[select].style.height = Length::Px(38.0);
    styled[select].style.font_size = 14.0;
    (run(&tree, &styled), select, options)
}

/// 闭合 `<select>`（menulist）只生成选中项一个子盒，且标签在内容盒里垂直居中。
#[test]
fn closed_select_renders_only_the_selected_label() {
    // 默认选中第一项
    let (layout, select, options) = select_layout(&["一", "二", "三"], None, false);
    let select_node = node_of(&layout, select);
    assert_eq!(select_node.children.len(), 1, "只应有选中项一个子盒");
    let label = &layout.nodes[select_node.children[0]];
    assert_eq!(label.source, options[0]);
    assert!(
        layout.index[options[1]].is_none() && layout.index[options[2]].is_none(),
        "未选中的 option 不生成盒子"
    );
    // 标签在内容盒里垂直居中
    let top = label.y - select_node.content_y;
    let bottom = select_node.content_y + select_node.content_height - (label.y + label.height);
    assert!(close(top, bottom), "上间距 {top} / 下间距 {bottom}");
    assert!(close(label.x, select_node.content_x), "标签贴内容盒左边");

    // 显式 `selected` 优先
    let (layout, select, options) = select_layout(&["一", "二", "三"], Some(1), false);
    let select_node = node_of(&layout, select);
    let label = &layout.nodes[select_node.children[0]];
    assert_eq!(label.source, options[1]);
    assert!(layout.index[options[0]].is_none(), "第一项不生成盒子");
}

/// 展开的 `<select>`（`multiple`）保留全部 `<option>` 盒子。
#[test]
fn open_select_keeps_every_option_box() {
    let (layout, select, options) = select_layout(&["一", "二", "三"], None, true);
    let select_node = node_of(&layout, select);
    assert_eq!(select_node.children.len(), 3, "多选列表保留全部选项");
    for option in &options {
        assert!(layout.index[*option].is_some(), "option 应有布局盒");
    }
    // 展开的列表不做垂直居中：第一个选项贴内容盒顶部
    let first = &layout.nodes[select_node.children[0]];
    assert!(close(first.y, select_node.content_y), "首项 y {}", first.y);
}
