//! folio-widgets：FolioUI 组件构造器。
//!
//! 这个 crate **只产出 [`folio_style::Tree`]**，不含任何样式计算、布局或绘制：
//! 组件构造器是一组返回 [`Element`] 的自由函数，链式追加 class / 属性 / 文本 / 子元素，
//! 最后用 [`Element::build`]（挂到已有父节点下）或 [`mount`]（作为根）落到节点树上，
//! 交给 folio-style → folio-layout → folio-paint 这条渲染管线。
//!
//! # 事实源
//!
//! - **class 名**：`reference/folio.css`（唯一事实源，约 250 个 `f-` 类名）。
//! - **标签名、属性、子节点顺序与文本**：`reference/demo-index.html` 里手写的 HTML。
//!
//! 构造器产出的 DOM 必须与原版 HTML 完全一致——一个 class 不能多、不能少、不能拼错。
//! `tests/drift.rs` 直接读这两份只读快照做防漂移断言。
//!
//! # 用法
//!
//! ```
//! use folio_style::Tree;
//! use folio_widgets::{card, card_main, card_name, card_title, list, mount, CardState, CardVariant};
//!
//! let mut tree = Tree::new();
//! let root = mount(
//!     &mut tree,
//!     list().child(
//!         card(CardVariant::Hover, CardState::Default)
//!             .child(card_main().child(card_title().child(card_name("第一条记录")))),
//!     ),
//! );
//! assert_eq!(tree.node(root).classes, ["f-list"]);
//! ```
//!
//! # 约定
//!
//! - 变体一律用**枚举参数**（每个变体轴一个枚举），不用链式变体方法；
//!   枚举的 `ALL` 常量列出全部变体，供遍历与防漂移测试使用。
//! - class 顺序照抄 demo（例如 `f-card f-card--accent f-card--hover`）。
//! - 文本类组件（徽章族 / 数值 / 名称 / 描述）把文本作为第一个参数；
//!   容器类组件（骨架 / 卡片 / 按钮 / 数值网格）用 `.text()` / `.child()` 填充。
//!
//! # 新增组件
//!
//! 1. 在 `reference/folio.css` 里确认 class 名与变体，在 `reference/demo-index.html`
//!    里确认标签名、属性与子节点结构；
//! 2. 在对应模块里加一个自由函数（变体用枚举参数），class 顺序照抄 demo；
//! 3. 在 `tests/drift.rs` 的 `all_samples()` 里登记新构造器（枚举用 `ALL` 遍历全部变体），
//!    并给 demo 里出现的每个实例补一条期望结构断言。

pub mod badge;
pub mod button;
pub mod card;
pub mod element;
pub mod empty;
pub mod form;
pub mod format;
pub mod media;
pub mod metrics;
pub mod notice;
pub mod overlay;
pub mod progress;
pub mod section;
pub mod shell;
pub mod skeleton;
pub mod table;
pub mod theme;
pub mod utils;
pub mod value;
pub mod vlist;

pub use badge::{badge, chip, status, tag, tag_pill, BadgeFill, BadgeTone, StatusKind, TagPillTone};
pub use button::{btn, BtnShape, BtnSize, BtnState, BtnTone};
pub use card::{
    card, card_desc, card_main, card_meta, card_name, card_side, card_title, CardState, CardVariant,
};
pub use element::{mount, Element};
pub use empty::{
    empty, empty_actions, empty_desc, empty_icon, empty_title, skeleton, spinner, spinner_sm,
};
pub use form::{
    checkbox, checkbox_row, checkbox_with, field, hint, input, label, option, radio, radio_with,
    search, search_clear, search_input, segmented, segmented_item, select, switch, switch_row,
    switch_with, tab, tab_panel, tabs, textarea, FieldState, InputKind,
};
pub use format::{ago, bytes, ctx, money, price, to_fixed};
pub use media::{
    detail_card, detail_close, detail_col, detail_grid, detail_head, detail_item, detail_label,
    detail_media, detail_modal, detail_section, detail_source, detail_title, detail_value, help,
    help_card, help_example, help_grid, help_list, help_summary, help_title, logs, logs_foot_text,
    logs_footer, logs_line, logs_loading, logs_modal, qr, qr_caption,
};
pub use metrics::{metric, metrics, MetricsLayout};
pub use notice::{
    alert_box, alert_note, alert_note_title, alert_text, callout, code, message, notice,
    notice_icon, notice_title, CalloutKind, MessageKind, NoticeTone,
};
pub use overlay::{
    menu, menu_item, menu_sep, modal_body, modal_box, modal_foot, modal_head, modal_mask,
    place_menu, place_tooltip, toast, toast_wrap, tooltip, tooltip_header, tooltip_list,
    tooltip_section, tooltip_section_title, tooltip_shell, Menu, MenuItem, Modal, ModalOptions,
    ModalSize, ModalStack, Rect, ToastKind, ToastStack, Tooltip,
};
pub use progress::{
    progress, progress_center, progress_fill, progress_label, progress_meta, progress_seg,
    progress_track, progress_value, set_indeterminate, set_progress, set_segment, set_segments,
    ProgressMode, ProgressSegColor, ProgressTone, Segment,
};
pub use section::{
    section, section_body, section_collapse, section_head, section_icon, section_inner, SectionIcon,
};
pub use shell::{
    actions, amount, amount_row, avatar, copy_progress, detail, dot_ver, hint_btn, page_head,
    page_icon, page_sub, page_title, panel, pane, pane_bare, pane_body, pane_foot, pane_head,
    split, split_content, split_media, stat, tile, workspace, AvatarSize, PaneSide, StatTone,
    TileKind,
};
pub use skeleton::{app, dragbar, footer, list, list_item, main, toolbar};
pub use table::{
    table, table_body, table_cell, table_cell_num, table_head, table_header, table_header_num,
    table_row, TableDensity,
};
pub use theme::{ThemeController, DENSITY_DEFAULT, THEME_DARK, THEME_LIGHT};
pub use utils::{
    between, body, col, divider, ellipsis, focusable, form_row, grow, mono, muted, nowrap, num,
    row, scroll_x, sr_only, strong, wrap,
};
pub use value::{star, unit, value, UnitTone, ValueTone};
pub use vlist::{ListAdapter, ListOptions, Update, VirtualList};
