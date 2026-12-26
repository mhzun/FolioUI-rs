# Crate API 速查

每个 crate 的模块级文档（含设计说明与 doctest）比这里详细得多，用 rustdoc 看：

```powershell
cargo doc --workspace --no-deps --open     # 产物在 target\doc\<crate>\index.html
```

依赖方向见 [architecture.md](architecture.md)。

---

## folio-values

**值类型叶子，无依赖。** 颜色 / 长度 / 阴影 / 渐变 / 变换 / 缓动的解析与插值只有一份实现在这里。

| 项 | 说明 |
|---|---|
| `parse_color` / `parse_color_from` / `Color` / `ColorValue` | 颜色解析（含 `color-mix` / 相对色按需退化） |
| `parse_length` / `Length` / `LengthExpr` / `LengthCtx` | 长度与 `calc()` 求值（`LengthCtx` 提供百分比基准） |
| `parse_shadow` / `parse_shadow_list` / `Shadow` / `lerp_shadows` | 阴影解析与插值 |
| `parse_gradient` / `Gradient` / `GradientLine` / `ColorStop` | 渐变 |
| `parse_transform` / `Transform` / `TransformFn` / `Affine` | 变换与矩阵 |
| `parse_easing` / `Easing` | 缓动（含 `cubic-bezier`） |
| `Scanner` / `split_top_level` | 顶层切分（不被括号 / 引号内的逗号骗到） |

---

## folio-css

**CSS 子集的词法 / 语法 / 值解析。值保持 token 形态**，由上层在 `var()` 替换与简写展开后再解析。

| 项 | 说明 |
|---|---|
| `parse_stylesheet` → `(Stylesheet, Vec<ParseError>)` | 样式表解析（@规则、媒体查询、keyframes） |
| `parse_declaration_list` / `Declaration` | 声明块解析 |
| `tokenize` / `Token` / `Spanned` | 词法 |
| `parse_media_list` / `MediaQuery` | 媒体查询（含 `print`） |
| `KeyframeTable` / `KeyframeBlock` / `KeyframeSelector` | 关键帧表 |
| 选择器模块 | 选择器解析与匹配（`&` / `Selector` / `Specificity`） |
| `expand` / `is_shorthand` / `longhands` | 简写展开 |
| `function_inner` / `split_commas` / `to_text` | 小工具 |

---

## folio-html

**开发期 HTML 子集解析器**：目标不是完整 HTML5，而是树形状与 Chromium 一致。

| 项 | 说明 |
|---|---|
| `parse(&str) -> Tree` | 解析成 `folio_style::Tree`；片段也会补出 `html > head + body` |

覆盖：空元素、原始文本 / RCDATA、三种引号写法、注释 / DOCTYPE / CDATA 跳过、
具名实体子集 + 全部数字实体、`p`/`li`/`dt`/`dd`/`option`/`optgroup` 与表格的隐式闭合、
未知结束标签直接忽略。
不实现：foster parenting、格式化元素重建、采纳代理算法、隐式 `tbody`、`<template>`/`<noscript>`。

---

## folio-tokens

**内嵌令牌与品牌算法。**

| 项 | 说明 |
|---|---|
| `FOLIO_CSS` | `include_str!("reference/folio.css")`，编译期内嵌 |
| `tokens()` → `&'static TokenTable` | `:root` 令牌表（`TokenScope` 支持按作用域取值） |
| `sheet()` → `&'static Stylesheet` | 已解析的 `folio.css`（静态，零成本复用） |
| `keyframes()` → `&'static KeyframeTable` | 动画关键帧表 |
| `THEME_LIGHT` / `THEME_DARK` / `DENSITY_COMPACT` / `THEME_KEY` / `DENSITY_KEY` / `BRAND_KEY` | 常量 |
| `Preferences` | 主题 / 密度 / 品牌色的持久化结构 |
| `brand` 模块 | `BrandInput::{Single,Pair}`、`normalize_brand`、`apply_brand(entry, dark)`、`brand_info` / `brand_export` / `brand_css` / `brand_inspect`、`parse_rgb` / `rgb_to_hex` / `shade` / `tint` / `contrast` / `auto_ink` / `derive_pair` |

---

## folio-text

**SkParagraph 封装**：度量、绘制、LRU 缓存。

