use crate::{LineHeight, TextAlign, TextEngine, TextStyleSpec, parse_font_stack};
use folio_values::Color;

fn spec() -> TextStyleSpec {
    TextStyleSpec {
        families: parse_font_stack("Segoe UI"),
        size: 13.0,
        weight: 400,
        italic: false,
        color: Color::rgb(16, 24, 40),
        letter_spacing: 0.0,
        line_height: LineHeight::Normal,
        tabular_nums: false,
    }
}

/// 行盒口径与 Chromium 探针（`fixtures/probes/p3-demo.json`）逐值对齐。
///
/// 期望值全部来自浏览器实测：行盒高度 = 量化到 1/64 的 `line-height`，
/// 上伸 = `round(ascent) + floor((L - round(ascent) - round(descent)) / 2)`。
/// 混排（CJK 回退到默认字体）不得改变行盒——显式 `line-height` 的行盒只由主字体决定。
#[test]
fn line_box_matches_chromium_probe() {
    let mut engine = TextEngine::new();
    let cases = [
        (12.0, LineHeight::Multiplier(1.55), 18.59375, 14.0),
        (11.0, LineHeight::Multiplier(1.55), 17.046875, 13.0),
        (13.0, LineHeight::Multiplier(1.55), 20.140625, 15.0),
        (15.0, LineHeight::Multiplier(1.55), 23.25, 17.0),
        (18.0, LineHeight::Multiplier(1.55), 27.890625, 20.0),
        (26.0, LineHeight::Px(28.6), 28.59375, 24.0),
        (12.0, LineHeight::Px(12.0), 12.0, 11.0),
    ];
    for (size, line_height, height, baseline) in cases {
        let style = TextStyleSpec {
            families: parse_font_stack("Segoe UI"),
            size,
            weight: 400,
            line_height,
            ..spec()
        };
        for text in ["a", "描述文字，过长会自动省略", "文本 · 思考"] {
            let layout = engine.layout(text, &style, None, TextAlign::Left, None);
            assert_eq!(layout.lines().len(), 1, "size={size} text={text:?}");
            assert!(
                (layout.height() - height).abs() < 1e-4,
                "size={size} text={text:?} height={} 期望 {height}",
                layout.height()
            );
            assert!(
                (layout.baseline() - baseline).abs() < 1e-4,
                "size={size} text={text:?} baseline={} 期望 {baseline}",
                layout.baseline()
            );
        }
    }
}

/// SkParagraph 断行会把行尾字距多算一次，引擎必须补回，
/// 否则「刚好放得下」的文本会被拆成两行（`.f-label` 的匿名 flex 项就是这么多出一行的）。
#[test]
fn letter_spacing_does_not_force_a_spurious_wrap() {
    let mut engine = TextEngine::new();
    let style = TextStyleSpec {
        families: parse_font_stack("Segoe UI"),
        size: 12.0,
        weight: 600,
        letter_spacing: 0.2,
        line_height: LineHeight::Multiplier(1.55),
        ..spec()
    };
    let natural = engine.layout("设置模式", &style, None, TextAlign::Left, None);
    assert_eq!(natural.lines().len(), 1);

    let fit = engine.layout("设置模式", &style, Some(natural.width()), TextAlign::Left, None);
    assert_eq!(fit.lines().len(), 1, "盒宽等于自然宽度时不应换行");
    assert!((fit.width() - natural.width()).abs() < 1e-3);

    let narrow = engine.layout(
        "设置模式",
        &style,
        Some(natural.width() - 12.2),
        TextAlign::Left,
        None,
    );
    assert_eq!(narrow.lines().len(), 2, "少一个字宽必须换行");
}

