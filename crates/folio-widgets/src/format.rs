//! 格式化：等价原版 `Folio.format.*`（`price` / `money` / `ctx` / `bytes` / `ago`）。
//!
//! 逐条照抄 `reference/folio.js` 的语义，**包括它的边界行为**：
//!
//! - `toFixed` 的进位规则是「并列时取较大的 n」（正数即远离零，负数即靠近零）；
//! - `price` / `ctx` 用 `replace(/\.?0+$/, '')` 去尾零——它对**没有小数点**的整数串
//!   同样会吃掉尾部的 0（`"100"` → `"1"`），这是原版的行为，这里 1:1 保留；
//! - `money` 走 `toLocaleString('zh-CN')`：千分位 `,`、小数点 `.`、并列时远离零进位；
//! - 非有限数：`price` 返回 `—`，其余按 `Number(v) || 0` 退化成 0。

/// JS `Number.prototype.toFixed(digits)` 的等价实现。
///
/// 规则（ECMA-262 `Number.prototype.toFixed`）：取使 `n / 10^digits − x` 最接近 0 的整数 `n`，
/// 有两个候选时取**较大**的 `n`。
///
/// 判定用的是 `x` 的**精确十进制展开**（双精度的精确值），不是 `x * 10^digits` 的浮点积——
/// 后者会把 `1.45` 乘成 `14.5` 从而误判成并列。
pub fn to_fixed(value: f64, digits: usize) -> String {
    fixed(value, digits, TieBreak::Larger)
}

/// 并列时远离零进位（`Intl.NumberFormat` 默认的 `halfExpand`）。
fn to_fixed_expand(value: f64, digits: usize) -> String {
    fixed(value, digits, TieBreak::AwayFromZero)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TieBreak {
    /// `toFixed`：并列取较大的 n。
    Larger,
    /// `halfExpand`：并列远离零。
    AwayFromZero,
}

fn fixed(value: f64, digits: usize, tie: TieBreak) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    // JS `toFixed` 只接受 0–100 位。
    let digits = digits.min(100);
    let negative = value < 0.0;
    let scaled = scaled_digits(value.abs(), digits, tie, negative);
    assemble(negative, &scaled, digits)
}

/// 把 `magnitude` 的精确十进制展开在第 `digits` 位后取整，返回放大后的无符号整数串。
///
/// `negative` 只影响并列时的方向：`toFixed` 取「较大的 n」，负数时即靠近零。
fn scaled_digits(magnitude: f64, digits: usize, tie: TieBreak, negative: bool) -> String {
    if magnitude == 0.0 {
        return "0".to_string();
    }
    let exact = format!("{:.*}", exact_precision(magnitude, digits), magnitude);
    let (integer, fraction) = exact.split_once('.').unwrap_or((exact.as_str(), ""));
    let fraction = fraction.as_bytes();
    let kept = fraction.len().min(digits);
    let mut scaled: Vec<u8> = integer.bytes().collect();
    scaled.extend_from_slice(&fraction[..kept]);
    scaled.extend(std::iter::repeat_n(b'0', digits - kept));
    let rest = &fraction[kept..];
    let round_up = match rest.first() {
        None => false,
        Some(&first) => {
            if first > b'5' {
                true
            } else if first < b'5' {
                false
            } else if rest[1..].iter().all(|&byte| byte == b'0') {
                match tie {
                    TieBreak::AwayFromZero => true,
                    TieBreak::Larger => !negative,
                }
            } else {
                true
            }
        }
    };
    if round_up {
        increment(&mut scaled);
    }
    scaled.iter().map(|&byte| byte as char).collect()
}

/// 精确展开 `magnitude` 所需的小数位数（双精度的小数展开是有限的）。
///
/// `x = M × 2^e`（`M` 是 53 位整数），小数位数不超过 `max(0, -e)`；
/// 再留 2 位余量，并至少覆盖 `digits + 2`。
fn exact_precision(magnitude: f64, digits: usize) -> usize {
    let bits = magnitude.to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i32;
    let exponent = if biased == 0 { -1074 } else { biased - 1075 };
    let needed = usize::try_from((-exponent).max(0)).unwrap_or(0) + 2;
    needed.max(digits + 2).min(1200)
}

/// 十进制串加一（带进位）。
fn increment(digits: &mut Vec<u8>) {
    let mut carry = true;
    for byte in digits.iter_mut().rev() {
        if !carry {
            break;
        }
        if *byte == b'9' {
            *byte = b'0';
        } else {
            *byte += 1;
            carry = false;
        }
    }
    if carry {
        digits.insert(0, b'1');
    }
}

