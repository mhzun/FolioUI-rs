//! xtask：工程辅助命令。
//!
//! ```text
//! cargo run -p xtask -- drift-check [--source <FolioUI 原仓库目录>]
//! cargo run -p xtask -- baseline <fixture.html> [--out <png>] [--width 1440]
//!                          [--height 1000] [--dpr 1] [--budget 3500] [--edge <msedge.exe>]
//! cargo run -p xtask -- probe <fixture.html> [--out <json>] [--width 1440]
//!                          [--height 1000] [--dpr 1] [--budget 3500] [--edge <msedge.exe>]
//! ```
//!
//! `drift-check` 校验 `reference/` 快照与原仓库逐字节一致（原仓库只读）。
//!
//! `baseline` 用 Edge headless 抓取 `fixtures/` 下页面的浏览器基线图，
//! 参数与回归口径一致：1x 设备像素比、固定视口、虚拟时间预算冻结动画。
//!
//! `probe` 用同一套 Edge headless 口径打开 fixture，导出每个元素的
//! x/y/w/h、基线与文本行盒（默认写到 `fixtures/probes/<stem>.json`），
//! 供 L1 布局几何对拍。探针脚本是运行时注入的，fixture 本身不需要带任何脚本。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const DEFAULT_SOURCE: &str = r"G:\Project\00-shared\FolioUI";

struct Pair {
    snapshot: &'static str,
    original: &'static str,
}

const PAIRS: &[Pair] = &[
    Pair {
        snapshot: "reference/folio.css",
        original: "dist/folio.css",
    },
    Pair {
        snapshot: "reference/folio.js",
        original: "dist/folio.js",
    },
    Pair {
        snapshot: "reference/demo-index.html",
        original: "demo/index.html",
    },
    Pair {
        snapshot: "reference/demo.css",
        original: "demo/demo.css",
    },
    Pair {
        snapshot: "reference/layout-check.html",
        original: "tools/layout-check.html",
    },
];

const USAGE: &str = "用法：\n  xtask drift-check [--source <FolioUI 原仓库目录>]\n  xtask baseline <fixture.html> [--out <png>] [--width 1440] [--height 1000] [--dpr 1] [--budget 3500] [--edge <msedge.exe>]\n  xtask probe <fixture.html> [--out <json>] [--width 1440] [--height 1000] [--dpr 1] [--budget 3500] [--edge <msedge.exe>]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("drift-check") => {
            let source = source_from(&args[1..]);
            drift_check(&source)
        }
        Some("baseline") => baseline(&args[1..]),
        Some("probe") => probe(&args[1..]),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::FAILURE
        }
    }
}

fn source_from(args: &[String]) -> PathBuf {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--source" {
            if let Some(value) = iter.next() {
                return PathBuf::from(value);
            }
        }
    }
    PathBuf::from(DEFAULT_SOURCE)
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask 位于 workspace 根目录下")
        .to_path_buf()
}

