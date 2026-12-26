//! 品牌派生：与 `reference/folio.js` 的 `clamp` / `rgbToHsl` / `hslToRgb` /
//! `luminance` / `contrast` / `autoInk` / `derivePair` / `normalizeBrand` /
//! `applyBrand` 逐行对应（JS 的 `Math.round` 一律是「加 0.5 取下整」）。
//!
//! `applyBrand` 产出 11 个自定义属性，原版写在根元素的内联样式上；
//! 这里只产出 `(名字, 值)`，由调用方写进节点树（见 `folio-widgets::theme`）。

use folio_values::parse_color;

/// RGB 三元组（0..=255，用 `f64` 保留 JS 的中间精度）。
pub type Rgb = [f64; 3];

/// `applyBrand` 会写的全部自定义属性（顺序与原版一致）。
pub const BRAND_TOKENS: [&str; 11] = [
    "--f-brand-1",
    "--f-brand-2",
    "--f-brand",
    "--f-brand-grad",
    "--f-brand-soft",
    "--f-brand-line",
    "--f-brand-ring",
    "--f-brand-ink",
    "--f-brand-solid",
    "--f-btn-primary-ink",
    "--f-shadow-brand",
];

/// 品牌输入：单色（自动派生渐变）或双色（直接使用，`base` 取 `to`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrandInput {
    /// 单色，例如 `#3b82f6`
    Single(String),
    /// 双色，例如 `["#3b82f6", "#2563eb"]`
    Pair(String, String),
}

/// 归一化后的品牌条目（对应 `normalizeBrand` 的返回值）。
#[derive(Debug, Clone, PartialEq)]
pub struct BrandEntry {
    /// 原始输入
    pub input: BrandInput,
    /// 渐变起点
    pub from: Rgb,
    /// 渐变终点
    pub to: Rgb,
    /// 主色（双色时等于 `to`）
    pub base: Rgb,
    /// 显式指定的主按钮字色
    pub ink: Option<Rgb>,
    /// AA 模式（白字阈值 4.5 而不是 2.5）
    pub aa: bool,
    /// 预设名
    pub name: String,
}

/// `brand.get()` 的返回值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrandInfo {
    /// 主色（`base`，缺省用 `to`）
    pub color: String,
    /// 渐变起点
    pub from: String,
    /// 渐变终点
    pub to: String,
    /// 预设名
    pub name: String,
    /// 原始输入（单色字符串或双色数组）
    pub value: BrandInput,
    /// 显式字色（没有则为空串）
    pub ink: String,
    /// AA 模式
    pub aa: bool,
}

/// `brand.export()` 的返回值（持久化用）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BrandExport {
    /// 预设名
    pub name: String,
    /// 原始输入
    pub value: Option<BrandInput>,
    /// 显式字色
    pub ink: String,
    /// AA 模式
    pub aa: bool,
    /// 导出时的主题
    pub theme: String,
}

/// `Math.max(min, Math.min(max, v))`。
pub fn clamp(v: f64, min: f64, max: f64) -> f64 {
    v.max(min).min(max)
}