/// 把放大后的整数串按 `digits` 插回小数点。
fn assemble(negative: bool, digits_text: &str, digits: usize) -> String {
    let mut out = String::new();
    // `-0.00` 这类结果 JS 仍带负号（`toFixed` 保留符号）。
    if negative {
        out.push('-');
    }
    if digits == 0 {
        out.push_str(digits_text);
        return out;
    }
    if digits_text.len() <= digits {
        out.push_str("0.");
        out.extend(std::iter::repeat_n('0', digits - digits_text.len()));
        out.push_str(digits_text);
    } else {
        let split = digits_text.len() - digits;
        out.push_str(&digits_text[..split]);
        out.push('.');
        out.push_str(&digits_text[split..]);
    }
    out
}

/// 等价 JS 的 `String.prototype.replace(/\.?0+$/, '')`：
/// 从左到右找第一个「可选小数点 + 一串 0 直到结尾」的匹配并删掉。
pub(crate) fn strip_trailing_zeros(text: &str) -> String {
    for start in 0..=text.len() {
        if !text.is_char_boundary(start) {
            continue;
        }
        let rest = &text[start..];
        let zeros = rest.strip_prefix('.').unwrap_or(rest);
        if !zeros.is_empty() && zeros.bytes().all(|byte| byte == b'0') {
            return text[..start].to_string();
        }
    }
    text.to_string()
}

/// 等价 JS 的 `String(n)`（只覆盖本库用得到的范围）。
fn number_to_string(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if value == 0.0 {
        return "0".to_string();
    }
    let magnitude = value.abs();
    if (1e21..).contains(&magnitude) || magnitude < 1e-6 {
        return exponential(value);
    }
    if value.fract() == 0.0 {
        return format!("{value:.0}");
    }
    format!("{value}")
}

