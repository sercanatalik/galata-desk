//! How figures and times are written: amounts as galata-markets states them,
//! grouped and signed, never recomputed through a float.

/// A decimal amount in US dollars as served (`"-1234.5"`), written with a
/// sign, thousands separators and two places: `-$1,234.50`. Text that is no
/// decimal is written as it came.
pub fn usd(text: &str, signed: bool) -> String {
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let plain = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !plain(whole) || !(fraction.is_empty() || plain(fraction)) {
        return text.to_string();
    }
    // Two places, rounded half away from zero on the third.
    let mut cents: Vec<u8> = fraction.bytes().take(2).map(|b| b - b'0').collect();
    cents.resize(2, 0);
    let mut whole: Vec<u8> = whole.bytes().map(|b| b - b'0').collect();
    if fraction.as_bytes().get(2).is_some_and(|b| *b >= b'5') {
        let mut i = 2 + whole.len();
        loop {
            if i == 0 {
                whole.insert(0, 1);
                break;
            }
            i -= 1;
            let digit = if i >= whole.len() {
                &mut cents[i - whole.len()]
            } else {
                &mut whole[i]
            };
            if *digit == 9 {
                *digit = 0;
            } else {
                *digit += 1;
                break;
            }
        }
    }
    let first = whole
        .iter()
        .position(|d| *d != 0)
        .unwrap_or(whole.len() - 1);
    let whole = &whole[first..];
    let mut grouped = String::new();
    for (i, d) in whole.iter().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push((b'0' + d) as char);
    }
    let zero = whole.iter().all(|d| *d == 0) && cents.iter().all(|d| *d == 0);
    let sign = match (zero, negative, signed) {
        (true, _, _) => "",
        (_, true, _) => "-",
        (_, false, true) => "+",
        (_, false, false) => "",
    };
    format!("{sign}${grouped}.{}{}", cents[0], cents[1])
}

/// The sign of a decimal amount as served: -1, 0 or 1.
pub fn sign(text: &str) -> i32 {
    let zero = !text.bytes().any(|b| (b'1'..=b'9').contains(&b));
    match (zero, text.starts_with('-')) {
        (true, _) => 0,
        (_, true) => -1,
        _ => 1,
    }
}

/// How long ago a time was, in words: `12 s ago`, `4 min ago`, `3 h ago`,
/// `2 d ago`.
pub fn ago(at_micros: i64, now_ms: u64) -> String {
    let seconds = (now_ms as i64 - at_micros / 1_000).max(0) / 1_000;
    match seconds {
        s if s < 60 => format!("{s} s ago"),
        s if s < 3_600 => format!("{} min ago", s / 60),
        s if s < 86_400 => format!("{} h ago", s / 3_600),
        s => format!("{} d ago", s / 86_400),
    }
}

/// A count, grouped: `1,204`.
pub fn count(n: u64) -> String {
    let text = n.to_string();
    let mut out = String::new();
    for (i, c) in text.chars().enumerate() {
        if i > 0 && (text.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A counter's name as a label: `stuck_cancels` is `Stuck cancels`.
pub fn counter_label(name: &str) -> String {
    let words = name.replace(['_', '-'], " ");
    let mut chars = words.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_amount_is_grouped_signed_and_rounded_to_cents() {
        assert_eq!(usd("1234.5", false), "$1,234.50");
        assert_eq!(usd("-1234.5", true), "-$1,234.50");
        assert_eq!(usd("12.5", true), "+$12.50");
        assert_eq!(usd("0", true), "$0.00");
        assert_eq!(usd("-0.001", true), "$0.00", "a rounded zero has no sign");
        assert_eq!(usd("0.005", false), "$0.01");
        assert_eq!(usd("999.995", false), "$1,000.00");
        assert_eq!(usd("1000000", false), "$1,000,000.00");
        assert_eq!(usd("-0.025", true), "-$0.03");
        assert_eq!(usd("n/a", true), "n/a");
    }

    #[test]
    fn a_sign_is_read_from_the_text() {
        assert_eq!(sign("12.5"), 1);
        assert_eq!(sign("-0.5"), -1);
        assert_eq!(sign("0.00"), 0);
        assert_eq!(sign("-0"), 0);
    }

    #[test]
    fn times_counts_and_counter_names_read_plainly() {
        let now = 1_000_000_000;
        assert_eq!(ago((now as i64 - 12_000) * 1_000, now), "12 s ago");
        assert_eq!(ago((now as i64 - 240_000) * 1_000, now), "4 min ago");
        assert_eq!(ago((now as i64 - 3 * 3_600_000) * 1_000, now), "3 h ago");
        assert_eq!(ago((now as i64 - 2 * 86_400_000) * 1_000, now), "2 d ago");
        assert_eq!(count(1204), "1,204");
        assert_eq!(count(7), "7");
        assert_eq!(counter_label("stuck_cancels"), "Stuck cancels");
        assert_eq!(counter_label("stops"), "Stops");
    }
}
