//! P6：主题 / 密度 / 品牌截图 + 品牌派生对拍。
//!
//! ```text
//! cargo run -p folio-demo -- themes [输出目录]
//! ```
//!
//! 产出 5 张截图：`light` / `dark` / `compact` / `brand-aa`（AA 模式）/ `brand-ink`（显式字色）。
//! 另外拿 `folio.css` 里 `:root` 的默认品牌令牌反查 `apply_brand` 的浅色 alpha，
//! 相当于用原版自己的产物给移植结果对拍。

use std::fs;
use std::path::{Path, PathBuf};

use folio_layout::{LayoutEngine, LayoutOptions};
use folio_paint::{PaintOptions, Painter};
use folio_regress::{encode_png, render_rgba, Image};
use folio_style::{Environment, StyleEngine, Tree};
use folio_text::TextEngine;
use folio_tokens::{apply_brand, brand_info, normalize_brand, BrandInput};
use folio_widgets::{
    app, btn, card, card_desc, card_main, card_meta, card_name, card_title, field, input, label,
    mount, segmented, segmented_item, BtnShape, BtnSize, BtnState, BtnTone, CardState, CardVariant,
    Element, FieldState, InputKind, ThemeController,
};

const WIDTH: u32 = 720;
const HEIGHT: u32 = 420;

/// 原版 `folio.css`（只读快照）。
const FOLIO_CSS: &str = include_str!("../../../reference/folio.css");

/// 一个截图变体。
struct Variant {
    name: &'static str,
    theme: &'static str,
    density: Option<&'static str>,
    brand: Option<BrandSpec>,
}

/// 变体用的品牌。
struct BrandSpec {
    input: BrandInput,
    ink: Option<&'static str>,
    aa: bool,
    name: &'static str,
}

fn variants() -> Vec<Variant> {
    vec![
        Variant {
            name: "light",
            theme: "light",
            density: None,
            brand: None,
        },
        Variant {
            name: "dark",
            theme: "dark",
            density: None,
            brand: None,
        },
        Variant {
            name: "compact",
            theme: "light",
            density: Some("compact"),
            brand: None,
        },
        Variant {
            name: "brand-aa",
            theme: "light",
            density: None,
            brand: Some(BrandSpec {
                input: BrandInput::Single("#3b82f6".into()),
                ink: None,
                aa: true,
                name: "blue",
            }),
        },
        Variant {
            name: "brand-ink",
            theme: "light",
            density: None,
            brand: Some(BrandSpec {
                input: BrandInput::Pair("#ef8a2b".into(), "#dc6a12".into()),
                ink: Some("#ffffff"),
                aa: false,
                name: "orange",
            }),
        },
    ]
}

/// 展示主题 / 密度 / 品牌差异的小场景。
fn scene() -> Element {
    app().child(
        Element::new("div")
            .class("f-main")
            .style("padding:24px;gap:16px;align-items:flex-start")
            .child(
                Element::new("div")
                    .style("display:flex;gap:8px;align-items:center")
                    .child(
                        btn(
                            BtnTone::Primary,
                            BtnSize::Default,
                            BtnShape::Default,
                            BtnState::Default,
                        )
                        .text("主要操作"),
                    )
                    .child(
                        btn(
                            BtnTone::Default,
                            BtnSize::Default,
                            BtnShape::Default,
                            BtnState::Default,
                        )
                        .text("次要"),
                    )
                    .child(
                        btn(
                            BtnTone::Danger,
                            BtnSize::Sm,
                            BtnShape::Default,
                            BtnState::Default,
                        )
                        .text("删除"),
                    )
                    .child(
                        btn(
                            BtnTone::Ghost,
                            BtnSize::Default,
                            BtnShape::Default,
                            BtnState::Loading,
                        )
                        .text("加载中"),
                    ),
            )
            .child(
                card(CardVariant::Accent, CardState::Default).child(
                    card_main()
                        .child(card_title().child(card_name("品牌主题")))
                        .child(card_meta().child(card_desc(
                            "浅色 / 深色 / 紧凑 / 自定义品牌（aa、ink）",
                        ))),
                ),
            )
            .child(
                field()
                    .child(label("名称"))
                    .child(
                        input(InputKind::Text, FieldState::Default)
                            .attr("placeholder", "输入名称"),
                    ),
            )
            .child(
                segmented().children([segmented_item("全部", true), segmented_item("进行中", false)]),
            ),
    )
}

