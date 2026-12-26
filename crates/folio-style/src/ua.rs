//! 内建的 UA 默认样式表（Chromium 风格）。
//!
//! 原版 FolioUI 是在浏览器里渲染的，组件的最终外观依赖 Chromium 的 UA 默认样式
//! （`div` 是块级、`span` 是行内、`button` 是 inline-block、标题有默认字号与外边距……）。
//! 这里内建一份等价表，作为最低优先级的来源参与层叠，保证移植后与浏览器一致。
//!
//! 只声明本引擎能建模的属性；`border-collapse` / `border-spacing` / `vertical-align` /
//! `table-layout` / `caption-side` 未建模，保留在 `ComputedStyle::extra` 里，由
//! `folio-layout` 的表格算法读取。

use folio_css::{parse_stylesheet, Stylesheet};
use std::sync::OnceLock;

/// UA 默认样式（物理属性写法，逻辑属性由简写展开后等价表示）。
pub const UA_CSS: &str = r#"
/* —— 显示类型 —— */
html, body, div, p, section, article, aside, header, footer, main, nav,
h1, h2, h3, h4, h5, h6, ul, ol, li, dl, dt, dd, form, fieldset, legend,
blockquote, figure, pre, hr, address, hgroup, details, summary, dialog { display: block; }
head, link, meta, title, style, script, template, noscript { display: none; }
span, a, b, i, em, strong, small, code, label, abbr, q, cite, var, samp, kbd,
del, ins, s, u, bdi, bdo, ruby, data, time, output,
svg, path, circle, rect, line, polyline, polygon, ellipse, g, use, defs { display: inline; }
button, input, select, textarea { display: inline-block; }
option { display: block; }

/* —— 标题 —— */
h1 { font-size: 2em; font-weight: bold; margin: 0.67em 0; }
h2 { font-size: 1.5em; font-weight: bold; margin: 0.83em 0; }
h3 { font-size: 1.17em; font-weight: bold; margin: 1em 0; }
h4 { font-size: 1em; font-weight: bold; margin: 1.33em 0; }
h5 { font-size: 0.83em; font-weight: bold; margin: 1.67em 0; }
h6 { font-size: 0.67em; font-weight: bold; margin: 2.33em 0; }

/* —— 段落 / 列表 / 分隔线 —— */
p, dl, ul, ol, pre, blockquote, figure { margin: 1em 0; }
ul, ol { padding-left: 40px; }
dd { margin-left: 40px; }
blockquote, figure { margin-left: 40px; margin-right: 40px; }
hr { margin: 0.5em auto; border-style: inset; border-width: 1px; }

/* —— 行内语义 —— */
b, strong { font-weight: bolder; }
i, em, cite, var, address, dfn { font-style: italic; }
code, kbd, samp, pre { font-family: monospace; }
pre { white-space: pre; }
a { color: #0000ee; text-decoration: underline; cursor: pointer; }

/* —— 表单控件（-webkit-small-control 的近似） ——
   Windows 上 Chromium 把 `-webkit-small-control` 解析成 Arial 13.3333px（10pt），
   `getComputedStyle().fontFamily` 实测就是 `Arial`，不是继承来的字体栈。 */
input, textarea, select, button {
  margin: 0;
  font-family: Arial;
  font-size: 13.3333px;
  line-height: normal;
  color: #000000;
}
button {
  padding: 1px 6px;
  border: 2px outset #767676;
  background-color: #efefef;
  text-align: center;
  cursor: default;
}
input { padding: 1px 2px; border: 2px inset #767676; background-color: #ffffff; }
select { padding: 0 2px; border: 1px solid #767676; background-color: #ffffff; }
textarea {
  padding: 2px;
  border: 1px solid #767676;
  background-color: #ffffff;
  white-space: pre-wrap;
}

/* —— 阴影 DOM：取色器与占位符 ——
   `input[type=color]` 的内部固定是 wrapper（flex）包 swatch；两者都铺满宿主内容盒，
   所以这里用 `width/height: 100%` + `border-box` 复刻 Chromium 的内部布局结果。 */
input[type="color"] {
  width: 50px;
  height: 27px;
  padding: 1px 2px;
  border: 1px solid #000000;
  background-color: #f0f0f0;
  box-sizing: border-box;
}
input[type="color"]::-webkit-color-swatch-wrapper {
  display: flex;
  padding: 4px 2px;
  width: 100%;
  height: 100%;
  box-sizing: border-box;
}
input[type="color"]::-webkit-color-swatch {
  border: 1px solid #767676;
  flex: 1;
  min-width: 0;
  min-height: 0;
  width: 100%;
  height: 100%;
  box-sizing: border-box;
}
input::placeholder, textarea::placeholder { color: #757575; }

/* —— 表格 —— */
table {
  display: table;
  border-collapse: separate;
  border-spacing: 2px;
  box-sizing: border-box;
}
thead { display: table-header-group; vertical-align: middle; }
tbody { display: table-row-group; vertical-align: middle; }
tfoot { display: table-footer-group; vertical-align: middle; }
tr { display: table-row; vertical-align: inherit; }
td, th { display: table-cell; vertical-align: inherit; padding: 1px; }
th { font-weight: bold; text-align: center; }
caption { display: table-caption; text-align: center; }
col { display: table-column; }
colgroup { display: table-column-group; }
"#;

/// 解析后的 UA 样式表（全局缓存）。
pub fn sheet() -> &'static Stylesheet {
    static SHEET: OnceLock<Stylesheet> = OnceLock::new();
    SHEET.get_or_init(|| {
        let (sheet, errors) = parse_stylesheet(UA_CSS);
        debug_assert!(errors.is_empty(), "UA 样式表解析失败：{errors:?}");
        sheet
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_clean() {
        let (sheet, errors) = parse_stylesheet(UA_CSS);
        assert!(errors.is_empty(), "{errors:?}");
        assert!(sheet.rules.len() > 20);
        assert!(sheet.keyframes.is_empty());
    }
}