/// 点阵 strike 度量：Blink 在 `floor(字号)` 命中 EBLC strike 时用整数 advance。
///
/// 期望值来自 `fixtures/text-calib.html` 与 `fixtures/text-calib2.html` 的 Edge 实测：
/// 「下拉菜单 ▾」13px/600/字距 0.2 → DOM 68.78125；▾ 单独 13px/600 → 12.2、400 → 11。
#[test]
fn bitmap_strike_advances_match_blink() {
    let mut engine = TextEngine::new();
    let bold = TextStyleSpec {
        families: parse_font_stack(
            "Inter, -apple-system, BlinkMacSystemFont, \"Segoe UI\", \"Microsoft YaHei UI\", Roboto, sans-serif",
        ),
        size: 13.0,
        weight: 600,
        letter_spacing: 0.2,
        ..spec()
    };
    let width = engine
        .layout("下拉菜单 ▾", &bold, None, TextAlign::Left, None)
        .width();
    assert!((width - 68.78125).abs() < 0.05, "按钮文本宽度 {width}");
    let width = engine.layout("▾", &bold, None, TextAlign::Left, None).width();
    assert!((width - 12.2).abs() < 0.02, "▾ 13px/600 宽度 {width}");
    let regular = TextStyleSpec {
        weight: 400,
        letter_spacing: 0.0,
        ..bold.clone()
    };
    let width = engine
        .layout("▾", &regular, None, TextAlign::Left, None)
        .width();
    assert!((width - 11.0).abs() < 0.02, "▾ 13px/400 宽度 {width}");
}

/// strike 判定用 `floor(字号)`、度量 ppem 用 `round(字号)`：
/// 13.9px 命中 13 的 strike（ppem 14 → 12），14px 不命中（线性 11.6963），14.6px 也不命中 15。
#[test]
fn bitmap_strike_selection_uses_floor_size() {
    let mut engine = TextEngine::new();
    let base = TextStyleSpec {
        families: parse_font_stack(
            "Inter, -apple-system, BlinkMacSystemFont, \"Segoe UI\", \"Microsoft YaHei UI\", Roboto, sans-serif",
        ),
        ..spec()
    };
    for (size, expected) in [
        (13.0, 11.0),
        (13.9, 12.0),
        (14.0, 11.6963),
        (14.6, 12.1976),
        (12.5, 11.0),
    ] {
        let style = TextStyleSpec {
            size,
            ..base.clone()
        };
        let width = engine.layout("▾", &style, None, TextAlign::Left, None).width();
        assert!(
            (width - expected).abs() < 0.02,
            "▾ {size}px 宽度 {width}，期望 {expected}"
        );
    }
}

/// 不带点阵的字体（Segoe UI / Consolas）保持线性度量，不受点阵修正影响。
#[test]
fn fonts_without_bitmap_strikes_keep_linear_metrics() {
    let mut engine = TextEngine::new();
    let layout = engine.layout("a", &spec(), None, TextAlign::Left, None);
    assert!((layout.width() - 6.61).abs() < 0.02, "{}", layout.width());
    let mono = TextStyleSpec {
        families: parse_font_stack("Consolas"),
        size: 12.0,
        ..spec()
    };
    let layout = engine.layout(".f-notice", &mono, None, TextAlign::Left, None);
    assert!((layout.width() - 59.38).abs() < 0.05, "{}", layout.width());
}
#[test]
fn mixed_latin_cjk_measures() {
    let mut engine = TextEngine::new();
    let layout = engine.layout("Hello 世界", &spec(), None, TextAlign::Left, None);
    assert!(layout.width() > 0.0, "width={}", layout.width());
    assert!(layout.height() > 0.0, "height={}", layout.height());
    assert!(
        layout.baseline() >= 0.0 && layout.baseline() <= layout.height(),
        "baseline={} height={}",
        layout.baseline(),
        layout.height()
    );
    assert_eq!(layout.lines().len(), 1);
}

