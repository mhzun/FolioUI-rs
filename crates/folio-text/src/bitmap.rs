//! 内嵌点阵（EBLC / EBDT）度量。
//!
//! Cambria、Cambria Math、SimSun 这类字体自带内嵌点阵 strike。Blink（经 DWrite / Skia）
//! 在 `floor(字号)` 命中某个 strike 的 ppem 时改用点阵度量：每个字形的 advance 变成
//! 「设计宽度 × round(字号) / upem」四舍五入后的整数（合成粗体再 +1），
//! kerning 与字距照旧叠加。不带点阵的字体（Segoe UI、Consolas 等）始终用线性设计度量。
//!
//! 校准来源：`fixtures/text-calib.html`（13px 按钮文本）与 `fixtures/text-calib2.html`
//! （字号 × 字重网格、边界字号、逐字形）。例如 Cambria Math 的 ▾（U+25BE）：
//! 13px / 400 → 11，13px / 600 → 12，13.9px → 12，14px → 11.6963（未命中 strike）。

use skia_safe::{Font, Typeface};

/// EBLC 表里列出的 strike ppem（升序去重）。表结构见 OpenType 规范 `EBLC`。
pub(crate) fn strike_ppems(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 8 {
        return None;
    }
    let num_sizes = u32::from_be_bytes([data[4], data[5], data[6], data[7]]) as usize;
    let mut ppems: Vec<u8> = Vec::new();
    // 每个 BitmapSizeTable 48 字节，ppemX 在 +44。
    for index in 0..num_sizes.min(64) {
        let record = 8 + index * 48;
        if record + 48 > data.len() {
            break;
        }
        let ppem = data[record + 44];
        if ppem > 0 && !ppems.contains(&ppem) {
            ppems.push(ppem);
        }
    }
    ppems.sort_unstable();
    (!ppems.is_empty()).then_some(ppems)
}

/// 字号是否命中点阵 strike：判定用 `floor(字号)`（13.9px 命中 13，14.6px 不命中 15）。
pub(crate) fn hits_strike(ppems: &[u8], size: f32) -> bool {
    if size <= 0.0 {
        return false;
    }
    ppems.contains(&(size.floor() as u8))
}

/// 点阵度量下的宽度修正量：`Blink advance − Skia advance`（px）。
///
/// - 度量 ppem = `round(字号)`（四舍五入：12.5 → 13，13.5 → 14）。
/// - 设计宽度取自 `units_face`：合成粗体时用常规体（Blink 的点阵粗体 = 常规体整数 advance + 1）。
pub(crate) fn width_correction(face: &Typeface, units_face: Option<&Typeface>, size: f32, text: &str) -> f32 {
    let Some(upem) = face.units_per_em() else {
        return 0.0;
    };
    let upem = upem as f32;
    if upem <= 0.0 || size <= 0.0 {
        return 0.0;
    }
    let ppem = (size + 0.5).floor();
    let synthetic_bold = units_face.is_some() && face.is_synthetic_bold();
    let design_font = Font::new(units_face.unwrap_or(face).clone(), upem);
    let actual_font = Font::new(face.clone(), size);
    let mut glyphs = [0u16; 8];
    let mut units = [0.0f32; 8];
    let mut pixels = [0.0f32; 8];
    let mut total = 0.0f32;
    for ch in text.chars() {
        let mut utf8 = [0u8; 4];
        let encoded = ch.encode_utf8(&mut utf8);
        let count = face.text_to_glyphs(&*encoded, &mut glyphs);
        if count == 0 {
            continue;
        }
        design_font.get_widths(&glyphs[..count], &mut units[..count]);
        actual_font.get_widths(&glyphs[..count], &mut pixels[..count]);
        for index in 0..count {
            let hinted = (units[index] * ppem / upem).round() + if synthetic_bold { 1.0 } else { 0.0 };
            total += hinted - pixels[index];
        }
    }
    total
}