/// JS 的指数形式（`1e+21` / `1.5e-7`）。
fn exponential(value: f64) -> String {
    let raw = format!("{value:e}");
    let (mantissa, exponent) = raw.split_once('e').unwrap_or((raw.as_str(), "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if exponent >= 0 {
        format!("{mantissa}e+{exponent}")
    } else {
        format!("{mantissa}e{exponent}")
    }
}

/// `Folio.format.price`：12.3 → `"12.3"`；12.0 → `"12"`；最多 3 位小数。
///
/// 非有限数返回 `—`；`>= 100` 保留 2 位小数，否则保留 3 位再去尾零。
pub fn price(value: f64) -> String {
    if !value.is_finite() {
        return "—".to_string();
    }
    if value >= 100.0 {
        strip_trailing_zeros(&to_fixed(value, 2))
    } else {
        let trimmed = to_fixed(value, 3);
        let without_zeros = trimmed.trim_end_matches('0').to_string();
        without_zeros.trim_end_matches('.').to_string()
    }
}

/// `Folio.format.money`：千分位金额（默认 2 位小数）。
pub fn money(value: f64, digits: usize) -> String {
    // `Number(v) || 0`：NaN / 0 / -0 都退化成 0。
    let number = if value.is_nan() || value == 0.0 { 0.0 } else { value };
    if number.is_infinite() {
        return if number > 0.0 { "∞" } else { "-∞" }.to_string();
    }
    let fixed = to_fixed_expand(number, digits);
    let (sign, rest) = match fixed.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", fixed.as_str()),
    };
    let (integer, fraction) = match rest.split_once('.') {
        Some((integer, fraction)) => (integer, Some(fraction)),
        None => (rest, None),
    };
    let mut grouped = String::new();
    for (index, ch) in integer.chars().enumerate() {
        if index > 0 && (integer.chars().count() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    match fraction {
        Some(fraction) => format!("{sign}{grouped}.{fraction}"),
        None => format!("{sign}{grouped}"),
    }
}

/// `Folio.format.ctx`：1000000 → `"1M"`；128000 → `"128K"`。
pub fn ctx(value: f64) -> String {
    let number = if value.is_nan() || value == 0.0 { 0.0 } else { value };
    if number >= 1e6 {
        let digits = if number % 1e6 == 0.0 { 0 } else { 2 };
        return format!("{}M", strip_trailing_zeros(&to_fixed(number / 1e6, digits)));
    }
    if number >= 1e3 {
        let digits = if number % 1e3 == 0.0 { 0 } else { 1 };
        return format!("{}K", strip_trailing_zeros(&to_fixed(number / 1e3, digits)));
    }
    number_to_string(number)
}

/// `Folio.format.bytes`：1536 → `"1.5 KB"`。
pub fn bytes(value: f64, digits: usize) -> String {
    let mut number = if value.is_nan() || value == 0.0 { 0.0 } else { value };
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut index = 0usize;
    while number >= 1024.0 && index < UNITS.len() - 1 {
        number /= 1024.0;
        index += 1;
    }
    let text = if index == 0 {
        number_to_string(number)
    } else {
        to_fixed(number, digits)
    };
    format!("{text} {}", UNITS[index])
}

/// `Folio.format.ago`：刚刚 / 3 分钟前 / 2 小时前 / 2 天前 / 日期（`zh-CN` 的 `2026/12/10`）。
///
/// `ts_ms` / `now_ms` 是毫秒时间戳；`utc_offset_minutes` 是本地时区相对 UTC 的分钟偏移
/// （JS 的 `toLocaleDateString` 按本地时区取日期）。
pub fn ago(ts_ms: f64, now_ms: f64, utc_offset_minutes: i32) -> String {
    let diff = (now_ms - ts_ms) / 1000.0;
    if diff.is_nan() {
        return "Invalid Date".to_string();
    }
    if diff < 60.0 {
        return "刚刚".to_string();
    }
    if diff < 3600.0 {
        return format!("{} 分钟前", (diff / 60.0).floor());
    }
    if diff < 86400.0 {
        return format!("{} 小时前", (diff / 3600.0).floor());
    }
    if diff < 86400.0 * 7.0 {
        return format!("{} 天前", (diff / 86400.0).floor());
    }
    if !ts_ms.is_finite() {
        return "Invalid Date".to_string();
    }
    let local_ms = ts_ms + f64::from(utc_offset_minutes) * 60_000.0;
    let days = (local_ms / 86_400_000.0).floor() as i64;
    let (year, month, day) = civil_from_days(days);
    format!("{year}/{month}/{day}")
}

/// 由「距 1970-01-01 的天数」求公历年月日（Howard Hinnant 的 `civil_from_days`）。
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_fixed_matches_javascript() {
        assert_eq!(to_fixed(12.345, 2), "12.35");
        assert_eq!(to_fixed(1.005, 2), "1.00");
        assert_eq!(to_fixed(1.45, 1), "1.4");
        assert_eq!(to_fixed(0.5, 0), "1");
        assert_eq!(to_fixed(-1.5, 0), "-1");
        assert_eq!(to_fixed(0.0, 2), "0.00");
        assert_eq!(to_fixed(1.0, 3), "1.000");
        assert_eq!(to_fixed(0.0001, 2), "0.00");
    }

    #[test]
    fn strip_trailing_zeros_matches_regex() {
        assert_eq!(strip_trailing_zeros("100.00"), "100");
        assert_eq!(strip_trailing_zeros("12.30"), "12.3");
        assert_eq!(strip_trailing_zeros("100"), "1");
        assert_eq!(strip_trailing_zeros("1"), "1");
        assert_eq!(strip_trailing_zeros("0.00"), "0");
        assert_eq!(strip_trailing_zeros("12.34"), "12.34");
    }

    #[test]
    fn price_matches_javascript() {
        assert_eq!(price(12.3), "12.3");
        assert_eq!(price(12.0), "12");
        assert_eq!(price(100.0), "100");
        assert_eq!(price(123.456), "123.46");
        assert_eq!(price(0.0), "0");
        assert_eq!(price(f64::NAN), "—");
        assert_eq!(price(f64::INFINITY), "—");
    }

    #[test]
    fn money_matches_zh_cn_locale() {
        assert_eq!(money(1234.5, 2), "1,234.50");
        assert_eq!(money(1_234_567.89, 2), "1,234,567.89");
        assert_eq!(money(-1234.5, 2), "-1,234.50");
        assert_eq!(money(0.0, 2), "0.00");
        assert_eq!(money(f64::NAN, 2), "0.00");
        assert_eq!(money(999.999, 2), "1,000.00");
        assert_eq!(money(12.0, 0), "12");
    }

    #[test]
    fn ctx_matches_javascript() {
        assert_eq!(ctx(1_000_000.0), "1M");
        assert_eq!(ctx(1_500_000.0), "1.5M");
        assert_eq!(ctx(128_000.0), "128K");
        assert_eq!(ctx(1_200.0), "1.2K");
        assert_eq!(ctx(999.0), "999");
        assert_eq!(ctx(0.0), "0");
    }

    #[test]
    fn bytes_matches_javascript() {
        assert_eq!(bytes(1536.0, 1), "1.5 KB");
        assert_eq!(bytes(512.0, 1), "512 B");
        assert_eq!(bytes(1024.0, 1), "1.0 KB");
        assert_eq!(bytes(0.0, 1), "0 B");
        assert_eq!(bytes(1_288_490.0, 1), "1.2 MB");
    }

    #[test]
    fn ago_matches_javascript() {
        let now = 1_800_000_000_000.0;
        assert_eq!(ago(now - 30_000.0, now, 0), "刚刚");
        assert_eq!(ago(now - 180_000.0, now, 0), "3 分钟前");
        assert_eq!(ago(now - 7_200_000.0, now, 0), "2 小时前");
        assert_eq!(ago(now - 172_800_000.0, now, 0), "2 天前");
        assert_eq!(ago(0.0, now, 0), "1970/1/1");
        assert_eq!(ago(f64::NAN, now, 0), "Invalid Date");
    }
}