/// 字体栈就是 CSS 写的那几个族：泛型名映射成 Windows 族名，不追加 CJK 兜底族。
#[test]
fn font_stack_quotes_and_generics() {
    let stack = parse_font_stack("\"Helvetica Neue\", 'Arial', sans-serif, monospace, serif");
    assert_eq!(
        stack,
        vec![
            "Helvetica Neue".to_string(),
            "Arial".to_string(),
            "Segoe UI".to_string(),
            "Consolas".to_string(),
            "Times New Roman".to_string(),
        ]
    );
    assert_eq!(parse_font_stack("system-ui"), vec!["Segoe UI".to_string()]);
    assert_eq!(
        parse_font_stack("Segoe UI, Microsoft YaHei UI"),
        vec!["Segoe UI".to_string(), "Microsoft YaHei UI".to_string()]
    );
}

#[test]
fn max_lines_one_ellipsizes() {
    let mut engine = TextEngine::new();
    let text = "The quick brown fox jumps over the lazy dog and keeps running far away";
    let layout = engine.layout(text, &spec(), Some(120.0), TextAlign::Left, Some(1));
    assert_eq!(layout.lines().len(), 1);
    assert!(layout.text().ends_with('\u{2026}'), "text={}", layout.text());
    assert!(
        layout.width() <= 120.0,
        "width={} max=120",
        layout.width()
    );
}

#[test]
fn max_lines_two_keeps_two_lines() {
    let mut engine = TextEngine::new();
    let text = "The quick brown fox jumps over the lazy dog and keeps running far away";
    let layout = engine.layout(text, &spec(), Some(120.0), TextAlign::Left, Some(2));
    assert_eq!(layout.lines().len(), 2);
    assert!(layout.text().ends_with('\u{2026}'), "text={}", layout.text());
    assert!(layout.width() <= 120.0);
}

#[test]
fn nowrap_never_wraps() {
    let mut engine = TextEngine::new();
    let text = "The quick brown fox jumps over the lazy dog and keeps running far away";
    let layout = engine.layout(text, &spec(), None, TextAlign::Left, None);
    assert_eq!(layout.lines().len(), 1);
    assert_eq!(layout.text(), text);
}

#[test]
fn tabular_nums_does_not_panic() {
    let mut engine = TextEngine::new();
    let mut s = spec();
    s.tabular_nums = true;
    let layout = engine.layout("0123456789", &s, None, TextAlign::Left, None);
    assert!(layout.width() > 0.0);
    assert_eq!(layout.lines().len(), 1);
}

#[test]
fn cache_hit_does_not_grow() {
    let mut engine = TextEngine::new();
    let s = spec();
    let first = engine.layout("缓存 cache 测试", &s, Some(200.0), TextAlign::Left, None);
    let len_after_first = engine.cache_len();
    let second = engine.layout("缓存 cache 测试", &s, Some(200.0), TextAlign::Left, None);
    assert_eq!(first.width(), second.width());
    assert_eq!(engine.cache_len(), len_after_first);
    assert_eq!(len_after_first, 1);

    engine.clear_cache();
    assert_eq!(engine.cache_len(), 0);
}

#[test]
fn px_line_height_gives_40px_line_box() {
    let mut engine = TextEngine::new();
    let mut s = spec();
    s.line_height = LineHeight::Px(40.0);
    let layout = engine.layout("Hello", &s, None, TextAlign::Left, None);
    assert_eq!(layout.lines().len(), 1);
    assert!(
        (layout.lines()[0].height - 40.0).abs() < 0.01,
        "height={}",
        layout.lines()[0].height
    );
    assert!(
        (layout.height() - 40.0).abs() < 0.01,
        "total={}",
        layout.height()
    );
}

#[test]
fn multiplier_line_height() {
    let mut engine = TextEngine::new();
    let mut s = spec();
    s.line_height = LineHeight::Multiplier(2.0);
    let layout = engine.layout("Hello", &s, None, TextAlign::Left, None);
    assert!(
        (layout.lines()[0].height - 26.0).abs() < 0.01,
        "height={}",
        layout.lines()[0].height
    );
}

