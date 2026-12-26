# FAQ / 已知限制

## 已知限制

### 布局

| 项 | 状态 |
|---|---|
| 块级外边距折叠 | 不做自己的折叠，用 taffy 的规则原样透出 |
| `float` | 不支持 |
| `display: table*` | 按 `block` 处理 |
| `position: sticky` | 吸顶偏移不在布局里算（盒子留在流内），由 `sticky_offsets` 按当前滚动量给出，绘制与命中时叠加 |
| IFC 简化 | `justify`、`sub` / `super`、行内盒的相对定位偏移等，详见 `crates/folio-layout/src/inline.rs` 模块文档 |

### HTML

`folio-html` 只对齐**树形状**，明确不实现：foster parenting、格式化元素重建、采纳代理算法、
隐式 `tbody`、`<template>` / `<noscript>` 特殊处理。
解析片段时也会补出 `html > head + body`（写树遍历测试时别假设根就是你写的第一个元素）。

### CSS

值保持 token 形态，`var()` 替换与简写展开都在 `folio-style` 做之后才解析成具体类型。
不支持的语法会退化为默认值而不是报错（`ParseError` 只在 `parse_stylesheet` 里收集）。

### 平台

当前只针对 **Windows x86_64**：Skia 走预编译的 `d3d` 后端，取色器与无障碍用 Win32 API。
跨平台需要换 Skia 后端与宿主层，库层（`folio-values` / `folio-css` / `folio-style` /
`folio-layout` / `folio-widgets`）本身是平台无关的。

---

## 踩过的坑（按出现频率排）

### 1. `skia-safe` 的 feature 组合不能动

workspace 锁死为 `features = ["d3d", "textlayout"]`。一旦开启 `svg` / `gl` / `vulkan` / `webp` /
`skottie`，cargo 会**退回源码构建**（几十分钟起步，且极易失败）。
`windows` 依赖的版本也必须与 `skia-safe` 拉的一致（都是 0.62），否则 D3D 类型对不上。

### 2. `#[implement]` 需要直接依赖 `windows-core`

生成代码走 `::windows_core::` 绝对路径，只依赖 `windows`（它把 core 重导出成 `windows::core`）不够，
会报一堆 `cannot find windows_core in the list of imported crates`。

### 3. windows-rs 接口方法都是 `unsafe fn`，`Param<T>` 只对 `&T` 实现

`UiaRaise*` / `UiaReturnRawElementProvider` 要传 `&IRawElementProviderSimple`（不要 `.clone()` 传值）；
`IValueProvider::SetValue` 要传 `PCWSTR(ptr)` 值而不是 `&PCWSTR`。

### 4. 实现侧返回空接口指针，Rust 调用方看到的是 `Err(Error::empty())`

`windows-core` 的 `Type::from_abi` 对接口类型做 `if !abi.is_null() { Ok } else { Err(Error::empty()) }`。
所以 UIA 约定里「没有元素」是对的，只是 Rust 侧表现为空错误；拿到 `Ok` 值也要先判 `as_raw().is_null()`，
为空就 `mem::forget`（`IUnknown` 的 Drop 会对空 vtable 调 `Release`）。

### 5. `BSTR: TryFrom<&VARIANT>` 藏在 feature 后面

`windows/src/extensions/Win32/System/Variant.rs` 里只有 `BSTR` 的那个 impl 带
`#[cfg(feature = "Win32_System_Com_StructuredStorage")]`。`i32` / `f64` / `bool` 的不受限。

### 6. `BOOL` 是结构体不是 `i32` 别名

`windows_core::BOOL(pub i32)`，用 `as_bool()` 判断、`BOOL::from(flag)` 构造。

### 7. 文本行盒差 1px

**不要往字体栈里塞 CJK 兜底族**（例如 `Microsoft YaHei UI`）。Blink 的字体栈就是 CSS 写的那几个族，
缺字时走「默认字体 → 系统回退」。塞了之后表单控件（`font-family: Arial`）的中文会落到微软雅黑，
行盒比浏览器矮 1px。

### 8. 滚动相关

- 布局坐标**不含滚动偏移**，命中测试与无障碍 rect 要自己叠加祖先滚动偏移；
- 滚动条不占位（`scrollbar_width = 0`），覆盖式绘制；
- 布局变了要 `ScrollState::clamp`，否则容器变小后偏移超范围。

### 9. `aria-hidden` 是子树语义

构建无障碍树时必须在遍历时向下传 `hidden` 标记，只在节点函数里判自身会漏掉后代。
同理适用于 `display: none` / `visibility` 这类祖先属性。

### 10. 其它

- **探针 tag 是大写**：`xtask probe` 导出的 JSON 里 tag 用大写，比对时注意；
- **`folio-html` 的 id 存储**：`Node::id` 与 `attrs["id"]` 都可能有值，查 id 时两个都要看；
- **`Effects` 加字段要同步改 `merge()`**：`crates/folio-input/src/session.rs` 里的 `merge` 是唯一的全字段字面量；
- **Animator 的 `layout_dirty`**：只有影响布局的动画（如 `grid-template-rows` 折叠）需要重排，
  别每帧无脑重排。

---

## 常见问题

### Q：我要改样式，改哪里？

改 `reference/folio.css`？—— **不行**，那是原仓库快照，`drift-check` 会拦住你。
要么在你的宿主里追加一份自定义 `Stylesheet` 传给 `StyleEngine::new(tokens, &[&folio_css, &custom])`，
要么在原仓库改（那是另一个仓库的事）。

### Q：我要加一个原版没有的组件？

`folio-widgets` 的防漂移测试要求 DOM 与原版 HTML 完全一致。原版没有的组件不要塞进
`folio-widgets`（会破坏防漂移断言），放在你自己的 crate 里，用 `folio_style::Tree` 直接搭。

### Q：怎么调试某个盒子的样式？

```rust
let styled = engine.compute(&tree, &env);
println!("{:?}", styled[node].style);
// 或者画出每个盒子的 border box：
// PaintOptions { debug_boxes: true, .. }
```

`PaintOptions::debug_boxes = true` 会画出所有盒子的轮廓，是定位布局问题最快的办法。

### Q：怎么给新场景加对拍？

1. 在 `fixtures/` 放 fixture HTML；
2. `cargo run -p xtask -- baseline fixtures/xxx.html --height <h>` 抓浏览器基线图；
3. `cargo run -p xtask -- probe fixtures/xxx.html` 抓几何探针；
4. 在 `apps/folio-demo/src/main.rs` 的 `Fixture` 表里登记，或在 `folio-slice` 里加一个场景。

### Q：内存涨得快怎么查？

`cargo run --release -p folio-bench` 给了 10 万条虚拟列表的帧时间与内存占用基线。
常见原因是每帧 `new` 引擎（`TextEngine` / `LayoutEngine` / `Painter` / `Session` 都要跨帧复用）
或者 `TextEngine` 缓存没上限地增长（它有 LRU，`cache_len()` 可以看）。

### Q：文档在哪看？

```powershell
cargo doc --workspace --no-deps --open
```

每个 crate 的 `lib.rs` 顶部都有模块级文档（设计说明 + doctest），比本文档更贴近实现。
本目录的文档负责「怎么串起来用」，rustdoc 负责「每个 API 是什么」。
