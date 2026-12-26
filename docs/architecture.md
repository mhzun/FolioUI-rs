# 架构

## 1. 数据流

```text
HTML 文本            folio-widgets 构造器（返回 Element，落到 Tree）
   │                        │
   └── folio_html::parse ───┴──► folio_style::Tree（节点树，NodeId 是 usize 下标）
                                      │
   folio_css::parse_stylesheet(css) ──┤
   folio_tokens::tokens()（CSS 变量）─┤
                                      ▼
                          StyleEngine::compute(tree, &Environment)
                                      │  Vec<StyledNode>，下标 == NodeId
                                      ▼
                          folio_anim::Animator::tick(&mut styled, now)   ← 原地写回插值
                                      ▼
                          folio_layout::LayoutEngine::layout(tree, styled, &LayoutOptions, &mut TextEngine)
                                      │  LayoutTree（视口绝对坐标，不含滚动偏移）
                                      ▼
                          folio_paint::Painter::paint_with_scroll(canvas, ..., scroll_of)
                                      │
                                      ▼
                                  skia_safe::Canvas
```

交互回环由 `folio_input::Session` 提供：`apply(tree, styled, layout, event) -> Effects`，
`Effects` 告诉宿主该重算什么。

## 2. 依赖方向（无环）

```text
folio-values   ← 叶子：颜色/长度/阴影/渐变/变换/缓动的解析与插值，只依赖自身
folio-css      ← folio-values（值保持 token 形态，替换 var() 后才解析）
folio-html     ← 无（只做树形状对齐 Chromium）
folio-tokens   ← folio-css（内嵌 reference/folio.css + 令牌表 + 品牌算法）
folio-text     ← folio-values（SkParagraph 封装 + LRU 缓存）
folio-style    ← folio-css + folio-tokens + folio-values（选择器匹配、层叠、继承、计算样式）
folio-layout   ← folio-style + folio-text + folio-values（taffy 桥接 + IFC 排版）
folio-paint    ← folio-style + folio-layout + folio-values（Skia 绘制）
folio-anim     ← folio-css + folio-tokens + folio-style（transition / keyframes 写回）
folio-input    ← folio-style + folio-layout + folio-text + folio-values（命中、焦点、滚动、编辑）
folio-widgets  ← folio-style（只产出 Tree，不含样式/布局/绘制）
folio-print    ← folio-style + folio-layout + folio-paint + folio-text（@media print 分页）
folio-a11y     ← folio-style + folio-layout + folio-input（UIA provider）
folio-regress  ← 无（dev-only：PNG 编解码、离屏绘制、像素 diff）
```

分层原则：**下层不知道上层**。`folio-style` 不知道布局，`folio-layout` 不知道绘制，
`folio-widgets` 连计算样式都不碰。唯一跨层共享的是 `folio-values` 的类型。

## 3. 关键不变量

| 不变量 | 由谁保证 |
|---|---|
| `styled.len() == tree.len()`，且 `styled[node_id]` 就是该节点的计算样式 | `StyleEngine::compute` |
| `LayoutTree::index[NodeId] -> Option<LayoutId>`，只登记**元素**自身（文本节点、伪元素不在其中） | `folio-layout` |
| 布局坐标是视口绝对坐标，**不含滚动偏移**；滚动内容尺寸由 `scroll_width`/`scroll_height` 给出 | `folio-layout` |
| 布局保持分数精度（关闭 taffy 取整），绘制期才吸附设备像素 | `folio-layout` + `folio-paint` |
| 滚动条不占位（`scrollbar_width = 0`），覆盖式绘制 | `folio-paint::scrollbar` |
| `reference/` 快照与原仓库逐字节一致 | `xtask drift-check` |
| `folio-widgets` 产出的 class 与原版 HTML 完全一致 | `folio-widgets/tests/drift.rs` |

## 4. 几个设计取舍

### 值保持 token 形态（folio-css）

CSS 解析层只把值切成 token，**不解析成具体类型**。原因是 `var(--x)` 的类型在替换前未知，
而且规范要求「含 `var()` 的简写必须在替换之后才能展开」。所以 `var()` 替换与简写展开都放在
`folio-style`，之后才调 `folio-values` 的解析函数 —— 同一个值只有一份解析实现。

### 布局坐标不含滚动（folio-layout）

布局层不知道当前滚动到哪。好处是滚动时**不需要重排**，只需要绘制层平移；
坏处是命中测试与无障碍 rect 要自己叠加祖先的滚动偏移（`folio_input::hit` / `folio_a11y::tree` 都这么做）。
`position: sticky` 的偏移同理，由 `folio_layout::sticky_offsets` 按当前滚动量给出，绘制与命中时叠加。

### 动画原地写回（folio-anim）

`Animator::tick(&mut styled, now)` 直接把插值结果写回调用方持有的 `Vec<StyledNode>`，
布局和绘制阶段完全不需要改。代价是宿主必须记住「样式变了要不要重排」（`layout_dirty()`）——
只有少数属性（如 `grid-template-rows` 折叠）会影响布局。

### 文本排版两层（folio-text）

CSS 语义（字体栈、字重、行高、对齐）→ `TextStyleSpec` → SkParagraph 样式。
行高用 `set_height` + `set_half_leading(true)` 交给 SkParagraph 算，读回 `LineMetrics` 后**自己堆叠行盒**，
并对第一行基线做整像素取整 —— 这是与 Chromium 行盒对齐的关键细节，详见 `crates/folio-text/src/engine.rs` 顶部注释。

### HTML 只做树形状（folio-html）

目标不是完整 HTML5，而是**树形状与 Chromium 一致**：子节点顺序、隐式闭合标签、
`html`/`head`/`body` 三件套都要对。明确不实现：foster parenting、格式化元素重建、
采纳代理算法、隐式 `tbody`、`<template>`/`<noscript>` 特殊处理。
空白折叠与行内格式化属于布局层，文本节点内容原样保留。

## 5. 性能与内存

| 手段 | 位置 |
|---|---|
| `TextEngine` / `LayoutEngine` / `Painter` / `Session` 全部可跨帧复用，内部持有 scratch 与 LRU | 各 crate |
| 文本排版结果按（文本、样式、宽度、对齐、最大行数）做 LRU，命中不重建 Paragraph | `folio-text` |
| taffy 树复用（`LayoutEngine::scratch`），避免每帧重建 | `folio-layout` |
| 虚拟列表只渲染可见条目（`VirtualList` + `ListAdapter`） | `folio-widgets::vlist` |
| 动画空闲时 `needs_frame == false`，宿主可停渲染循环 | `folio-anim` |
| 样式只在树变了时重算（`effects.restyle`） | `folio-input` |

`cargo run --release -p folio-bench` 测 10 万条虚拟列表的帧时间与内存占用。
