# 宿主接入

库本身只负责「HTML/CSS → 位图」，窗口、事件循环、系统对话框、无障碍这些宿主能力由你的程序提供。
本文给出每一块的接线方式。

---

## 1. 一帧的完整循环

```text
winit 事件 ──► folio_input::Session::apply(tree, styled, layout, event) ──► Effects
                     │                                                        │
                     │  Session 内部改 tree（hover/active/focus/checked/value）│
                     ▼                                                        ▼
        effects.restyle  ──► engine.compute(tree, &env) ──► styled
        effects.relayout ──► layout_engine.layout(...)   ──► layout
        每帧             ──► animator.tick(&mut styled, now) ──► needs_frame
                     │
                     └──► painter.paint_with_scroll(canvas, ..., scroll_of)
```

关键点：**只有 `effects.restyle` / `effects.relayout` 为真时才重算**，
否则直接复用上一帧的 `styled` / `layout`。`effects.repaint` 几乎总是真。

---

## 2. 窗口与 Skia 后端

`apps/folio-smoke` 是最小的 D3D12 窗口示例（`cargo run -p folio-smoke -- d3d 60`），
可以直接抄它的初始化：`winit 0.30` + `raw-window-handle 0.6` + `skia-safe` 的 Ganesh/D3D 后端。

坐标口径：

| 层 | 坐标 |
|---|---|
| 布局 | 视口绝对坐标（CSS 像素），不含滚动偏移 |
| 绘制 | 画布坐标 = 视口坐标；`PaintOptions::device_scale_factor` 传设备像素比 |
| 无障碍 rect | 视口坐标 + 窗口客户区左上角的屏幕偏移 |

---

## 3. 事件映射

`InputEvent` 的变体：

```text
PointerMove { x, y }
PointerDown { x, y, button, modifiers }
PointerUp   { x, y, button }
PointerLeave
Wheel { x, y, dx, dy }
KeyDown { key, modifiers, repeat }
KeyUp { key, modifiers }
Text(text)                       // 已提交的字符输入
CompositionStart                 // IME 开始
CompositionUpdate { text, cursor }
CompositionEnd { text }
Copy / Cut / Paste(text)
FocusIn / FocusOut
```

`Key`：`Enter` `Tab` `Escape` `Backspace` `Delete` `ArrowLeft/Right/Up/Down` `Home` `End` `PageUp` `PageDown`。
`PointerButton`：`Primary` `Secondary` `Middle`。

IME 必须走 `Composition*` 三个事件（中文输入），否则候选词阶段会被当成正式输入。

---

## 4. Effects 处理

```rust
match effects.clipboard {
    Some(text) => { /* 写系统剪贴板；可用 folio_input::MemoryClipboard 做无宿主实现 */ }
    None => {}
}
if let Some(node) = effects.activated {
    match node_kind(&tree, node) { /* 按 tag / class 决定做什么 */ }
}
if let Some(node) = effects.color_picker {
    // 见第 8 节
}
```

`activated` 覆盖 `button` / `a[href]` / `summary` / `div.f-btn` 等；`checkbox` / `radio` 的值切换
已经在 `Session` 内部完成（`checked` 属性已写回 `tree`），宿主只需要触发样式重算。

---

## 5. 滚动

```rust
let scrolls = session.scrolls();
let (offset_x, offset_y) = scrolls.offset_of(node_id);   // 绘制与命中都用它
```

滚动条是**覆盖式**绘制（不占布局空间）：把 `session.hover_scrollbar()` 塞进 `ScrollbarPaint`，
命中用 `folio_input::scrollbar_at`。

程序化滚动：

```rust
scrolls.scroll_to(&layout, node, x, y);   // 绝对
scrolls.scroll_by(&layout, node, dx, dy); // 相对
scrolls.clamp(&layout, node);             // 布局变了以后钳制
scrolls.find_scrollable(&styled, &layout, node); // 向上找最近的滚动容器
```

**布局变了要 `clamp`**，否则容器变小后偏移会超出范围。

---

## 6. 打印

```rust
use folio_print::{PrintOptions, render, encode_png};

let options = PrintOptions {
    paper_width: 794.0,   // A4 @ 96dpi
    paper_height: 1123.0,
    margin: 48.0,
    device_scale_factor: 2.0,   // 打印通常要 2x 以上
    ..PrintOptions::default()
};
let document = render(&tree, &engine, &options)?;
for (i, page) in document.pages.iter().enumerate() {
    std::fs::write(format!("page-{i}.png"), encode_png(page)?)?;
}
```

行为：样式按 `print: true` 计算（原版 `@media print` 规则生效：隐藏 `.f-dragbar` / `.f-footer` /
`.f-toast-wrap`，`.f-body` 放开溢出，`.f-card` 去阴影改 1px 细边框）；不跑动画；
不画覆盖式滚动条；按纸张版心高度分页，每页单独光栅。