#[test]
fn empty_text_has_one_line_box() {
    let mut engine = TextEngine::new();
    let layout = engine.layout("", &spec(), Some(100.0), TextAlign::Left, None);
    assert_eq!(layout.lines().len(), 1);
    assert_eq!(layout.width(), 0.0);
    assert!(layout.height() > 0.0);
    assert!(layout.baseline() > 0.0);
}

#[test]
fn degenerate_inputs_do_not_panic() {
    let mut engine = TextEngine::new();
    let mut s = spec();
    s.size = 0.0;
    s.letter_spacing = -5.0;
    s.weight = 0;
    let layout = engine.layout("x", &s, Some(-10.0), TextAlign::Right, Some(0));
    // 字号 0 时 `line-height: normal` 的行盒高度就是 0（字体 ascent + descent 都是 0）。
    assert_eq!(layout.height(), 0.0);

    let long = "长".repeat(20_000);
    let layout = engine.layout(&long, &spec(), Some(300.0), TextAlign::Center, Some(3));
    assert_eq!(layout.lines().len(), 3);
    assert!(layout.text().ends_with('\u{2026}'));
}

#[test]
fn line_indices_are_byte_offsets() {
    let mut engine = TextEngine::new();
    let text = "世界世界世界世界";
    let layout = engine.layout(text, &spec(), Some(30.0), TextAlign::Left, None);
    assert!(layout.lines().len() > 1);
    for line in layout.lines() {
        assert!(text.is_char_boundary(line.start));
        assert!(text.is_char_boundary(line.end));
        assert!(line.start < line.end);
    }
    assert_eq!(layout.lines()[0].start, 0);
}

#[test]
fn paint_lands_on_reported_baselines() {
    let mut engine = TextEngine::new();
    let mut s = spec();
    s.line_height = LineHeight::Multiplier(1.5);
    // 两行硬换行 + 分数行高：CSS 行盒堆叠与 SkParagraph 内部取整结果不同，
    // 这里验证逐行绘制偏移确实落在报告的基线上。
    let layout = engine.layout("H\nH", &s, None, TextAlign::Left, None);
    assert_eq!(layout.lines().len(), 2);

    let mut surface = skia_safe::surfaces::raster_n32_premul((80, 120)).unwrap();
    let canvas = surface.canvas();
    canvas.clear(skia_safe::Color::new(0x0000_0000));
    layout.paint(canvas, 0.0, 0.0);

    let info = skia_safe::ImageInfo::new_n32_premul((80, 120), None);
    let mut pixels = vec![0u8; 80 * 120 * 4];
    assert!(surface.read_pixels(&info, &mut pixels, 80 * 4, (0, 0)));

    let mut ink_rows: Vec<i32> = Vec::new();
    for y in 0..120i32 {
        let mut max_alpha = 0u8;
        for x in 0..80i32 {
            let i = ((y * 80 + x) * 4) as usize;
            max_alpha = max_alpha.max(pixels[i + 3]);
        }
        if max_alpha > 0 {
            ink_rows.push(y);
        }
    }
    assert!(!ink_rows.is_empty());

    // 每个行块的最后一行像素 = 基线所在像素（"H" 无下伸部，底边即基线）
    let mut block_ends: Vec<i32> = Vec::new();
    for (i, row) in ink_rows.iter().enumerate() {
        let is_last = ink_rows.get(i + 1).map(|next| *next != row + 1).unwrap_or(true);
        if is_last {
            block_ends.push(*row);
        }
    }
    assert_eq!(block_ends.len(), 2, "ink blocks: {block_ends:?}");

    for (line, ink_end) in layout.lines().iter().zip(block_ends.iter()) {
        // "H" 无下伸部：墨迹最后一行像素 + 1 = 实际绘制基线
        let painted_baseline = ink_end + 1;
        let expected = line.baseline.round() as i32;
        assert_eq!(
            painted_baseline, expected,
            "line baseline={} painted={painted_baseline}",
            line.baseline
        );
    }
}

