# 测试与门禁

## 对拍口径

所有像素 / 几何对拍都用同一套口径，避免「两边环境不同」造成的假差异：

| 项 | 值 |
|---|---|
| 设备像素比 | 1x |
| 视口 | 固定（P3 demo 1440×1400，P7 按 fixture 指定） |
| 时间 | Edge headless 虚拟时间预算冻结动画（`--budget 3500`） |
| 字体 | 系统字体，不外链 |
| 位图 | RGBA8888 **非预乘**，`pixels.len() == width * height * 4` |

浏览器基线与几何探针由 `xtask` 用 Edge headless 抓取，fixture 本身不需要带任何脚本
（探针脚本是运行时注入的）。

## 门禁命令

改完代码必须全部跑一遍并保持全绿。cwd = `G:\Project\00-shared\FolioUI-rs`。

```powershell
# 0. 每条 cargo 前先设环境（PowerShell 5）
$env:PATH="$env:USERPROFILE\.cargo\bin;$env:PATH"; $env:CARGO_TERM_COLOR="never"

# 1. 单测
cargo test --workspace

# 2. lint（零告警）
cargo clippy --workspace --all-targets -- -D warnings

# 3. 快照防漂移（reference/ 与原仓库逐字节一致）
cargo run -q -p xtask -- drift-check

# 4. P2 垂直切片像素对拍
cargo run -q -p folio-slice -- compare

# 5. P3 几何与行盒
cargo run -q -p folio-demo -- probe
cargo run -q -p folio-demo -- lines
cargo run -q -p folio-demo -- layout-check

# 6. P7 全场景
cargo run -q -p folio-demo -- --p7 probe fixtures/probes/p7-demo.json doc
cargo run -q -p folio-demo -- --p7 compare
cargo run -q -p folio-demo -- --p7 themes
cargo run -q -p folio-demo -- --p7 anim
cargo run -q -p folio-demo -- --p7 interact

# 7. 文档（可选，改了模块文档时跑）
cargo doc --workspace --no-deps
```

当前基线（2026-12）：

| 门禁 | 结果 |
|---|---|
| `folio-slice compare` | `0.0000%` PASS |
| `--p7 probe` | 666 元素，超差 0，最大偏差 `0.00px` |
| `--p7 compare` | `9210 / 10840861 = 0.0850%` PASS |
| `--p7 interact` | `8/8` |
| `probe` / `lines` | 193 元素 / 105 行，超差 0 |

## 各子命令在测什么

| 命令 | 测什么 |
|---|---|
| `folio-smoke raster` | 预编译 Skia 能否链接 + SkParagraph 中文排版 |
| `folio-smoke d3d` | Ganesh D3D12 后端 + 交换链 |
| `folio-slice render/compare` | 单张卡片的像素一致性 |
| `folio-demo render/compare` | P3 fixture（demo 前三节）的像素一致性 |
| `folio-demo probe` | 逐元素 x/y/w/h 与浏览器探针对拍 |
| `folio-demo lines` | 逐文本行盒（y 位置、行高）对拍 |
| `folio-demo layout-check` | 断言集（盒模型、flex、grid、overflow、scrollWidth 语义等） |
| `folio-demo --p7 themes` | light/dark/compact/自定义主色下的渲染 |
| `folio-demo --p7 anim` | 动画关键帧的逐帧值 |
| `folio-demo --p7 interact` | hover/active/focus/键盘/滚轮/编辑/复制的交互行为 |
| `folio-demo --p7 compare` | P7 全场景像素对拍 |
| `xtask drift-check` | `reference/` 5 份快照与原仓库一致 |
| `xtask baseline` / `probe` | 用 Edge headless 重新抓浏览器基线 / 几何探针 |

## 单元测试分布

| crate | 测试数 | 重点 |
|---|---|---|
| `folio-input` | 47 | 命中链、焦点、滚动钳制、编辑、IME、取色器、控件激活 |
| `folio-a11y` | 17 | 角色映射、名称优先级、状态、UIA provider（COM 只做到编译级 + 直接调接口） |
| `folio-print` | 5 | `@media print` 规则、分页偏移、多页切分、PNG 往返 |
| 其余 crate | 各若干 | 值解析、CSS 解析、选择器匹配、布局、文本行盒 |

## 写新测试的约定

- **几何 / 像素断言用固定时钟**：`folio_anim::FrozenClock::at(ms)`，不要用系统时间。
- **UIA / COM 测试不依赖窗口和桌面**：建 provider 后直接调接口方法；
  返回空接口指针的情况按 `error.code().0 == 0` 判空，且空指针要 `mem::forget` 防 drop。
- **新增组件构造器要登记防漂移**：`crates/folio-widgets/tests/drift.rs` 的 `all_samples()`，
  枚举变体用 `ALL` 遍历。
- **改 CSS 快照前先确认原仓库没变**：`cargo run -p xtask -- drift-check` 必须先过。

## 常见问题

**Q：门禁数字变了怎么办？**
先确认不是自己改坏的：`git stash` 后重跑。确认是预期变化（例如新增 fixture）再更新本文档的基线表。

**Q：`drift-check` 失败？**
说明原仓库 `G:\Project\00-shared\FolioUI` 的 `dist/folio.css` / `dist/folio.js` / `demo/index.html` /
`demo/demo.css` / `tools/layout-check.html` 有变动。原仓库是只读事实源，
**不要改 `reference/` 去迁就**；要先确认原仓库的改动是否是有意的。

**Q：cargo 报找不到 `windows_core`？**
用了 `#[implement]` 的 crate 必须直接依赖 `windows-core`（见 [hosting.md](hosting.md) 第 7 节）。