| 项 | 说明 |
|---|---|
| `TextEngine::new()` | 跨帧复用；`clear_cache()` / `cache_len()` |
| `TextEngine::layout(text, &TextStyleSpec, max_width, align, max_lines) -> TextLayout` | 换行排版；`max_width = None` 不换行 |
| `TextEngine::layout_nowrap(text, spec, box_width, align, max_lines)` | `nowrap` / `pre`；`box_width` 只作对齐盒宽与省略号上限 |
| `TextEngine::font_box(&mut TextStyleSpec) -> Option<(f32, f32)>` | 字体度量盒 |
| `TextStyleSpec` / `parse_font_stack` / `LineHeight` / `TextAlign` | 样式规格 |
| `TextLayout` / `TextLine` | 行盒与基线 |

行盒口径：行高交给 SkParagraph 算，读回 `LineMetrics::ascent/descent` 后自行堆叠，
第一行基线做整像素取整。缺字走「默认字体 → 系统回退」，**不往字体栈里塞 CJK 兜底族**
（否则表单控件的中文会落到微软雅黑，行盒比浏览器矮 1px）。

---

## folio-style

**选择器匹配 + 层叠 + 继承 + 计算样式。**

| 项 | 说明 |
|---|---|
| `Tree` | 节点树：`element` / `text` / `append` / `insert_at` / `remove_child` / `set_root` / `class` / `classes` / `set_attr` / `remove_attr` / `set_style` / `set_inline_property` / `attr` / `has_class` / `parent` / `children` / `element_children` / `walk` / `node` / `node_mut` |
| `Node` / `NodeId` / `NodeKind` / `State` | `Node` 带 `tag` / `classes` / `attrs` / `text` / `inline_style` / `state`（hover / active / focus / focus_visible / disabled / checked） |
| `StyleEngine::new(tokens, &[&Stylesheet])` | 自定义令牌与样式表 |
| `StyleEngine::folio() -> StyleEngine<'static>` | 内嵌 `folio.css` + 令牌，最常用 |
| `StyleEngine::compute(&tree, &Environment) -> Vec<StyledNode>` | 下标即 `NodeId` |
| `Environment` | `viewport_width` / `viewport_height` / `prefers_reduced_motion` / `print` / `root_font_size` |
| `StyledNode` | `style` + `before` / `after`（伪元素）+ `placeholder`（`::placeholder`）+ 取色器 swatch 相关 |
| `ComputedStyle` | `display` / `overflow_x` / `overflow_y` / `position` / `visibility` / `pointer_events` / `box_shadow` / 盒模型等 |
| `form` 模块 | `is_color_input` / `placeholder_text` 等表单语义 |
| `ua` / `index` / `matcher` | UA 样式表、id 索引、选择器匹配 |

---

## folio-layout

**taffy 桥接 + IFC 排版 + 绝对坐标。**

| 项 | 说明 |
|---|---|
| `LayoutEngine::new()` | 复用；内部持有 taffy scratch |
| `LayoutEngine::layout(&tree, &styled, &LayoutOptions, &mut TextEngine) -> LayoutTree` | `styled` 缺项退化为默认样式，不 panic |
| `LayoutOptions` | `viewport_width` / `viewport_height` / `device_scale` |
| `LayoutTree` | `nodes` + `root` + `index`（`Vec<Option<LayoutId>>`，只登记元素） |
| `LayoutNode` | `kind` / `source` / `parent` / `children` / `x` / `y` / `width` / `height` / `content_*` / `padding` / `border` / `scroll_width` / `scroll_height` / `text` / `text_x` / `text_y` / `baseline`；`padding_rect()` / `client_size()` / `scroll_range()` |
| `LayoutKind` | `Element` / `Text` / `Before` / `After` / `Placeholder` / `SwatchWrapper` / `Swatch` |
| `sticky_offsets(layout, styled, scroll_of)` | sticky 吸顶偏移（绘制与命中时叠加） |
| `style_of(&LayoutNode, &styled) -> &ComputedStyle` | 按盒类型取对应（伪）元素样式 |
| `used_border_width` | 设备像素取整后的边框宽 |
| `scrollbar` 模块 | 滚动条几何 |

已知不做：块级外边距折叠（用 taffy 的规则）、`float`、`display: table*`（按 block 处理）。

---

## folio-paint