/// JS 的 `Math.round`（半数向上）。
fn round(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// `#rrggbb`（小写）。
pub fn rgb_to_hex(rgb: &Rgb) -> String {
    let mut out = String::with_capacity(7);
    out.push('#');
    for channel in rgb {
        let v = clamp(round(*channel), 0.0, 255.0) as u32;
        out.push_str(&format!("{v:02x}"));
    }
    out
}

/// `rgba(r, g, b, a)`（通道取整，alpha 按 JS 的数字字面量输出）。
pub fn rgba(rgb: &Rgb, alpha: f64) -> String {
    let channels: Vec<String> = rgb.iter().map(|v| format!("{}", round(*v) as i64)).collect();
    format!("rgba({}, {})", channels.join(", "), format_js_number(alpha))
}

/// JS `String(number)` 的常见形态：整数不带小数点，其余取最短往返表示。
fn format_js_number(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e21 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// 压暗：`v * (1 - amount)`。
pub fn shade(rgb: &Rgb, amount: f64) -> Rgb {
    rgb.map(|v| round(v * (1.0 - amount)))
}

/// 提亮：`v + (255 - v) * amount`。
pub fn tint(rgb: &Rgb, amount: f64) -> Rgb {
    rgb.map(|v| round(v + (255.0 - v) * amount))
}

/// RGB → HSL（`[h: 0..360, s: 0..100, l: 0..100]`）。
pub fn rgb_to_hsl(rgb: &Rgb) -> [f64; 3] {
    let r = rgb[0] / 255.0;
    let g = rgb[1] / 255.0;
    let b = rgb[2] / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let mut h = 0.0;
    let mut s = 0.0;

    if max != min {
        let d = max - min;
        s = if l > 0.5 {
            d / (2.0 - max - min)
        } else {
            d / (max + min)
        };
        if max == r {
            h = (g - b) / d + if g < b { 6.0 } else { 0.0 };
        } else if max == g {
            h = (b - r) / d + 2.0;
        } else {
            h = (r - g) / d + 4.0;
        }
        h /= 6.0;
    }

    [h * 360.0, s * 100.0, l * 100.0]
}

/// HSL → RGB（通道取整）。
pub fn hsl_to_rgb(hsl: [f64; 3]) -> Rgb {
    let h = hsl[0].rem_euclid(360.0) / 360.0;
    let s = clamp(hsl[1], 0.0, 100.0) / 100.0;
    let l = clamp(hsl[2], 0.0, 100.0) / 100.0;

    if s == 0.0 {
        let v = round(l * 255.0);
        return [v, v, v];
    }

    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let hue = |mut t: f64| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };

    [
        round(hue(h + 1.0 / 3.0) * 255.0),
        round(hue(h) * 255.0),
        round(hue(h - 1.0 / 3.0) * 255.0),
    ]
}

/// 相对亮度（WCAG）。
pub fn luminance(rgb: &Rgb) -> f64 {
    let channel = |v: f64| {
        let x = v / 255.0;
        if x <= 0.03928 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2])
}

