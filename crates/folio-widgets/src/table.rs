//! 表格：`f-table` 及其行组 / 行 / 单元格。
//!
//! 标签名、class 与子节点顺序照抄 `reference/demo-index.html` 的「表格」一节：
//! `table` → `thead` / `tbody` → `tr` → `th` / `td`，数字列加 `is-num`。

use crate::element::Element;

/// 表格密度。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableDensity {
    /// 默认行高：`f-table`
    Default,
    /// 紧凑：`f-table f-table--compact`
    Compact,
}

impl TableDensity {
    /// 全部密度。
    pub const ALL: [Self; 2] = [Self::Default, Self::Compact];

    /// 追加在 `f-table` 之后的修饰类。
    pub(crate) fn class(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Compact => Some("f-table--compact"),
        }
    }
}

/// 表格：`<table class="f-table">…</table>`（demo `#table`）。
pub fn table(density: TableDensity) -> Element {
    let element = Element::new("table").class("f-table");
    match density.class() {
        Some(class) => element.class(class),
        None => element,
    }
}

/// 表头行组：`<thead>…</thead>`。
pub fn table_head() -> Element {
    Element::new("thead")
}

/// 表体行组：`<tbody>…</tbody>`。
pub fn table_body() -> Element {
    Element::new("tbody")
}

/// 行：`<tr>…</tr>`。
pub fn table_row() -> Element {
    Element::new("tr")
}

/// 表头单元格：`<th>节点</th>`，内容用 `.text()` / `.child()` 填。
pub fn table_header() -> Element {
    Element::new("th")
}

/// 数字表头单元格：`<th class="is-num">延迟</th>`（右对齐 + 等宽数字）。
pub fn table_header_num() -> Element {
    Element::new("th").class("is-num")
}

/// 数据单元格：`<td>HK-01</td>`，内容用 `.text()` / `.child()` 填。
pub fn table_cell() -> Element {
    Element::new("td")
}

/// 数字单元格：`<td class="is-num">42 ms</td>`。
pub fn table_cell_num() -> Element {
    Element::new("td").class("is-num")
}