fn render(variant: &Variant) -> Result<Image, String> {
    let mut tree = Tree::new();
    let root = mount(&mut tree, scene());
    let mut controller = ThemeController::new();
    controller.set_theme(&mut tree, root, variant.theme);
    if let Some(density) = variant.density {
        controller.set_density(&mut tree, root, density);
    }
    if let Some(brand) = &variant.brand {
        if !controller.set_brand(&mut tree, root, &brand.input, brand.ink, brand.aa, brand.name) {
            return Err(format!("{}：品牌颜色解析失败", variant.name));
        }
    }
    // 两帧后放开过渡（与运行时一致，截图本身不受影响）
    controller.tick(&mut tree, root);
    controller.tick(&mut tree, root);

    let engine = StyleEngine::new(folio_tokens::tokens(), &[folio_tokens::sheet()]);
    let env = Environment {
        viewport_width: WIDTH as f32,
        viewport_height: HEIGHT as f32,
        ..Environment::default()
    };
    let styled = engine.compute(&tree, &env);
    let mut text = TextEngine::new();
    let mut layout_engine = LayoutEngine::new();
    let layout = layout_engine.layout(
        &tree,
        &styled,
        &LayoutOptions {
            viewport_width: WIDTH as f32,
            viewport_height: HEIGHT as f32,
            device_scale: 1.0,
        },
        &mut text,
    );
    let mut painter = Painter::new();
    render_rgba(WIDTH, HEIGHT, |canvas| {
        painter.paint(
            canvas,
            &tree,
            &styled,
            &layout,
            &PaintOptions::default(),
        );
    })
    .map_err(|err| format!("{}：渲染失败：{err:?}", variant.name))
}

fn write_png(path: &Path, image: &Image) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|err| format!("无法创建目录 {}：{err}", dir.display()))?;
    }
    let bytes = encode_png(image).map_err(|err| format!("PNG 编码失败：{err:?}"))?;
    fs::write(path, bytes).map_err(|err| format!("无法写入 {}：{err}", path.display()))
}

/// 取 `folio.css` 里某个自定义属性的第一个声明值。
fn css_token(name: &str) -> Option<String> {
    let needle = format!("{name}:");
    let start = FOLIO_CSS.find(&needle)? + needle.len();
    let rest = &FOLIO_CSS[start..];
    let end = rest.find(';')?;
    Some(rest[..end].trim().to_string())
}

/// 解析 `rgba(r, g, b, a)`。
fn parse_rgba(text: &str) -> Option<(f64, f64, f64, f64)> {
    let inner = text.trim().strip_prefix("rgba(")?.strip_suffix(')')?;
    let mut values = Vec::with_capacity(4);
    for part in inner.split(',') {
        values.push(part.trim().parse::<f64>().ok()?);
    }
    if values.len() != 4 {
        return None;
    }
    Some((values[0], values[1], values[2], values[3]))
}

/// 用 `folio.css` 里 `:root` 的默认品牌令牌反查 `apply_brand` 的浅色结果。
fn parity_check() -> Result<Vec<String>, String> {
    let base = css_token("--f-brand").ok_or("folio.css 里找不到 --f-brand")?;
    let entry = normalize_brand(&BrandInput::Single(base.clone()), None, false)
        .ok_or_else(|| format!("解析不了默认主色 {base}"))?;
    let props = apply_brand(&entry, false);
    let value = |name: &str| {
        props
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
            .unwrap_or_default()
    };

    let mut lines = Vec::new();
    let mut failed = Vec::new();
    for token in ["--f-brand-soft", "--f-brand-line", "--f-brand-ring"] {
        let expected = css_token(token).ok_or_else(|| format!("folio.css 里找不到 {token}"))?;
        let actual = value(token);
        let ok = match (parse_rgba(&expected), parse_rgba(&actual)) {
            (Some(left), Some(right)) => left == right,
            _ => false,
        };
        lines.push(format!(
            "  {} {token}：CSS {expected} / Rust {actual}",
            if ok { "✓" } else { "✗" }
        ));
        if !ok {
            failed.push(token.to_string());
        }
    }
    if failed.is_empty() {
        Ok(lines)
    } else {
        Err(format!("品牌派生对拍未通过：{}", failed.join("、")))
    }
}

/// 跑一遍：写 5 张截图 + 打印品牌派生与对拍结果。
pub fn run(output: Option<PathBuf>) -> Result<(), String> {
    let dir = output.unwrap_or_else(|| crate::workspace_root().join("target/folio-themes"));
    println!("主题截图（{WIDTH}x{HEIGHT}）→ {}", dir.display());

    for variant in variants() {
        let image = render(&variant)?;
        let path = dir.join(format!("{}.png", variant.name));
        write_png(&path, &image)?;
        let mut line = format!(
            "  ✓ {}：主题 {}、密度 {}",
            variant.name,
            variant.theme,
            variant.density.unwrap_or("default")
        );
        if let Some(brand) = &variant.brand {
            if let Some(entry) =
                normalize_brand(&brand.input, brand.ink, brand.aa)
            {
                let info = brand_info(&entry);
                line.push_str(&format!(
                    "、品牌 {}（{} → {}，ink {}，aa {}）",
                    brand.name, info.from, info.to, info.ink, info.aa
                ));
            }
        }
        println!("{line}");
    }

    println!("品牌派生对拍（folio.css :root 默认主色）：");
    for line in parity_check()? {
        println!("{line}");
    }
    println!("主题 / 密度 / 品牌：5 张截图 + 对拍全部通过");
    Ok(())
}