**Skia 绘制。**

| 项 | 说明 |
|---|---|
| `Painter::new()` / `paint(canvas, tree, styled, layout, &PaintOptions)` | 视口坐标即画布坐标 |
| `Painter::paint_with_scroll(..., scroll_of: &dyn Fn(usize) -> (f32, f32))` | 带滚动偏移：容器自身背景/边框/阴影/滚动条不动，内容平移 |
| `PaintOptions` | `device_scale_factor` / `debug_boxes` / `scrollbars: Option<ScrollbarPaint>` |
| `ScrollbarPaint` | `hover_thumb` / `fallback_thumb` / `hovered` |
| `resolve_color(&ColorValue, current) -> Color` | `currentColor` 解析 |

绘制顺序：背景 → 边框 → 阴影 → 内容（含 `::before`/`::after`）→ 文本 → `<svg>`（按源树渲染图标内容并跳过子树）→ 覆盖式滚动条。

---

## folio-anim

**transition / animation 值写回。**

| 项 | 说明 |
|---|---|
| `Animator::new(keyframes, tokens)` / `set_environment(env)` | |
| `Animator::sync(&tree, &styled, now_ms)` | 树或样式变了：登记待播放的过渡 |
| `Animator::tick(&mut styled, now_ms) -> bool` | 原地写回插值；返回是否还需要下一帧 |
| `Animator::layout_dirty()` | 是否有影响布局的动画（如 `grid-template-rows` 折叠），需要重排 |
| `Animator::start_transition` / `reset` / `is_active` / `slot_count` | 手动控制与诊断 |
| `ScriptedTransition` / `Slot` | 脚本化过渡（测试用） |
| `Clock` / `SystemClock` / `FrozenClock` | 时钟；`FrozenClock::at(ms)` 做确定性测试 |
| `expand_property` / `interpolate` / `write_value` / `AnimProp` / `AnimValue` | 属性展开与插值 |

---

## folio-input

**命中、焦点、滚动、编辑、控件激活。**

| 项 | 说明 |
|---|---|
| `Session::new()` / `apply(&mut tree, &styled, &layout, event) -> Effects` | 事件 → 状态变化 |
| `Session::set_focus(tree, Option<NodeId>)` | 脚本化设焦点 |
| `Session` 只读访问器 | `scrolls()` / `focus()` / `hover()` / `editing()` / `editing_node()` / `hover_scrollbar()` / `is_keyboard_modality()` |
| `Effects` | `restyle` / `relayout` / `repaint` / `clipboard` / `activated` / `color_picker` |
| `InputEvent` / `Key` / `Modifiers` / `PointerButton` | 指针、滚轮、键盘、文本、IME、剪贴板事件 |
| `hit_test` / `hit_chain` / `find_in_chain` | 命中测试（含滚动偏移与裁剪） |
| `is_focusable` / `is_tabbable` / `next_focus` / `tab_order` | 可聚焦判定与 Tab 顺序 |
| `ScrollState` | `offset_of(node)` / `set` / 滚轮与边界钳制 |
| `scrollbar_at` | 滚动条命中 |
| `TextEditing` / `Composition` | 光标、选区、IME 组合 |
| `Clipboard` / `MemoryClipboard` / `copy` | 剪贴板接口 |
| `colorpicker` | `Rgb` / `parse_hex` / `format_hex` / `current_color` / `apply_color` / `color_to_colorref` / `colorref_to_color` / `pick_color`（Windows） |
| `is_editable` / `editable_text` / `set_editable_text` | 可编辑判定与文本读写 |
| `init_tabs` / `init_collapse` | 标签页与折叠分区的初始状态 |

`Effects` 加字段时必须同步改 `session.rs` 里的 `merge()`（唯一的全字段字面量）。

---

## folio-widgets

**组件构造器：只产出 `Tree`。** 约定：变体一律用枚举参数（每个枚举有 `ALL` 常量供遍历与防漂移测试），
class 顺序照抄 demo。清单见 [widgets.md](widgets.md)。