/// 对比度。
pub fn contrast(a: &Rgb, b: &Rgb) -> f64 {
    let l1 = luminance(a);
    let l2 = luminance(b);
    (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
}

/// 主按钮字色：白字阈值 2.5（AA 模式 4.5），深字 `[32, 18, 6]` 需 ≥ 4.5。
pub fn auto_ink(from: &Rgb, to: &Rgb, aa: bool) -> String {
    const DARK_INK: Rgb = [32.0, 18.0, 6.0];
    const WHITE: Rgb = [255.0, 255.0, 255.0];
    let w = contrast(from, &WHITE).min(contrast(to, &WHITE));
    let d = contrast(from, &DARK_INK).min(contrast(to, &DARK_INK));
    let white_min = if aa { 4.5 } else { 2.5 };

    if w >= white_min {
        return "#ffffff".to_string();
    }
    if d >= 4.5 {
        return rgb_to_hex(&DARK_INK);
    }
    if w >= d {
        "#ffffff".to_string()
    } else {
        rgb_to_hex(&DARK_INK)
    }
}

/// 单色派生渐变：饱和度夹 0–92，亮度 `+10` 夹 28–78 / `-4` 夹 20–66。
pub fn derive_pair(rgb: &Rgb) -> (Rgb, Rgb) {
    let [h, s, l] = rgb_to_hsl(rgb);
    let sat = clamp(s, 0.0, 92.0);
    (
        hsl_to_rgb([h, sat, clamp(l + 10.0, 28.0, 78.0)]),
        hsl_to_rgb([h, sat, clamp(l - 4.0, 20.0, 66.0)]),
    )
}

/// 解析品牌输入；颜色解析失败返回 `None`（对应原版返回 `null`）。
pub fn normalize_brand(input: &BrandInput, ink: Option<&str>, aa: bool) -> Option<BrandEntry> {
    let (from, to, base) = match input {
        BrandInput::Pair(first, second) => {
            let from = parse_rgb(first)?;
            let to = parse_rgb(second)?;
            (from, to, to)
        }
        BrandInput::Single(value) => {
            let base = parse_rgb(value)?;
            let (from, to) = derive_pair(&base);
            (from, to, base)
        }
    };
    let ink = match ink {
        Some(text) if !text.is_empty() => Some(parse_rgb(text)?),
        _ => None,
    };
    Some(BrandEntry {
        input: input.clone(),
        from,
        to,
        base,
        ink,
        aa,
        name: String::new(),
    })
}

/// 解析一个颜色为 RGB 三元组。
pub fn parse_rgb(src: &str) -> Option<Rgb> {
    let color = parse_color(src)?.rgba()?;
    Some([
        f64::from(color.r),
        f64::from(color.g),
        f64::from(color.b),
    ])
}

/// `applyBrand`：产出 11 个自定义属性（`dark` 决定深色那一套 alpha / ink）。
pub fn apply_brand(entry: &BrandEntry, dark: bool) -> Vec<(String, String)> {
    let from = entry.from;
    let to = entry.to;
    // 原版是 `entry.base || to`：normalizeBrand 总会给 base，所以直接用它。
    let base = entry.base;

    vec![
        ("--f-brand-1".to_string(), rgb_to_hex(&from)),
        ("--f-brand-2".to_string(), rgb_to_hex(&to)),
        ("--f-brand".to_string(), rgb_to_hex(&base)),
        (
            "--f-brand-grad".to_string(),
            format!(
                "linear-gradient(135deg, {} 0%, {} 100%)",
                rgb_to_hex(&from),
                rgb_to_hex(&to)
            ),
        ),
        (
            "--f-brand-soft".to_string(),
            rgba(&base, if dark { 0.18 } else { 0.12 }),
        ),
        (
            "--f-brand-line".to_string(),
            rgba(&base, if dark { 0.38 } else { 0.26 }),
        ),
        (
            "--f-brand-ring".to_string(),
            rgba(&base, if dark { 0.34 } else { 0.28 }),
        ),
        (
            "--f-brand-ink".to_string(),
            rgb_to_hex(&if dark {
                tint(&base, 0.58)
            } else {
                shade(&base, 0.42)
            }),
        ),
        (
            "--f-brand-solid".to_string(),
            rgb_to_hex(&if dark {
                shade(&to, 0.06)
            } else {
                shade(&to, 0.12)
            }),
        ),
        (
            "--f-btn-primary-ink".to_string(),
            match entry.ink {
                Some(ink) => rgb_to_hex(&ink),
                None => auto_ink(&from, &to, entry.aa),
            },
        ),
        (
            "--f-shadow-brand".to_string(),
            format!("0 8px 22px {}", rgba(&to, if dark { 0.34 } else { 0.24 })),
        ),
    ]
}

/// `brand.get()`。
pub fn brand_info(entry: &BrandEntry) -> BrandInfo {
    BrandInfo {
        color: rgb_to_hex(&entry.base),
        from: rgb_to_hex(&entry.from),
        to: rgb_to_hex(&entry.to),
        name: entry.name.clone(),
        value: entry.input.clone(),
        ink: entry.ink.map(|ink| rgb_to_hex(&ink)).unwrap_or_default(),
        aa: entry.aa,
    }
}

/// `brand.export()`。
pub fn brand_export(entry: &BrandEntry, theme: &str) -> BrandExport {
    BrandExport {
        name: entry.name.clone(),
        value: Some(entry.input.clone()),
        ink: entry.ink.map(|ink| rgb_to_hex(&ink)).unwrap_or_default(),
        aa: entry.aa,
        theme: theme.to_string(),
    }
}

/// `brand.css()`：把已应用的令牌输出成 `:root { … }`。
pub fn brand_css(props: &[(String, String)]) -> String {
    let mut out = String::from(":root {\n");
    for (name, value) in props {
        out.push_str(&format!("  {name}: {value};\n"));
    }
    out.push('}');
    out
}

/// `brand.inspect()` 的对比度读数。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrandContrast {
    /// 与白字的最小对比度
    pub white: f64,
    /// 与深字 `[32, 18, 6]` 的最小对比度
    pub dark: f64,
    /// 与当前字色的最小对比度
    pub current: f64,
    /// `current >= 4.5`
    pub pass_aa: bool,
}