#[test]
fn cache_is_bounded() {
    let mut engine = TextEngine::new();
    let s = spec();
    for i in 0..600 {
        engine.layout(&format!("text {i}"), &s, None, TextAlign::Left, None);
    }
    assert_eq!(engine.cache_len(), 512);
}

#[test]
fn non_finite_style_values_do_not_panic() {
    let mut engine = TextEngine::new();
    let mut s = spec();
    s.size = f32::NAN;
    s.letter_spacing = f32::INFINITY;
    s.line_height = LineHeight::Px(f32::NAN);
    let layout = engine.layout("abc", &s, Some(f32::NAN), TextAlign::Center, None);
    assert!(layout.width().is_finite());
    assert!(layout.height().is_finite());
    assert!(layout.baseline().is_finite());
}

#[test]
fn non_round_weight_is_forwarded() {
    let mut engine = TextEngine::new();
    let mut regular = spec();
    regular.weight = 400;
    let mut semibold = spec();
    semibold.weight = 650;
    let a = engine.layout("Weight 650", &regular, None, TextAlign::Left, None);
    let b = engine.layout("Weight 650", &semibold, None, TextAlign::Left, None);
    assert!(b.width() > a.width(), "400={} 650={}", a.width(), b.width());
}

/// `line-height: normal` 的行盒 = strut ∪ 各行内盒，line gap 全部加在下伸一侧。
///
/// 浏览器实测（Edge headless，Arial）：11px → (10, 2 + 0)；16px → (14, 3 + 1)。
#[test]
fn normal_line_height_adds_line_gap_below_baseline() {
    let mut engine = TextEngine::new();
    let arial = |size: f32| TextStyleSpec {
        families: vec!["Arial".to_string()],
        size,
        line_height: LineHeight::Normal,
        ..spec()
    };
    let small = engine.layout("AA", &arial(11.0), None, TextAlign::Left, None);
    assert!((small.height() - 12.0).abs() < 1e-4, "height={}", small.height());
    assert!((small.baseline() - 10.0).abs() < 1e-4, "baseline={}", small.baseline());
    let large = engine.layout("AA", &arial(16.0), None, TextAlign::Left, None);
    assert!((large.height() - 18.0).abs() < 1e-4, "height={}", large.height());
    assert!((large.baseline() - 14.0).abs() < 1e-4, "baseline={}", large.baseline());
}

/// 回退链与 Blink 一致：字体栈 → 默认字体 → 系统回退。
///
/// 浏览器实测（Edge headless，zh-CN）：11px Arial + 中文 → 行盒 (13, 3)，回退到默认字体
/// Noto Sans SC；DWrite 系统回退给的是微软雅黑 (11, 3)，行盒会矮 1px。
#[test]
fn cjk_fallback_prefers_default_font_over_system_fallback() {
    use skia_safe::font_style::{Slant, Weight, Width as FontWidth};
    use skia_safe::{FontMgr, FontStyle};

    if crate::style::default_font_family() != "Noto Sans SC" {
        return;
    }
    let mgr = FontMgr::new();
    let style = FontStyle::new(Weight::from(400), FontWidth::NORMAL, Slant::Upright);
    if mgr.match_family_style("Noto Sans SC", style).is_none() {
        return;
    }
    let mut engine = TextEngine::new();
    let cjk = TextStyleSpec {
        families: vec!["Arial".to_string()],
        size: 11.0,
        line_height: LineHeight::Normal,
        ..spec()
    };
    let layout = engine.layout("字色", &cjk, None, TextAlign::Left, None);
    assert!((layout.height() - 16.0).abs() < 1e-4, "height={}", layout.height());
    assert!((layout.baseline() - 13.0).abs() < 1e-4, "baseline={}", layout.baseline());
}