| 项 | 说明 |
|---|---|
| `Element` / `mount` | 链式 `.child()` / `.text()` / `.attr()`，`Element::build` 挂到父节点，`mount` 作为根 |
| `ThemeController` | `set_theme` / `toggle` / `set_density` / `set_brand` / `reset_brand` / `tick` / `apply` / `export` / `import` |
| `VirtualList` / `ListAdapter` / `ListOptions` / `Update` | 虚拟列表：`set_viewport` / `update` / `finish_flip` / `anchor_scroll_top` / `content_height` |
| `format` | `ago` / `bytes` / `money` / `price` / `to_fixed` / `ctx` |

---

## folio-print

**`@media print` 渲染路径。**

| 项 | 说明 |
|---|---|
| `PrintOptions` | `paper_width` / `paper_height` / `margin` / `device_scale_factor`；默认 A4 @ 96dpi（794×1123） |
| `print_environment(&PrintOptions) -> Environment` | 视口 = 版心，`print: true` |
| `print_styles(&tree, &engine, &options)` | 按打印环境算样式 |
| `content_height(&LayoutTree) -> f32` | 文档内容高度 |
| `page_offsets(content_height, &options) -> Vec<f32>` | 每页内容顶边偏移 |
| `render_pages(tree, styled, layout, &options) -> Vec<Page>` | 逐页光栅（裁版心 + 按页偏移平移） |
| `render(tree, &engine, &options) -> PrintDocument` | 一站式：样式 → 布局 → 分页 |
| `Page` / `encode_png` / `PrintError` | 位图与 PNG 编码（不依赖 dev-only 的 folio-regress） |

---

## folio-a11y

**UIA 无障碍。**

| 项 | 说明 |
|---|---|
| `role_of(&tree, id) -> Option<Role>` | `role` 属性 → 标签 → FolioUI 组件类 → 兜底；`Role::control_type()` 给 UIA 控件类型 id |
| `build(&A11yInput) -> A11yTree` | 输入：`tree` / `styled` / `layout` / `scrolls` / `focus` / `viewport` |
| `A11yNode` | `role` / `name` / `help` / `automation_id` / `rect` / `enabled` / `offscreen` / `focusable` / `focused` / `checked` / `selected` / `expanded` / `value` / `read_only` / `range` / `scroll` / `patterns` |
| `A11yTree` | `node_of_source` / `focused_index` / `focused_source` / `runtime_id` / `deepest_at` |
| `diff(&old, &new) -> Vec<A11yChange>` | 新增 / 移除 / 名称 / 值 / 使能 / 勾选 / 选中 / 展开 / 焦点变化 |
| `root_provider` / `node_provider` / `source_provider` | 建 `IRawElementProviderSimple` / `Fragment` |
| `handle_wm_getobject(hwnd, wparam, lparam, &root) -> Option<isize>` | `WM_GETOBJECT` 接入 |
| `raise_event` / `raise_property_changed` / `raise_structure_changed` | `UiaRaise*` 封装 |
| `A11yActions` / `NoActions` / `ScrollStep` | 宿主对 UIA 动作的响应（invoke / value / toggle / range / expand / scroll / select / focus） |

名称优先级：`aria-label` → `aria-labelledby` → `<label for>` / 祖先 `<label>` → 内容 → `title` / `alt` / `placeholder` → `value`。
`aria-hidden` 对整棵子树生效。

---

## folio-regress（dev-only）

PNG 编解码、CPU 光栅离屏绘制、像素 diff、文本掩码、并排对比。
位图统一 RGBA8888 非预乘，`pixels.len() == width * height * 4`。

`Image` / `render_rgba` / `encode_png` / `decode_png` / `diff_rgba` / `text_mask` / `side_by_side` / `DiffOptions`。

---

## apps 与 xtask

| 程序 | 命令 |
|---|---|
| `folio-smoke` | `raster [out.png]`（CPU 离屏 + 中文排版）、`d3d [frames]`（D3D12 窗口，指定帧数后自动退出） |
| `folio-slice` | `render [out.png]`、`compare [baseline.png]` |
| `folio-demo` | `render` / `compare` / `probe` / `dump` / `stats` / `lines` / `anim` / `interact` / `layout-check` / `themes`；`--p7 <sub>` 走 P7 场景 |
| `folio-bench` | `cargo run --release -p folio-bench [条数] [帧数]`（默认 10 万条 600 帧） |
| `xtask` | `drift-check [--source <原仓库>]`、`baseline <fixture.html>`、`probe <fixture.html>`（Edge headless 抓浏览器基线与几何探针） |
