# FolioUI-rs · 卡片式界面套件的 Rust 原生实现

`G:\Project\00-shared\FolioUI`（HTML/CSS 版）的 1:1 移植：同一套设计令牌、同一套 `f-` 类名、
同一个渲染结果，但没有任何浏览器依赖 —— 直接是 Rust 库 + Skia 光栅。

| | |
|---|---|
| 原仓库 | `G:\Project\00-shared\FolioUI`（**只读**，是事实源） |
| 本仓库 | `G:\Project\00-shared\FolioUI-rs` |
| 渲染 | `skia-safe 0.158.0`（预编译，`d3d` + `textlayout`）+ `taffy 0.16` |
| 工具链 | `stable`，edition 2021，Windows x86_64 |
| 像素对拍 | slice compare `0.0000%`；P7 demo `0.0850%` PASS |

## 目录

```text
FolioUI-rs/
├─ reference/            原仓库 5 份快照（CSS/JS/HTML/demo.css/layout-check），只读
├─ fixtures/             对拍用的 fixture HTML 与探针 JSON / 基线图
├─ crates/               14 个库 crate（见 docs/architecture.md）
├─ apps/
│  ├─ folio-smoke        冒烟：离屏光栅 / D3D12 窗口
│  ├─ folio-slice        P2 垂直切片：卡片像素对拍
│  ├─ folio-demo         P3/P7 对拍主程序：render/compare/probe/lines/themes/anim/interact/layout-check
│  └─ folio-bench        P4 基准：10 万条虚拟列表的帧时间与内存
├─ xtask/                drift-check / baseline / probe（Edge headless 抓浏览器基线）
└─ docs/
   ├─ getting-started.md 上手：一帧渲染的最小代码、依赖配置、常见坑
   ├─ architecture.md    crate 分层、数据流、关键不变量
   ├─ crates.md          14 个 crate 的公开 API 速查
   ├─ widgets.md         组件构造器清单（folio-widgets）
   ├─ hosting.md         宿主接入：窗口 / 事件 / 滚动 / 打印 / 无障碍 / 取色器 / 主题
   ├─ testing.md         门禁命令与回归口径
   └─ faq.md             已知限制、踩过的坑、如何新增组件
```

## 三十秒上手

```powershell
cd G:\Project\00-shared\FolioUI-rs
cargo run -p folio-smoke -- raster out.png   # 离屏光栅，验证环境可用
cargo run -q -p folio-demo -- --p7 compare   # 与浏览器基线对拍
```

在自己的 Rust 程序里用这套 UI，只需要四步（完整代码见 [docs/getting-started.md](docs/getting-started.md)）：

```rust
let tree = folio_html::parse(&html);                     // 或 folio_widgets 直接搭树
let engine = folio_style::StyleEngine::folio();          // 内嵌令牌 + folio.css
let styled = engine.compute(&tree, &Environment::default());
let mut text = folio_text::TextEngine::new();
let mut layout_engine = folio_layout::LayoutEngine::new();
let layout = layout_engine.layout(&tree, &styled, &options, &mut text);
folio_paint::Painter::new().paint(canvas, &tree, &styled, &layout, &options);
```

## 门禁（改完必须全绿）

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo run -q -p xtask -- drift-check
cargo run -q -p folio-slice -- compare
cargo run -q -p folio-demo -- probe
cargo run -q -p folio-demo -- lines
cargo run -q -p folio-demo -- layout-check
cargo run -q -p folio-demo -- --p7 probe fixtures/probes/p7-demo.json doc
cargo run -q -p folio-demo -- --p7 compare
cargo run -q -p folio-demo -- --p7 themes
cargo run -q -p folio-demo -- --p7 anim
cargo run -q -p folio-demo -- --p7 interact
```

## 两条铁律

1. **不修改原仓库**：`G:\Project\00-shared\FolioUI` 只读，`reference/` 下的快照由
   `cargo run -p xtask -- drift-check` 保证逐字节一致。
2. **class 名不多不少**：`folio-widgets` 产出的 DOM 必须与原版 HTML 完全一致，
   `crates/folio-widgets/tests/drift.rs` 会直接拿快照断言。