要接到系统打印对话框：把每页 PNG 交给 `Win32::Graphics::Printing` 或 `PrintDocument`，
库这边只负责产出位图。

---

## 7. 无障碍（UIA）

### 建 provider

```rust
use folio_a11y::{A11yInput, build, root_provider, A11yActions, NoActions};
use std::sync::Arc;

let snapshot = Arc::new(build(&A11yInput {
    tree: &tree,
    styled: &styled,
    layout: &layout,
    scrolls: session.scrolls(),
    focus: session.focus(),
    viewport: (env.viewport_width, env.viewport_height),
}));
let root = root_provider(Arc::clone(&snapshot), Arc::new(NoActions), hwnd as isize, (origin_x, origin_y));
```

`origin` 是窗口客户区左上角的**屏幕坐标**（`ClientToScreen` 取），`BoundingRectangle` 会加上它。

### WM_GETOBJECT

```rust
// 窗口过程里
WM_GETOBJECT => {
    if let Some(result) = folio_a11y::handle_wm_getobject(hwnd.0 as isize, wparam.0, lparam.0, &root) {
        return LRESULT(result);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
```

### 宿主响应 UIA 动作

实现 `A11yActions`（`invoke` / `set_value` / `toggle` / `set_range_value` / `set_expanded` /
`scroll` / `set_scroll_percent` / `select` / `add_to_selection` / `remove_from_selection` / `set_focus`），
默认全空实现，按需覆盖。典型做法：把 `node: NodeId` 映射回你的业务动作。

### 状态变化通知

```rust
let changes = folio_a11y::diff(&old_snapshot, &new_snapshot);
for change in changes { /* 按类型决定 UiaRaise* 还是重建 provider */ }
```

`A11yChange`：`Added` / `Removed` / `Name` / `Value` / `Enabled` / `Checked` / `Selected` /
`Expanded` / `Focus`。结构变化用 `raise_structure_changed`，属性变化用 `raise_property_changed`。

### 三个必须知道的坑

1. **实现侧返回空接口指针时，Rust 调用方看到的是 `Err(Error::empty())`**（windows-rs 的
   `Type::from_abi` 把 null 翻译成空错误）。写测试断言「返回 null」时要按 `error.code().0 == 0` 判。
2. **空接口指针不能被 drop**：`IUnknown` 的 Drop 会对空 vtable 调 `Release`。测试里拿到值先
   `as_raw().is_null()` 判断，为空就 `std::mem::forget`。
3. **用 `#[implement]` 的 crate 必须直接依赖 `windows-core`**（生成代码走 `::windows_core::` 绝对路径）。

---

## 8. 取色器（`input[type=color]`）

```rust
if let Some(node) = effects.color_picker {
    let initial = folio_input::current_color(&tree, node);
    if let Some(color) = folio_input::pick_color(hwnd as isize, initial) {
        // hwnd = 0 表示无宿主窗口（对话框无父窗口）
        if folio_input::apply_color(&mut tree, node, color) {
            // 值变了：restyle；若要联动品牌色，用 folio_tokens::brand::normalize_brand + ThemeController::set_brand
        }
    }
}
```

原版 JS 的行为是 `input` 事件 → `Folio.brand.set(value, {name:'custom', aa, remember:false})`
→ 回写 `brandColor.value = result.color`。要对齐就把 `apply_color` 之后接
`folio_tokens::brand::normalize_brand` 与 `ThemeController::set_brand`。

`pick_color` 是 `ChooseColorW` 封装（`CC_RGBINIT | CC_FULLOPEN | CC_ANYCOLOR`），
纯函数 `parse_hex` / `format_hex` / `color_to_colorref` / `colorref_to_color` 可脱离窗口单测。

---

## 9. 主题与偏好持久化

```rust
let prefs = theme.export();          // folio_tokens::Preferences
// 存到你的配置存储（JSON / 注册表 / 文件）
theme.import(&mut tree, root, &prefs);
```

`Preferences` 覆盖主题（light/dark）、密度（默认/compact）、品牌色（单色或明暗成对）。

---

## 10. 性能清单

| 项 | 做法 |
|---|---|
| 引擎复用 | `TextEngine` / `LayoutEngine` / `Painter` / `Session` / `Animator` 全部跨帧持有，不要每帧 `new` |
| 渲染循环 | `animator.tick` 返回 `false` 且没有交互时可以停帧（脏标记驱动） |
| 长列表 | 用 `VirtualList`，只挂载可见条目 |
| 重算范围 | 严格按 `Effects` 的 `restyle` / `relayout` 分支走 |
| 发布构建 | workspace 已配 `lto = "thin"`、`codegen-units = 1`、`panic = "abort"` |
| 内存基准 | `cargo run --release -p folio-bench` |
