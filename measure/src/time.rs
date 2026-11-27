//! Shape checks for dates and timestamps (no clock, no time zone database).

fn digits(s: &[u8]) -> Option<u32> {
    if s.is_empty() || !s.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(s.iter().fold(0, |acc, d| acc * 10 + u32::from(d - b'0')))
}

/// `YYYY-MM-DD`.
pub fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    matches!(
        (digits(&b[0..4]), digits(&b[5..7]), digits(&b[8..10])),
        (Some(_), Some(m), Some(d)) if (1..=12).contains(&m) && (1..=31).contains(&d)
    )
}

/// RFC 3339 timestamp: `YYYY-MM-DDTHH:MM:SS[.frac](Z|+HH:MM|-HH:MM)`.
pub fn is_timestamp(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() < 20 || !is_date(&s[..10]) || !(b[10] == b'T' || b[10] == b't') {
        return false;
    }
    if b[13] != b':' || b[16] != b':' {
        return false;
    }
    let ok_clock = matches!(
        (digits(&b[11..13]), digits(&b[14..16]), digits(&b[17..19])),
        (Some(h), Some(m), Some(sec)) if h < 24 && m < 60 && sec <= 60
    );
    if !ok_clock {
        return false;
    }
    let mut rest = &b[19..];
    if rest.first() == Some(&b'.') {
        let n = rest[1..].iter().take_while(|c| c.is_ascii_digit()).count();
        if n == 0 {
            return false;
        }
        rest = &rest[1 + n..];
    }
    match rest {
        [b'Z' | b'z'] => true,
        [b'+' | b'-', h1, h2, b':', m1, m2] => matches!(
            (digits(&[*h1, *h2]), digits(&[*m1, *m2])),
            (Some(h), Some(m)) if h < 24 && m < 60
        ),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert!(is_date("2026-11-27"));
        assert!(!is_date("2026-13-01"));
        assert!(!is_date("2026-1-01"));
        assert!(!is_date("27/11/2026"));
    }

    #[test]
    fn timestamps() {
        assert!(is_timestamp("2026-11-27T18:02:11Z"));
        assert!(is_timestamp("2026-11-27T18:02:11.250Z"));
        assert!(is_timestamp("2026-11-27T18:02:11+01:00"));
        assert!(!is_timestamp("2026-11-27 18:02:11Z"));
        assert!(!is_timestamp("2026-11-27T18:02:11"));
        assert!(!is_timestamp("2026-11-27T25:02:11Z"));
        assert!(!is_timestamp("2026-11-27T18:02:11.Z"));
    }
}