fn drift_check(source: &Path) -> ExitCode {
    let root = workspace_root();
    let mut checked = 0usize;
    let mut failures = 0usize;

    for pair in PAIRS {
        checked += 1;
        match compare(&root.join(pair.snapshot), &source.join(pair.original)) {
            Ok(()) => println!("ok      {}", pair.snapshot),
            Err(reason) => {
                failures += 1;
                println!("DRIFT   {} — {reason}", pair.snapshot);
            }
        }
    }

    // 基线图：按快照目录里实际存在的 png 逐个比对
    let snapshot_dir = root.join("reference/baselines");
    match fs::read_dir(&snapshot_dir) {
        Ok(entries) => {
            let mut names: Vec<String> = entries
                .filter_map(|entry| entry.ok())
                .filter_map(|entry| entry.file_name().into_string().ok())
                .filter(|name| name.ends_with(".png"))
                .collect();
            names.sort();
            for name in names {
                checked += 1;
                let snapshot = snapshot_dir.join(&name);
                let original = source.join("tools/baselines").join(&name);
                match compare(&snapshot, &original) {
                    Ok(()) => println!("ok      reference/baselines/{name}"),
                    Err(reason) => {
                        failures += 1;
                        println!("DRIFT   reference/baselines/{name} — {reason}");
                    }
                }
            }
        }
        Err(err) => {
            failures += 1;
            println!("DRIFT   reference/baselines — 无法读取目录：{err}");
        }
    }

    println!("—— 共检查 {checked} 个文件，{failures} 处漂移 ——");
    if failures == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn compare(snapshot: &Path, original: &Path) -> Result<(), String> {
    let snap = fs::read(snapshot).map_err(|err| format!("快照不可读（{err}）"))?;
    let orig = fs::read(original).map_err(|err| format!("原仓库文件不可读（{err}）"))?;
    if snap == orig {
        return Ok(());
    }
    Err(format!(
        "内容不一致：快照 {} 字节 / {:016x}，原仓库 {} 字节 / {:016x}",
        snap.len(),
        fnv1a64(&snap),
        orig.len(),
        fnv1a64(&orig)
    ))
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

// —— baseline ——

struct BaselineArgs {
    fixture: PathBuf,
    out: Option<PathBuf>,
    width: u32,
    height: u32,
    dpr: f32,
    budget: u32,
    edge: Option<PathBuf>,
}

fn value<'a>(args: &'a [String], i: &mut usize, name: &str) -> Result<&'a str, String> {
    *i += 1;
    args.get(*i)
        .map(String::as_str)
        .ok_or_else(|| format!("{name} 缺少取值"))
}

fn parse_baseline(args: &[String]) -> Result<BaselineArgs, String> {
    let mut fixture: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut width = 1440u32;
    let mut height = 1000u32;
    let mut dpr = 1.0f32;
    let mut budget = 3500u32;
    let mut edge: Option<PathBuf> = None;

    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--out" => out = Some(PathBuf::from(value(args, &mut i, "--out")?)),
            "--edge" => edge = Some(PathBuf::from(value(args, &mut i, "--edge")?)),
            "--width" => {
                width = value(args, &mut i, "--width")?
                    .parse()
                    .map_err(|_| "--width 需要整数".to_string())?
            }
            "--height" => {
                height = value(args, &mut i, "--height")?
                    .parse()
                    .map_err(|_| "--height 需要整数".to_string())?
            }
            "--dpr" => {
                dpr = value(args, &mut i, "--dpr")?
                    .parse()
                    .map_err(|_| "--dpr 需要数字".to_string())?
            }
            "--budget" => {
                budget = value(args, &mut i, "--budget")?
                    .parse()
                    .map_err(|_| "--budget 需要整数".to_string())?
            }
            other if other.starts_with("--") => return Err(format!("未知参数：{other}")),
            other => {
                if fixture.is_some() {
                    return Err("只能指定一个 fixture".to_string());
                }
                fixture = Some(PathBuf::from(other));
            }
        }
        i += 1;
    }

    let fixture = fixture.ok_or_else(|| "缺少 fixture 路径".to_string())?;
    Ok(BaselineArgs {
        fixture,
        out,
        width,
        height,
        dpr,
        budget,
        edge,
    })
}

fn find_edge() -> Option<PathBuf> {
    [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|path| path.exists())
}

fn file_url(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    if text.starts_with('/') {
        format!("file://{text}")
    } else {
        format!("file:///{text}")
    }
}

