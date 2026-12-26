# 上手

## 1. 环境

只需要 Rust stable（`rust-toolchain.toml` 已锁 channel）与 Windows x86_64。
Skia 走**预编译二进制**，不需要本机装 Skia：

```text
https://github.com/rust-skia/skia-binaries/releases/download/0.158.0/skia-binaries-92f4495fa0fd94959e3b-x86_64-pc-windows-msvc-d3d-ganesh-jpegd-jpege-pdf-textlayout.tar.gz
sha256 = DFF22A95E2B182B425B99257DB7F4F1655656E1BA4128D09B30C4E2C903F8607
```

首次 `cargo build` 会自动下载并缓存。

> **不要动 `skia-safe` 的 feature 组合**。workspace 里锁死为
> `features = ["d3d", "textlayout"]`；一旦开启 `svg` / `gl` / `vulkan` / `webp` / `skottie`，
> cargo 会退回源码构建（几十分钟起步，且很容易失败）。见 [faq.md](faq.md)。

验证环境：

```powershell
cargo run -p folio-smoke -- raster out.png   # CPU 离屏光栅 + 中文排版
cargo run -p folio-smoke -- d3d 60           # D3D12 窗口，60 帧后自动退出
```

## 2. 依赖配置

把 workspace 依赖抄进你的 `Cargo.toml`（版本必须一致，否则 Skia 的 `windows` 类型对不上）：

```toml
[dependencies]
folio-style  = { path = r"G:\Project\00-shared\FolioUI-rs\crates\folio-style" }
folio-layout = { path = r"G:\Project\00-shared\FolioUI-rs\crates\folio-layout" }
folio-paint  = { path = r"G:\Project\00-shared\FolioUI-rs\crates\folio-paint" }
folio-text   = { path = r"G:\Project\00-shared\FolioUI-rs\crates\folio-text" }
folio-tokens = { path = r"G:\Project\00-shared\FolioUI-rs\crates\folio-tokens" }
# 可选
folio-html    = { path = r"G:\Project\00-shared\FolioUI-rs\crates\folio-html" }    # 需要吃 HTML 时
folio-widgets = { path = r"G:\Project\00-shared\FolioUI-rs\crates\folio-widgets" } # 需要组件构造器时
folio-anim    = { path = r"G:\Project\00-shared\FolioUI-rs\crates\folio-anim" }    # 需要过渡/关键帧时
folio-input   = { path = r"G:\Project\00-shared\FolioUI-rs\crates\folio-input" }   # 需要交互时
skia-safe = { version = "=0.158.0", features = ["d3d", "textlayout"] }
```

## 3. 一帧渲染（最小完整代码）

```rust
use folio_layout::{LayoutEngine, LayoutOptions};
use folio_paint::{PaintOptions, Painter};
use folio_style::{Environment, StyleEngine};
use folio_text::TextEngine;

// ① 建节点树：folio_html::parse 吃 HTML，或者用 folio_widgets 直接搭
let tree = folio_html::parse(
    r#"<div class="f-card f-card--hover"><div class="f-card__title">第一条记录</div></div>"#,
);

// ② 算样式：StyleEngine::folio() 自带内嵌令牌与 reference/folio.css
let env = Environment {
    viewport_width: 1440.0,
    viewport_height: 1000.0,
    ..Environment::default()
};
let engine = StyleEngine::folio();
let styled = engine.compute(&tree, &env);

// ③ 布局：TextEngine 与 LayoutEngine 都可跨帧复用（内部有缓存）
let mut text = TextEngine::new();
let mut layout_engine = LayoutEngine::new();
let layout = layout_engine.layout(
    &tree,
    &styled,
    &LayoutOptions {
        viewport_width: env.viewport_width,
        viewport_height: env.viewport_height,
        device_scale: 1.0,
    },
    &mut text,
);

// ④ 绘制：canvas 坐标系 = 视口坐标（CSS 像素）
let mut painter = Painter::new();
painter.paint(
    canvas,
    &tree,
    &styled,
    &layout,
    &PaintOptions {
        device_scale_factor: 1.0,
        debug_boxes: false,
        scrollbars: None,
    },
);
```

四个关键口径：

| 项 | 说明 |
|---|---|
| `styled` 的下标 | **就是 `NodeId`**，`styled[id]` 直接取，不用再查表 |
| 布局坐标 | 视口绝对坐标，**不含滚动偏移**；滚动由绘制层平移（见下） |
| `Environment` | 视口尺寸 + `prefers_reduced_motion` + `print` + 根字号；窗口大小变了就换一个 |
| `PaintOptions::scrollbars` | `None` 不画滚动条（截图/回归用）；交互界面传 `Some(ScrollbarPaint{..})` |

## 4. 带滚动与交互的帧

```rust
let mut session = folio_input::Session::new();

// 事件进来：Session 改 tree/state，返回要做什么
let effects = session.apply(&mut tree, &styled, &layout, event);

// 按 effects 决定重算什么
if effects.restyle { styled = engine.compute(&tree, &env); }
if effects.relayout || effects.restyle { /* 重新 layout */ }
// repaint 几乎总是 true

// 绘制时把滚动偏移喂进去
painter.paint_with_scroll(
    canvas, &tree, &styled, &layout, &options,
    &|node| session.scrolls().offset_of(node),
);
```

`Effects` 的四个开关：`restyle` / `relayout` / `repaint` / `clipboard`，
外加 `activated`（要触发的控件）与 `color_picker`（要弹系统取色器的 `input[type=color]`）。

## 5. 动画

```rust
let mut animator = folio_anim::Animator::new(
    folio_tokens::keyframes(),
    folio_tokens::tokens(),
);
animator.set_environment(env);

animator.sync(&tree, &styled, now_ms);      // 树/样式变了：登记待播放的过渡
let needs_frame = animator.tick(&mut styled, now_ms); // 原地写回插值后的值
if animator.layout_dirty() { /* 需要重排，例如 grid-template-rows 折叠 */ }
```

`tick` 只改 `styled`，布局和绘制完全不用动。`needs_frame == false` 时可以停止渲染循环。
`prefers_reduced_motion: true` 时动画会自动跳过。

## 6. 主题 / 品牌色 / 密度

```rust
let mut theme = folio_widgets::ThemeController::new();
theme.set_theme(&mut tree, root, "dark");
theme.set_density(&mut tree, root, Some("compact"));
theme.set_brand(&mut tree, root, &folio_tokens::brand::BrandInput::Single("#dc6a12".to_string()));
// 每帧调用，处理主题切换的过渡窗口
if theme.tick(&mut tree, root) { /* restyle */ }
```

主题切换、自定义主色、紧凑密度、偏好持久化（`folio_tokens::Preferences`）都在这里。
底层品牌算法（对比度自动配文、HSL 派生、导出 CSS）在 `folio_tokens::brand`。

## 7. 下一步

- 每个 crate 的公开 API：[crates.md](crates.md)
- 组件构造器清单：[widgets.md](widgets.md)
- 窗口 / 事件 / 打印 / 无障碍：[hosting.md](hosting.md)
- 分层与设计取舍：[architecture.md](architecture.md)
