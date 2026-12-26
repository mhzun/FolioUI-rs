# 组件构造器清单（folio-widgets）

`folio-widgets` 只产出 `folio_style::Tree`，不含样式计算、布局或绘制。

**事实源**：class 名照 `reference/folio.css`（约 250 个 `f-` 类名），
标签名 / 属性 / 子节点顺序 / 文本照 `reference/demo-index.html`。
构造器产出的 DOM 必须与原版 HTML **完全一致** —— 一个 class 不能多、不能少、不能拼错。

## 约定

- **变体一律用枚举参数**（每个变体轴一个枚举），不用链式变体方法；枚举的 `ALL` 常量列出全部变体，
  供遍历与防漂移测试使用。
- **class 顺序照抄 demo**（例如 `f-card f-card--accent f-card--hover`）。
- **文本类组件**（徽章族 / 数值 / 名称 / 描述）把文本作为第一个参数；
  **容器类组件**（骨架 / 卡片 / 按钮 / 数值网格）用 `.text()` / `.child()` 填充。

## 基本用法

```rust
use folio_style::Tree;
use folio_widgets::{card, card_main, card_name, card_title, list, mount, CardState, CardVariant};

let mut tree = Tree::new();
let root = mount(
    &mut tree,
    list().child(
        card(CardVariant::Hover, CardState::Default)
            .child(card_main().child(card_title().child(card_name("第一条记录")))),
    ),
);
assert_eq!(tree.node(root).classes, ["f-list"]);
```

`Element` 是链式构造器：`.child(x)` 追加子元素、`.text(s)` 追加文本、`.attr(k, v)` 设属性，
`Element::build(&mut tree, parent)` 挂到已有父节点下，`mount(&mut tree, el)` 作为根。

---

## 模块与导出

| 模块 | 导出 |
|---|---|
| `badge` | `badge` `chip` `status` `tag` `tag_pill` `BadgeFill` `BadgeTone` `StatusKind` `TagPillTone` |
| `button` | `btn` `BtnShape` `BtnSize` `BtnState` `BtnTone` |
| `card` | `card` `card_main` `card_title` `card_name` `card_meta` `card_desc` `card_side` `CardState` `CardVariant` |
| `element` | `mount` `Element` |
| `empty` | `empty` `empty_icon` `empty_title` `empty_desc` `empty_actions` `skeleton` `spinner` `spinner_sm` |
| `form` | `checkbox` `checkbox_row` `checkbox_with` `radio` `radio_with` `switch` `switch_row` `switch_with` `input` `search` `search_input` `search_clear` `select` `option` `textarea` `segmented` `segmented_item` `label` `field` `hint` `FieldState` `InputKind` |
| `format` | `ago` `bytes` `money` `price` `to_fixed` `ctx` |
| `media` | `detail_modal` `detail_card` `detail_head` `detail_title` `detail_close` `detail_media` `detail_grid` `detail_col` `detail_section` `detail_item` `detail_label` `detail_value` `detail_source` `help` `help_card` `help_title` `help_summary` `help_grid` `help_list` `help_example` `logs` `logs_modal` `logs_line` `logs_loading` `logs_footer` `logs_foot_text` `qr` `qr_caption` |
| `metrics` | `metric` `metrics` `MetricsLayout` |
| `notice` | `notice` `notice_icon` `notice_title` `alert_box` `alert_note` `alert_note_title` `alert_text` `callout` `code` `message` `CalloutKind` `MessageKind` `NoticeTone` |
| `overlay` | `modal_mask` `modal_box` `modal_head` `modal_body` `modal_foot` `toast` `toast_wrap` `tooltip` `tooltip_shell` `tooltip_header` `tooltip_section` `tooltip_section_title` `tooltip_list` `menu` `menu_item` `menu_sep` `place_menu` `place_tooltip` `Menu` `MenuItem` `Modal` `ModalOptions` `ModalSize` `ModalStack` `ToastKind` `ToastStack` `Tooltip` `Rect` |
| `progress` | `progress` `progress_track` `progress_fill` `progress_value` `progress_label` `progress_meta` `progress_center` `progress_seg` `set_progress` `set_indeterminate` `set_segment` `set_segments` `ProgressMode` `ProgressSegColor` `ProgressTone` `Segment` |
| `section` | `section` `section_head` `section_icon` `section_body` `section_inner` `section_collapse` `SectionIcon` |
| `shell` | `panel` `page_head` `page_icon` `page_title` `page_sub` `workspace` `pane` `pane_bare` `pane_head` `pane_body` `pane_foot` `split` `split_media` `split_content` `tile` `avatar` `stat` `amount` `amount_row` `detail` `actions` `hint_btn` `copy_progress` `dot_ver` `AvatarSize` `PaneSide` `StatTone` `TileKind` |
| `skeleton` | `app` `dragbar` `main` `toolbar` `footer` `list` `list_item` |
| `table` | `table` `table_header` `table_head` `table_header_num` `table_body` `table_row` `table_cell` `table_cell_num` `TableDensity` |
| `theme` | `ThemeController` `THEME_LIGHT` `THEME_DARK` `DENSITY_DEFAULT` |
| `utils` | `row` `col` `grow` `wrap` `nowrap` `ellipsis` `mono` `num` `muted` `strong` `between` `divider` `body` `form_row` `focusable` `scroll_x` `sr_only` |
| `value` | `value` `unit` `star` `UnitTone` `ValueTone` |
| `vlist` | `VirtualList` `ListAdapter` `ListOptions` `Update` |

---

## 主题控制器

```rust
let mut theme = ThemeController::new();
theme.set_theme(&mut tree, root, THEME_DARK);
theme.set_density(&mut tree, root, Some("compact"));
theme.set_brand(&mut tree, root, &BrandInput::Single("#dc6a12".to_string()));
theme.reset_brand(&mut tree, root);
if theme.tick(&mut tree, root) { /* restyle */ }   // 每帧调用，处理切换过渡
theme.apply(&tree, root);                          // 只读应用当前偏好
let prefs = theme.export();                        // 持久化用
theme.import(&mut tree, root, &prefs);
```

`is_switching()` 判断是否处于主题切换过渡窗口。

## 虚拟列表

```rust
let mut vlist = VirtualList::new(container, ListOptions { .. });
vlist.set_viewport(scroll_top, viewport_height);
vlist.update(&mut tree, &adapter, data, Update::default());
// FLIP 排序动画：先 finish_flip 拿到每帧位移，再交给动画层
vlist.finish_flip(..);
vlist.anchor_scroll_top(..);
vlist.content_height();
```

`ListAdapter<T>` 由宿主实现（给出条目高度与 DOM 构造），`VirtualList` 只挂载可见条目 + 缓冲池。
`mounted_len()` / `pool_len()` / `total()` 供诊断。

## 格式化

`ago(ts)` 相对时间、`bytes(n)` 字节数、`money(v)` / `price(v)` 金额、`to_fixed(v, digits)` 定点、
`ctx` 取本地化上下文。这些是纯函数，不含 DOM。

---

## 新增组件

1. 在 `reference/folio.css` 里确认 class 名与变体，在 `reference/demo-index.html` 里确认标签名、
   属性与子节点结构；
2. 在对应模块里加一个自由函数（变体用枚举参数），class 顺序照抄 demo；
3. 在 `crates/folio-widgets/tests/drift.rs` 的 `all_samples()` 里登记新构造器
   （枚举用 `ALL` 遍历全部变体），并给 demo 里出现的每个实例补一条期望结构断言；
4. 跑 `cargo test -p folio-widgets` 与 `cargo run -q -p xtask -- drift-check`。