fn baseline(args: &[String]) -> ExitCode {
    let parsed = match parse_baseline(args) {
        Ok(parsed) => parsed,
        Err(reason) => {
            eprintln!("{reason}\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };

    let root = workspace_root();
    let fixture = if parsed.fixture.is_absolute() {
        parsed.fixture.clone()
    } else {
        root.join(&parsed.fixture)
    };
    if !fixture.exists() {
        eprintln!("fixture 不存在：{}", fixture.display());
        return ExitCode::FAILURE;
    }

    let out = match &parsed.out {
        Some(out) if out.is_absolute() => out.clone(),
        Some(out) => root.join(out),
        None => {
            let stem = fixture
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "baseline".to_string());
            root.join("fixtures/baselines").join(format!("{stem}.png"))
        }
    };

    let Some(edge) = parsed.edge.clone().or_else(find_edge) else {
        eprintln!("找不到 msedge.exe，请用 --edge 指定");
        return ExitCode::FAILURE;
    };

    if let Some(dir) = out.parent() {
        if let Err(err) = fs::create_dir_all(dir) {
            eprintln!("无法创建输出目录 {}：{err}", dir.display());
            return ExitCode::FAILURE;
        }
    }
    let _ = fs::remove_file(&out);

    let status = Command::new(&edge)
        .arg("--headless=new")
        .arg("--disable-gpu")
        .arg(format!("--force-device-scale-factor={}", parsed.dpr))
        .arg(format!("--window-size={},{}", parsed.width, parsed.height))
        .arg(format!("--virtual-time-budget={}", parsed.budget))
        .arg("--hide-scrollbars")
        .arg(format!("--screenshot={}", out.display()))
        .arg(file_url(&fixture))
        .status();

    if let Err(err) = status {
        eprintln!("无法启动 Edge（{}）：{err}", edge.display());
        return ExitCode::FAILURE;
    }

    match fs::metadata(&out) {
        Ok(meta) => {
            println!(
                "ok      {} ({} 字节，{}x{} @{}x)",
                out.display(),
                meta.len(),
                parsed.width,
                parsed.height,
                parsed.dpr
            );
            ExitCode::SUCCESS
        }
        Err(_) => {
            eprintln!("截图未生成：{}", out.display());
            ExitCode::FAILURE
        }
    }
}

// —— probe ——

/// 注入到 fixture 里的探针脚本。
///
/// 约定：源码里不能出现 `</script>`，也不能出现双引号写法的 `id="folio-probe"`
/// （Rust 侧按这个标记从 dump-dom 输出里定位结果元素）。
const PROBE_SCRIPT: &str = r#"
(function () {
  // 注入的 base / 脚本自身不参与下标链，保证 path 与原 fixture 的元素树一一对应
  var self = document.currentScript || document.getElementById('folio-probe-script');
  var injected = [self, document.getElementById('folio-probe-base')];
  var url = self ? self.getAttribute('data-url') : null;
  var budget = self ? parseInt(self.getAttribute('data-budget'), 10) : 0;
  var ctx = document.createElement('canvas').getContext('2d');

  // getComputedStyle 里没有 descent，用 canvas 按同一字体串量一次字体度量
  function fontMetrics(cs) {
    ctx.font = cs.fontStyle + ' ' + cs.fontWeight + ' ' + cs.fontSize + ' ' + cs.fontFamily;
    var m = ctx.measureText('国Ag');
    var a = m && m.fontBoundingBoxAscent;
    var d = m && m.fontBoundingBoxDescent;
    if (typeof a !== 'number' || typeof d !== 'number') return null;
    return { ascent: a, descent: d };
  }

  function directTexts(el) {
    var out = [];
    for (var n = el.firstChild; n; n = n.nextSibling) {
      if (n.nodeType === 3 && n.textContent.trim() !== '') out.push(n);
    }
    return out;
  }

  // 直接文本子节点的行盒：同一行（y 相差 < 1px）的多个 rect 合并成一条，按 y 升序
  function lineBoxes(nodes) {
    var rects = [];
    nodes.forEach(function (node) {
      var range = document.createRange();
      range.selectNodeContents(node);
      var list = range.getClientRects();
      for (var i = 0; i < list.length; i++) {
        var r = list[i];
        if (r.width <= 0 && r.height <= 0) continue;
        rects.push([r.x, r.y, r.width, r.height]);
      }
    });
    rects.sort(function (p, q) { return p[1] - q[1] || p[0] - q[0]; });
    var lines = [];
    rects.forEach(function (r) {
      var last = lines[lines.length - 1];
      if (last && Math.abs(r[1] - last.anchor) < 1) {
        var b = last.box;
        var x0 = Math.min(b[0], r[0]);
        var y0 = Math.min(b[1], r[1]);
        var x1 = Math.max(b[0] + b[2], r[0] + r[2]);
        var y1 = Math.max(b[1] + b[3], r[1] + r[3]);
        last.box = [x0, y0, x1 - x0, y1 - y0];
      } else {
        lines.push({ anchor: r[1], box: r });
      }
    });
    return lines.map(function (line) { return line.box; });
  }

  function visibleOf(el) {
    for (var n = el; n && n.nodeType === 1; n = n.parentElement) {
      var cs = getComputedStyle(n);
      if (cs.display === 'none') return false;
      if (cs.visibility === 'hidden' || cs.visibility === 'collapse') return false;
    }
    return true;
  }

  function record(el, path) {
    var cs = getComputedStyle(el);
    var r = el.getBoundingClientRect();
    var nodes = directTexts(el);
    var text = null;
    var baseline = null;
    if (nodes.length) {
      var lines = lineBoxes(nodes);
      text = {
        content: nodes.map(function (n) { return n.textContent; }).join(''),
        lines: lines
      };
      // 第一行基线 = 行盒底边减去该字体的 descent；行盒高度必须正好等于
      // ascent + descent，否则字体度量对不上（回退字体等），宁可不报
      var m = lines.length ? fontMetrics(cs) : null;
      if (m && Math.abs(lines[0][3] - (m.ascent + m.descent)) < 0.5) {
        baseline = lines[0][1] + lines[0][3] - m.descent;
      }
    }
    return {
      path: path,
      tag: el.tagName,
      id: el.id ? el.id : null,
      classes: Array.from(el.classList),
      rect: [r.x, r.y, r.width, r.height],
      display: cs.display,
      visible: visibleOf(el),
      baseline: baseline,
      // 行盒复算需要：字号、行高、内边距（内边距用来把行盒从 border box 里剥出来）
      fontSize: parseFloat(cs.fontSize),
      fontFamily: cs.fontFamily,
      fontWeight: cs.fontWeight,
      lineHeight: cs.lineHeight,
      padding: [
        parseFloat(cs.paddingTop),
        parseFloat(cs.paddingRight),
        parseFloat(cs.paddingBottom),
        parseFloat(cs.paddingLeft)
      ],
      text: text
    };
  }

  function childrenOf(el) {
    return Array.prototype.filter.call(el.children, function (child) {
      return injected.indexOf(child) < 0;
    });
  }

  function collect() {
    var elements = [];
    var walk = function (el, path) {
      elements.push(record(el, path));
      childrenOf(el).forEach(function (child, i) {
        walk(child, path.concat(i));
      });
    };
    walk(document.documentElement, []);
    return elements;
  }

  function serialize(elements) {
    var viewport = {
      width: window.innerWidth,
      height: window.innerHeight,
      dpr: window.devicePixelRatio
    };
    var rows = elements.map(function (el) { return '    ' + JSON.stringify(el); });
    return '{\n  "viewport": ' + JSON.stringify(viewport) +
      ',\n  "url": ' + JSON.stringify(url) +
      ',\n  "elements": [\n' + rows.join(',\n') + '\n  ]\n}';
  }

  var done = false;
  function run() {
    if (done) return;
    done = true;
    var out = document.createElement('script');
    out.type = 'application/json';
    out.id = 'folio-probe';
    // 结果要放进 script 元素里，'<' 一律转成 JSON 的 < 写法，
    // 这样既不会提前闭合 script，也不依赖 dump-dom 的实体转义
    out.textContent = serialize(collect()).replace(/</g, '\\u003c');
    (document.body || document.documentElement).appendChild(out);
  }

  // 贴着虚拟时间预算末尾采样，和 baseline 截图时刻尽量对齐（入场动画要跑完）
  setTimeout(run, Math.max(0, budget - 200));
})();
"#;

/// 忽略大小写地查子串，返回字节下标（ASCII 小写化不改变字节长度）。
fn find_ci(haystack: &str, needle: &str) -> Option<usize> {
    haystack
        .to_ascii_lowercase()
        .find(&needle.to_ascii_lowercase())
}

fn escape_attr(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

/// 临时文件写在 `target/probe/`，所以要补一个 `<base>`，让 fixture 里的相对路径
/// 仍然按 fixture 所在目录解析。插在 `<head>`（没有就 `<html>`、再没有就 doctype
/// 之后）都是 head 的第一个子元素，剔除后不影响其余元素的下标链。
fn inject_base(html: &str, base_href: &str) -> String {
    if find_ci(html, "<base").is_some() {
        return html.to_string();
    }
    let at = ["<head", "<html", "<!doctype"]
        .iter()
        .find_map(|tag| {
            let start = find_ci(html, tag)?;
            let end = html[start..].find('>')?;
            Some(start + end + 1)
        })
        .unwrap_or(0);
    let tag = format!(
        "<base id=\"folio-probe-base\" href=\"{}\">",
        escape_attr(base_href)
    );
    let mut out = String::with_capacity(html.len() + tag.len());
    out.push_str(&html[..at]);
    out.push_str(&tag);
    out.push_str(&html[at..]);
    out
}

/// 在 `</body>` 之前（找不到就追加到末尾）注入探针脚本。
fn inject_script(html: &str, page_url: &str, budget: u32) -> String {
    let tag = format!(
        "<script id=\"folio-probe-script\" data-url=\"{}\" data-budget=\"{budget}\">{PROBE_SCRIPT}</script>",
        escape_attr(page_url)
    );
    match find_ci(html, "</body") {
        Some(at) => {
            let mut out = String::with_capacity(html.len() + tag.len());
            out.push_str(&html[..at]);
            out.push_str(&tag);
            out.push_str(&html[at..]);
            out
        }
        None => format!("{html}{tag}"),
    }
}

/// 把 dump-dom 序列化时可能产生的实体还原回来（单趟扫描，`&amp;lt;` 仍是 `&lt;`）。
fn unescape_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let tail = &rest[amp..];
        let hit = ["&lt;", "&gt;", "&amp;", "&quot;"]
            .iter()
            .find(|entity| tail.starts_with(**entity));
        match hit {
            Some(entity) => {
                out.push(match *entity {
                    "&lt;" => '<',
                    "&gt;" => '>',
                    "&amp;" => '&',
                    _ => '"',
                });
                rest = &tail[entity.len()..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn head_of(text: &str) -> String {
    text.chars().take(200).collect()
}

/// 从 dump-dom 的 stdout 里抠出 `<script ... id="folio-probe">…</script>` 的文本内容。
fn extract_probe(dom: &str) -> Result<String, String> {
    let marker = "id=\"folio-probe\"";
    let fail = |why: &str| format!("{why}；dump-dom 输出前 200 字符：{}", head_of(dom));

    let at = dom
        .rfind(marker)
        .ok_or_else(|| fail(&format!("dump-dom 输出里找不到 {marker}")))?;
    let open = dom[..at]
        .rfind("<script")
        .ok_or_else(|| fail(&format!("{marker} 前面没有 <script")))?;
    let tag_end = dom[open..]
        .find('>')
        .map(|i| open + i + 1)
        .ok_or_else(|| fail("探针 <script> 的开始标签不完整"))?;
    if tag_end <= at {
        return Err(fail("探针 <script> 的开始标签里没有 id"));
    }
    let close = dom[tag_end..]
        .find("</script>")
        .map(|i| tag_end + i)
        .ok_or_else(|| fail("探针 <script> 没有闭合"))?;
    Ok(unescape_entities(&dom[tag_end..close]))
}

/// 探针 JSON 里实测的布局视口（`"viewport"` 之后的第一个 `width` / `height`）。
fn probe_viewport(json: &str) -> Option<(f64, f64)> {
    let start = json.find("\"viewport\"")?;
    let rest = &json[start..];
    Some((
        read_number_after(rest, "\"width\"")?,
        read_number_after(rest, "\"height\"")?,
    ))
}

/// 读出 `key` 后面紧跟的数字（允许 `:` 与空白，数字结束于第一个非数字字符）。
fn read_number_after(src: &str, key: &str) -> Option<f64> {
    let rest = src.get(src.find(key)? + key.len()..)?.trim_start();
    let rest = rest.strip_prefix(':').unwrap_or(rest).trim_start();
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')))
        .unwrap_or(rest.len());
    rest[..end].parse::<f64>().ok()
}

fn probe(args: &[String]) -> ExitCode {
    let parsed = match parse_baseline(args) {
        Ok(parsed) => parsed,
        Err(reason) => {
            eprintln!("{reason}\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };

    let root = workspace_root();
    let fixture = if parsed.fixture.is_absolute() {
        parsed.fixture.clone()
    } else {
        root.join(&parsed.fixture)
    };
    if !fixture.exists() {
        eprintln!("fixture 不存在：{}", fixture.display());
        return ExitCode::FAILURE;
    }

    let stem = fixture
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "probe".to_string());
    let out = match &parsed.out {
        Some(out) if out.is_absolute() => out.clone(),
        Some(out) => root.join(out),
        None => root.join("fixtures/probes").join(format!("{stem}.json")),
    };

    let Some(edge) = parsed.edge.clone().or_else(find_edge) else {
        eprintln!("找不到 msedge.exe，请用 --edge 指定");
        return ExitCode::FAILURE;
    };

    let html = match fs::read_to_string(&fixture) {
        Ok(html) => html,
        Err(err) => {
            eprintln!("fixture 不可读（{}）：{err}", fixture.display());
            return ExitCode::FAILURE;
        }
    };

    let base_dir = fixture.parent().map_or_else(|| root.clone(), Path::to_path_buf);
    let injected = inject_script(
        &inject_base(&html, &format!("{}/", file_url(&base_dir))),
        &file_url(&fixture),
        parsed.budget,
    );

    let tmp = root.join("target/probe").join(format!("{stem}.html"));
    if let Some(dir) = tmp.parent() {
        if let Err(err) = fs::create_dir_all(dir) {
            eprintln!("无法创建临时目录 {}：{err}", dir.display());
            return ExitCode::FAILURE;
        }
    }
    if let Err(err) = fs::write(&tmp, &injected) {
        eprintln!("无法写入临时页面 {}：{err}", tmp.display());
        return ExitCode::FAILURE;
    }

    // `--dump-dom` 不会像 `--screenshot` 那样把视口放大到 `--window-size`：
    // 实测 1440x1400 的窗口只有 1416x1308 的布局视口（差的正是窗口边框与标签栏）。
    // 这里按实测视口反推窗口尺寸并重试，直到布局视口与目标一致——否则 L1 几何
    // 和 L2 截图会在两个不同视口下对拍。
    let mut window = (parsed.width, parsed.height);
    let mut json = String::new();
    let mut converged = false;
    for attempt in 0..4 {
        let output = Command::new(&edge)
            .arg("--headless=new")
            .arg("--disable-gpu")
            .arg(format!("--force-device-scale-factor={}", parsed.dpr))
            .arg(format!("--window-size={},{}", window.0, window.1))
            .arg(format!("--virtual-time-budget={}", parsed.budget))
            .arg("--hide-scrollbars")
            .arg("--dump-dom")
            .arg(file_url(&tmp))
            .output();

        let output = match output {
            Ok(output) => output,
            Err(err) => {
                eprintln!("无法启动 Edge（{}）：{err}", edge.display());
                return ExitCode::FAILURE;
            }
        };

        let dom = String::from_utf8_lossy(&output.stdout);
        let current = match extract_probe(&dom) {
            Ok(json) => json,
            Err(reason) => {
                eprintln!("{reason}\n注入后的页面留在 {} 供排查", tmp.display());
                return ExitCode::FAILURE;
            }
        };
        json = current;

        let Some((width, height)) = probe_viewport(&json) else {
            break;
        };
        let target = (f64::from(parsed.width), f64::from(parsed.height));
        if (width - target.0).abs() < 0.5 && (height - target.1).abs() < 0.5 {
            converged = true;
            break;
        }
        if attempt == 3 {
            break;
        }
        window = (
            (f64::from(window.0) + (target.0 - width)).round().max(1.0) as u32,
            (f64::from(window.1) + (target.1 - height)).round().max(1.0) as u32,
        );
    }
    let _ = fs::remove_file(&tmp);
    if !converged {
        eprintln!(
            "警告：布局视口未能校正到 {}x{}（实测 {:?}），L1 几何与 L2 截图可能不在同一视口",
            parsed.width,
            parsed.height,
            probe_viewport(&json)
        );
    }

    if let Some(dir) = out.parent() {
        if let Err(err) = fs::create_dir_all(dir) {
            eprintln!("无法创建输出目录 {}：{err}", dir.display());
            return ExitCode::FAILURE;
        }
    }
    match fs::write(&out, json.as_bytes()) {
        Ok(()) => {
            println!("ok      {} ({} 字节)", out.display(), json.len());
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("无法写入 {}：{err}", out.display());
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_viewport_reads_first_viewport_object() {
        let json = r#"{"viewport": {"width": 1440, "height": 1000, "dpr": 1},
                        "elements": [{"rect": [0, 0, 100, 20]}]}"#;
        assert_eq!(probe_viewport(json), Some((1440.0, 1000.0)));
        assert_eq!(probe_viewport("{}"), None);
        assert_eq!(probe_viewport(r#"{"viewport": {}}"#), None);
    }

    #[test]
    fn read_number_after_stops_at_delimiter() {
        assert_eq!(read_number_after(r#""width": 1416.5,"#, "\"width\""), Some(1416.5));
        assert_eq!(read_number_after(r#""width" 12 }"#, "\"width\""), Some(12.0));
        assert_eq!(read_number_after(r#""width" x"#, "\"width\""), None);
    }

    #[test]
    fn unescape_entities_keeps_double_escapes() {
        assert_eq!(unescape_entities("a&lt;b&gt;c&amp;d&quot;e"), "a<b>c&d\"e");
        assert_eq!(unescape_entities("&amp;lt;"), "&lt;");
        assert_eq!(unescape_entities("a & b"), "a & b");
    }

    #[test]
    fn extract_probe_takes_script_text() {
        let dom = "<html><body><script id=\"folio-probe-script\">var a = 'folio-probe';</script>\
                   <script type=\"application/json\" id=\"folio-probe\">{\"a\":1}</script></body></html>";
        assert_eq!(extract_probe(dom).unwrap(), "{\"a\":1}");
    }

    #[test]
    fn extract_probe_reports_head_on_failure() {
        let err = extract_probe("<html><body>没有探针</body></html>").unwrap_err();
        assert!(err.contains("找不到"), "{err}");
        assert!(err.contains("<html><body>没有探针"), "{err}");
    }

    #[test]
    fn inject_puts_base_in_head_and_script_before_body_end() {
        let html = "<!DOCTYPE html>\n<html><head><title>t</title></head><body><p>x</p></body></html>";
        let out = inject_script(&inject_base(html, "file:///d/"), "file:///d/a.html", 3500);
        assert!(out.contains("<head><base id=\"folio-probe-base\" href=\"file:///d/\"><title>"));
        assert!(out.contains("data-url=\"file:///d/a.html\" data-budget=\"3500\">"));
        assert!(out.contains("</script></body></html>"));
    }

    #[test]
    fn inject_falls_back_to_append_without_body() {
        let out = inject_script("<p>x</p>", "file:///d/a.html", 0);
        assert!(out.starts_with("<p>x</p><script id=\"folio-probe-script\""));
        assert!(out.ends_with("</script>"));
    }
}
