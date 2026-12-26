//! 近似 UAX#29 的字素簇边界（不引入额外依赖）。
//!
//! 覆盖常用场景：组合用符号、变体选择符、ZWJ 序列、区域指示符对、谚文字母。
//! 未覆盖的脚本按码点切分——省略号截断时最多多切一刀，不会产生非法 UTF-8。

/// 返回字素簇起始下标（字节），升序，首项恒为 `0`，末项为 `s.len()`。
pub(crate) fn grapheme_boundaries(s: &str) -> Vec<usize> {
    let mut out = vec![0usize];
    let mut prev: Option<char> = None;
    let mut prev_ri = false;
    let mut ri_run = 0usize;
    for (i, c) in s.char_indices() {
        if i == 0 {
            prev = Some(c);
            prev_ri = is_regional_indicator(c);
            ri_run = usize::from(prev_ri);
            continue;
        }
        let boundary = match prev {
            Some(p) => !joins(p, c, prev_ri, ri_run),
            None => true,
        };
        if boundary {
            out.push(i);
            prev_ri = is_regional_indicator(c);
            ri_run = usize::from(prev_ri);
        } else if is_regional_indicator(c) {
            ri_run += 1;
        } else {
            prev_ri = false;
            ri_run = 0;
        }
        prev = Some(c);
    }
    if s.is_empty() {
        return out;
    }
    let last = out[out.len() - 1];
    if last != s.len() {
        out.push(s.len());
    }
    out
}

/// `prev` 与 `c` 之间是否不切分。
fn joins(prev: char, c: char, prev_ri: bool, ri_run: usize) -> bool {
    // GB3: CR × LF
    if prev == '\r' && c == '\n' {
        return true;
    }
    // GB9 / GB9a: × (Extend | ZWJ | SpacingMark)
    if is_extend(c) || is_spacing_mark(c) {
        return true;
    }
    // GB11: ZWJ × Extended_Pictographic
    if prev == '\u{200D}' {
        return true;
    }
    // GB12/GB13: 区域指示符成对
    if prev_ri && is_regional_indicator(c) && ri_run % 2 == 1 {
        return true;
    }
    // GB6/GB7/GB8: 谚文
    if is_hangul_l(prev) && (is_hangul_l(c) || is_hangul_v(c) || is_hangul_lv(c) || is_hangul_lvt(c)) {
        return true;
    }
    if (is_hangul_lv(prev) || is_hangul_v(prev)) && (is_hangul_v(c) || is_hangul_t(c)) {
        return true;
    }
    if (is_hangul_lvt(prev) || is_hangul_t(prev)) && is_hangul_t(c) {
        return true;
    }
    // GB9b: Prepend ×
    if is_prepend(prev) {
        return true;
    }
    false
}

fn is_extend(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F
        | 0x0483..=0x0489
        | 0x0591..=0x05BD
        | 0x0610..=0x061A
        | 0x064B..=0x065F
        | 0x0670
        | 0x06D6..=0x06DC
        | 0x06DF..=0x06E4
        | 0x06E7..=0x06E8
        | 0x06EA..=0x06ED
        | 0x0711
        | 0x0730..=0x074A
        | 0x07A6..=0x07B0
        | 0x07EB..=0x07F3
        | 0x0816..=0x0819
        | 0x081B..=0x0823
        | 0x0825..=0x0827
        | 0x0829..=0x082D
        | 0x0E31
        | 0x0E34..=0x0E3A
        | 0x0E47..=0x0E4E
        | 0x0EB1
        | 0x0EB4..=0x0EB9
        | 0x0EBB..=0x0EBC
        | 0x0EC8..=0x0ECD
        | 0x1AB0..=0x1AFF
        | 0x1DC0..=0x1DFF
        | 0x200C
        | 0x200D
        | 0x20D0..=0x20F0
        | 0x3099..=0x309A
        | 0xFE00..=0xFE0F
        | 0xFE20..=0xFE2F
        | 0x1F3FB..=0x1F3FF
        | 0xE0100..=0xE01EF
    )
}

fn is_spacing_mark(c: char) -> bool {
    matches!(c as u32,
        0x0903 | 0x093B | 0x093E..=0x0940 | 0x0949..=0x094C | 0x094E..=0x094F
        | 0x0982..=0x0983 | 0x09BF | 0x09C0..=0x09C4 | 0x09C7..=0x09C8
        | 0x09CB..=0x09CC | 0x0A03 | 0x0A3E..=0x0A40 | 0x0A83
        | 0x0ABE..=0x0AC0 | 0x0AC9 | 0x0ACB..=0x0ACC | 0x0B03 | 0x0BBE
        | 0x0BC0 | 0x0BCA | 0x0BCB | 0x0C03 | 0x0C3E..=0x0C40 | 0x0C44..=0x0C48
        | 0x0CCB..=0x0CCC | 0x0D03 | 0x0D3E..=0x0D40 | 0x0D46..=0x0D48
        | 0x0DCF..=0x0DD1 | 0x0DD8..=0x0DDF | 0x1B04 | 0x1B35 | 0x1B3B
        | 0x1B3D..=0x1B41 | 0x1B43..=0x1B44
    )
}

fn is_prepend(c: char) -> bool {
    matches!(c as u32, 0x0600..=0x0605 | 0x06DD | 0x070F | 0x08E2 | 0x110BD)
}

fn is_regional_indicator(c: char) -> bool {
    matches!(c as u32, 0x1F1E6..=0x1F1FF)
}

fn is_hangul_l(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x115F | 0xA960..=0xA97C)
}

fn is_hangul_v(c: char) -> bool {
    matches!(c as u32, 0x1160..=0x11A7 | 0xD7B0..=0xD7C6)
}

fn is_hangul_t(c: char) -> bool {
    matches!(c as u32, 0x11A8..=0x11FF | 0xD7CB..=0xD7FB)
}

fn is_hangul_lv(c: char) -> bool {
    matches!(c as u32, 0xAC00..=0xD7A3) && (c as u32 - 0xAC00).is_multiple_of(28)
}

fn is_hangul_lvt(c: char) -> bool {
    matches!(c as u32, 0xAC00..=0xD7A3) && !(c as u32 - 0xAC00).is_multiple_of(28)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_boundaries() {
        assert_eq!(grapheme_boundaries("abc"), vec![0, 1, 2, 3]);
        assert_eq!(grapheme_boundaries(""), vec![0]);
    }

    #[test]
    fn combining_marks_stay_with_base() {
        // e + U+0301
        let s = "ae\u{301}b";
        assert_eq!(grapheme_boundaries(s), vec![0, 1, 4, 5]);
    }

    #[test]
    fn zwj_sequence_stays_together() {
        let s = "a\u{1F468}\u{200D}\u{1F469}b";
        let b = grapheme_boundaries(s);
        assert_eq!(b, vec![0, 1, 12, 13]);
    }

    #[test]
    fn regional_indicators_pair_up() {
        let s = "\u{1F1E8}\u{1F1F3}\u{1F1FA}";
        let b = grapheme_boundaries(s);
        assert_eq!(b, vec![0, 8, 12]);
    }
}