/// Blink 系统回退链的硬编码表回归（Chromium `font_fallback_win.cc`）。
///
/// DWrite 的 `matchFamilyStyleCharacter` 与 Blink 的选择并不一致（`▾` DWrite 给
/// Segoe UI Symbol，Blink 用 Cambria Math），所以必须自己走硬编码链。字体缺失时跳过。
#[test]
fn blink_system_fallback_matches_browser_choices() {
    use skia_safe::font_style::{Slant, Weight, Width as FontWidth};
    use skia_safe::{FontMgr, FontStyle};

    use crate::fallback::{self, FallbackContext, HanScript, VariationSelector};

    let mgr = FontMgr::new();
    let style = FontStyle::new(Weight::from(400), FontWidth::NORMAL, Slant::Upright);
    for family in [
        "Cambria Math",
        "Lucida Sans Unicode",
        "Segoe UI Symbol",
        "Segoe UI Emoji",
        "Tahoma",
    ] {
        if mgr.match_family_style(family, style).is_none() {
            return;
        }
    }
    let locale = crate::style::user_locale();
    let ctx = FallbackContext {
        font_mgr: &mgr,
        primary_family: "Arial",
        monospace: false,
        style,
        han_script: HanScript::from_locale(locale),
        locale,
    };
    let expect = |ch: char, want: &str| {
        let got = fallback::resolve(&ctx, ch, VariationSelector::None)
            .map(|font| font.family)
            .unwrap_or_default();
        assert!(
            got.eq_ignore_ascii_case(want),
            "U+{:04X}: got {got:?}, want {want:?}",
            ch as u32
        );
    };
    // 几何图形 / 箭头 / 数学运算符块 → 数学字体。
    expect('\u{25BE}', "Cambria Math");
    expect('\u{21B5}', "Cambria Math");
    expect('\u{2252}', "Cambria Math");
    // 通用标点：脚本没有映射 → plane 兜底 lucida sans unicode。
    expect('\u{2024}', "Lucida Sans Unicode");
    // 文本呈现的 emoji → 单色 emoji 字体；彩色呈现 → Segoe UI Emoji。
    expect('\u{2714}', "Segoe UI Symbol");
    expect('\u{2B50}', "Segoe UI Emoji");
    // 泰文脚本表首项是 Tahoma（DWrite 给 Leelawadee UI）。
    expect('\u{0E01}', "Tahoma");
}

/// 整串宽度与浏览器一致：11px Arial 的「导出 ▾」实测 34.25
/// （导出 22 + 空格 3.06 + `▾` 9.19；DWrite 回退给 Segoe UI Symbol 时是 34.53）。
#[test]
fn fallback_glyph_width_matches_browser() {
    use skia_safe::font_style::{Slant, Weight, Width as FontWidth};
    use skia_safe::{FontMgr, FontStyle};

    if crate::style::default_font_family() != "Noto Sans SC" {
        return;
    }
    let mgr = FontMgr::new();
    let style = FontStyle::new(Weight::from(400), FontWidth::NORMAL, Slant::Upright);
    for family in ["Noto Sans SC", "Cambria Math"] {
        if mgr.match_family_style(family, style).is_none() {
            return;
        }
    }
    let mut engine = TextEngine::new();
    let arial = TextStyleSpec {
        families: vec!["Arial".to_string()],
        size: 11.0,
        line_height: LineHeight::Normal,
        ..spec()
    };
    let layout = engine.layout("导出 ▾", &arial, None, TextAlign::Left, None);
    assert!(
        (layout.width() - 34.25).abs() < 0.01,
        "width={}",
        layout.width()
    );
}

#[test]
fn align_offsets_are_applied() {
    let mut engine = TextEngine::new();
    let s = spec();
    let left = engine.layout("Hi", &s, Some(200.0), TextAlign::Left, None);
    let center = engine.layout("Hi", &s, Some(200.0), TextAlign::Center, None);
    let right = engine.layout("Hi", &s, Some(200.0), TextAlign::Right, None);
    assert_eq!(left.width(), center.width());
    assert_eq!(left.width(), right.width());
    // 对齐只影响绘制偏移，不影响度量
    assert_eq!(left.lines()[0].top, center.lines()[0].top);
}