/// `brand.inspect()`：用 `from` / `to` 与当前字色算对比度。
pub fn brand_inspect(entry: &BrandEntry, current_ink: &Rgb) -> BrandContrast {
    const DARK_INK: Rgb = [32.0, 18.0, 6.0];
    const WHITE: Rgb = [255.0, 255.0, 255.0];
    let from = entry.from;
    let to = entry.to;
    let current = contrast(&from, current_ink).min(contrast(&to, current_ink));
    BrandContrast {
        white: contrast(&from, &WHITE).min(contrast(&to, &WHITE)),
        dark: contrast(&from, &DARK_INK).min(contrast(&to, &DARK_INK)),
        current,
        pass_aa: current >= 4.5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(hex: &str) -> Rgb {
        parse_rgb(hex).unwrap_or_else(|| panic!("解析不了 {hex}"))
    }

    #[test]
    fn hex_and_rgba_formatting_match_the_original() {
        assert_eq!(rgb_to_hex(&[229.0, 115.0, 15.0]), "#e5730f");
        // 与 folio.css 的 `--f-brand-soft: rgba(229, 115, 15, .12)` 同一组数字
        assert_eq!(rgba(&[229.0, 115.0, 15.0], 0.12), "rgba(229, 115, 15, 0.12)");
        assert_eq!(rgba(&[0.0, 0.0, 0.0], 1.0), "rgba(0, 0, 0, 1)");
    }

    #[test]
    fn shade_and_tint_round_like_js() {
        // 229 * 0.58 = 132.82 → 133；115 * 0.58 = 66.7 → 67；15 * 0.58 = 8.7 → 9
        assert_eq!(shade(&[229.0, 115.0, 15.0], 0.42), [133.0, 67.0, 9.0]);
        // 229 + 26 * 0.58 = 244.08 → 244；115 + 140 * 0.58 = 196.2 → 196；15 + 240 * 0.58 = 154.2 → 154
        assert_eq!(tint(&[229.0, 115.0, 15.0], 0.58), [244.0, 196.0, 154.0]);
    }

    #[test]
    fn hsl_round_trip() {
        let base = [229.0, 115.0, 15.0];
        let [h, s, l] = rgb_to_hsl(&base);
        assert!((h - 28.04).abs() < 0.05, "h = {h}");
        assert!((s - 87.69).abs() < 0.05, "s = {s}");
        assert!((l - 47.84).abs() < 0.05, "l = {l}");
        assert_eq!(hsl_to_rgb([h, s, l]), base);
        // 灰色：饱和度 0 时三通道相等
        assert_eq!(hsl_to_rgb([0.0, 0.0, 50.0]), [128.0, 128.0, 128.0]);
    }

    #[test]
    fn derive_pair_clamps_lightness_and_saturation() {
        // 过亮的颜色：亮度被夹到 78 / 66
        let (from, to) = derive_pair(&[250.0, 240.0, 230.0]);
        let [_, _, from_l] = rgb_to_hsl(&from);
        let [_, _, to_l] = rgb_to_hsl(&to);
        assert!((from_l - 78.0).abs() < 1.0, "from l = {from_l}");
        assert!((to_l - 66.0).abs() < 1.0, "to l = {to_l}");

        // 过暗的颜色：亮度被夹到 28 / 20
        let (from, to) = derive_pair(&[10.0, 12.0, 20.0]);
        let [_, _, from_l] = rgb_to_hsl(&from);
        let [_, _, to_l] = rgb_to_hsl(&to);
        assert!((from_l - 28.0).abs() < 1.5, "from l = {from_l}");
        assert!((to_l - 20.0).abs() < 1.5, "to l = {to_l}");

        // 高饱和：饱和度被夹到 92
        let (from, _) = derive_pair(&[255.0, 0.0, 0.0]);
        let [_, from_s, _] = rgb_to_hsl(&from);
        assert!(from_s <= 92.0 + 0.5, "from s = {from_s}");
    }

    #[test]
    fn auto_ink_follows_the_thresholds() {
        // 深色底：白字对比度远高于 2.5
        assert_eq!(auto_ink(&[20.0, 20.0, 20.0], &[10.0, 10.0, 10.0], false), "#ffffff");
        // 亮底：白字不够，深字达标
        assert_eq!(
            auto_ink(&[250.0, 250.0, 250.0], &[240.0, 240.0, 240.0], false),
            "#201206"
        );
        // AA 模式把白字阈值抬到 4.5
        let from = [229.0, 115.0, 15.0];
        let to = [220.0, 106.0, 18.0];
        assert_eq!(auto_ink(&from, &to, false), "#ffffff");
        assert_ne!(auto_ink(&from, &to, true), "#ffffff");
    }

    #[test]
    fn apply_brand_writes_all_tokens_for_light_and_dark() {
        let entry = normalize_brand(&BrandInput::Single("#3b82f6".into()), None, false)
            .expect("颜色可解析");
        let light = apply_brand(&entry, false);
        let dark = apply_brand(&entry, true);
        assert_eq!(light.len(), BRAND_TOKENS.len());
        assert_eq!(dark.len(), BRAND_TOKENS.len());
        for (name, _) in &light {
            assert!(BRAND_TOKENS.contains(&name.as_str()), "多写了 {name}");
        }

        let find = |props: &[(String, String)], name: &str| {
            props
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
                .unwrap_or_default()
        };
        // 浅色 / 深色两套 alpha
        assert!(find(&light, "--f-brand-soft").ends_with(", 0.12)"));
        assert!(find(&dark, "--f-brand-soft").ends_with(", 0.18)"));
        assert!(find(&light, "--f-brand-line").ends_with(", 0.26)"));
        assert!(find(&dark, "--f-brand-line").ends_with(", 0.38)"));
        assert!(find(&light, "--f-brand-ring").ends_with(", 0.28)"));
        assert!(find(&dark, "--f-brand-ring").ends_with(", 0.34)"));
        // 阴影形状：`0 8px 22px`、没有负 spread
        let shadow = find(&light, "--f-shadow-brand");
        assert!(shadow.starts_with("0 8px 22px rgba("), "{shadow}");
        assert!(shadow.ends_with(", 0.24)"), "{shadow}");
        // 渐变写的是字面色值，不是 var()
        let grad = find(&light, "--f-brand-grad");
        assert!(grad.starts_with("linear-gradient(135deg, #"), "{grad}");
        assert!(grad.ends_with(" 100%)"), "{grad}");
        // 主色与派生
        assert_eq!(find(&light, "--f-brand"), "#3b82f6");
        assert_eq!(find(&light, "--f-brand-1"), rgb_to_hex(&entry.from));
        assert_eq!(find(&light, "--f-brand-2"), rgb_to_hex(&entry.to));
    }

    #[test]
    fn pair_input_uses_the_given_colors() {
        let entry = normalize_brand(
            &BrandInput::Pair("#ef8a2b".into(), "#dc6a12".into()),
            None,
            false,
        )
        .expect("颜色可解析");
        assert_eq!(entry.from, rgb("#ef8a2b"));
        assert_eq!(entry.to, rgb("#dc6a12"));
        // 双色时 base 取 to
        assert_eq!(entry.base, rgb("#dc6a12"));
        let props = apply_brand(&entry, false);
        assert_eq!(
            props[2],
            ("--f-brand".to_string(), "#dc6a12".to_string())
        );
    }

    #[test]
    fn explicit_ink_wins_over_auto_ink() {
        let entry = normalize_brand(
            &BrandInput::Single("#3b82f6".into()),
            Some("#ffffff"),
            false,
        )
        .expect("颜色可解析");
        let props = apply_brand(&entry, false);
        let ink = props
            .iter()
            .find(|(name, _)| name == "--f-btn-primary-ink")
            .map(|(_, value)| value.clone())
            .unwrap_or_default();
        assert_eq!(ink, "#ffffff");
    }

    #[test]
    fn unparsable_input_returns_none() {
        assert!(normalize_brand(&BrandInput::Single("不是颜色".into()), None, false).is_none());
        assert!(
            normalize_brand(&BrandInput::Pair("#fff".into(), "??".into()), None, false).is_none()
        );
    }

    #[test]
    fn brand_css_and_export_round_trip() {
        let mut entry = normalize_brand(&BrandInput::Single("#10b981".into()), None, true)
            .expect("颜色可解析");
        entry.name = "green".to_string();
        let props = apply_brand(&entry, false);
        let css = brand_css(&props);
        assert!(css.starts_with(":root {\n  --f-brand-1: #"));
        assert!(css.ends_with("\n}"));

        let info = brand_info(&entry);
        assert_eq!(info.name, "green");
        assert!(info.aa);

        let export = brand_export(&entry, "dark");
        assert_eq!(export.theme, "dark");
        assert_eq!(export.value, Some(BrandInput::Single("#10b981".into())));

        let contrast = brand_inspect(&entry, &[255.0, 255.0, 255.0]);
        assert!(contrast.white > 0.0 && contrast.dark > 0.0);
        assert_eq!(contrast.pass_aa, contrast.current >= 4.5);
    }
}
