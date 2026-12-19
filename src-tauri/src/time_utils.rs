//! Shared timestamp text helpers.
//!
//! Stored database timestamps use the canonical whole-second space form
//! `YYYY-MM-DD HH:MM:SS`; explicit UTC RFC3339 stamps use `+00:00` (never `Z`)
//! unless a caller deliberately writes the `Z` form itself.

use jiff::civil;
use jiff::tz::TimeZone;

const DB_TS_FORMAT: &str = "%Y-%m-%d %H:%M:%S";
const BARE_T_TS_FORMAT: &str = "%Y-%m-%dT%H:%M:%S";
const TIMESTAMP_DIGIT_POSITIONS: [usize; 14] = [0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18];

fn has_timestamp_digits(bytes: &[u8]) -> bool {
    TIMESTAMP_DIGIT_POSITIONS
        .iter()
        .all(|&index| bytes[index].is_ascii_digit())
}

/// Format a civil datetime for canonical database storage (`YYYY-MM-DD HH:MM:SS`).
pub(crate) fn format_db_timestamp(dt: civil::DateTime) -> String {
    dt.strftime(DB_TS_FORMAT).to_string()
}

fn parse_canonical_timestamp(s: &str, separator: u8, format: &str) -> Option<civil::DateTime> {
    let bytes = s.as_bytes();
    if s.len() != 19
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != separator
        || bytes[13] != b':'
        || bytes[16] != b':'
        || bytes[17] > b'5'
        || !has_timestamp_digits(bytes)
    {
        return None;
    }
    civil::DateTime::strptime(format, s).ok()
}

/// Parse a canonical database timestamp (`YYYY-MM-DD HH:MM:SS`).
///
/// Jiff's numeric directives tolerate leading whitespace/signs and literal
/// separators tolerate whitespace, so the exact byte layout and ASCII digits
/// are checked first to keep malformed strings rejected.
pub(crate) fn parse_db_timestamp(s: &str) -> Option<civil::DateTime> {
    parse_canonical_timestamp(s, b' ', DB_TS_FORMAT)
}

/// Parse a legacy bare-T contract timestamp (`YYYY-MM-DDTHH:MM:SS`).
pub(crate) fn parse_bare_t_timestamp(s: &str) -> Option<civil::DateTime> {
    parse_canonical_timestamp(s, b'T', BARE_T_TS_FORMAT)
}

fn take_one_or_two_digits(bytes: &[u8], pos: usize) -> Option<(u32, usize)> {
    let mut count = 0;
    let mut value = 0;
    while count < 2 {
        let Some(&byte) = bytes.get(pos + count) else {
            break;
        };
        if !byte.is_ascii_digit() {
            break;
        }
        value = value * 10 + u32::from(byte - b'0');
        count += 1;
    }
    (count > 0).then_some((value, pos + count))
}

fn take_four_digits(bytes: &[u8], pos: usize) -> Option<usize> {
    if pos + 4 > bytes.len() || !bytes[pos..pos + 4].iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(pos + 4)
}

/// Validate a strict `M[M]/D[D]/YYYY` date token (four-digit year required).
pub(crate) fn has_strict_date_mdy(s: &str) -> bool {
    let bytes = s.as_bytes();
    let Some((_, pos)) = take_one_or_two_digits(bytes, 0) else {
        return false;
    };
    if bytes.get(pos) != Some(&b'/') {
        return false;
    }
    let Some((_, pos)) = take_one_or_two_digits(bytes, pos + 1) else {
        return false;
    };
    if bytes.get(pos) != Some(&b'/') {
        return false;
    }
    take_four_digits(bytes, pos + 1) == Some(bytes.len())
}

/// Validate a strict `YYYY-M[M]-D[D]` date token (four-digit year required).
pub(crate) fn has_strict_date_iso(s: &str) -> bool {
    let bytes = s.as_bytes();
    let Some(pos) = take_four_digits(bytes, 0) else {
        return false;
    };
    if bytes.get(pos) != Some(&b'-') {
        return false;
    }
    let Some((_, pos)) = take_one_or_two_digits(bytes, pos + 1) else {
        return false;
    };
    if bytes.get(pos) != Some(&b'-') {
        return false;
    }
    let Some((_, pos)) = take_one_or_two_digits(bytes, pos + 1) else {
        return false;
    };
    pos == bytes.len()
}

/// Validate a strict `H[H]:M[M]:S[S]` time token (seconds <= 59).
pub(crate) fn has_strict_time_hms(s: &str) -> bool {
    let bytes = s.as_bytes();
    let Some((_, pos)) = take_one_or_two_digits(bytes, 0) else {
        return false;
    };
    if bytes.get(pos) != Some(&b':') {
        return false;
    }
    let Some((_, pos)) = take_one_or_two_digits(bytes, pos + 1) else {
        return false;
    };
    if bytes.get(pos) != Some(&b':') {
        return false;
    }
    let Some((second, pos)) = take_one_or_two_digits(bytes, pos + 1) else {
        return false;
    };
    pos == bytes.len() && second <= 59
}

/// Reject layouts where Jiff's numeric directives would silently skip padded
/// whitespace or optional signs (for example `2026- 1-18 12:10:00` or
/// `+026-11-18 12:10:00`). Separators must sit directly between ASCII digits;
/// a literal space is allowed only as a single date/time or meridian separator.
pub(crate) fn has_strict_numeric_layout(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let mut digit_run = 0;
    for &byte in bytes {
        if byte.is_ascii_digit() {
            digit_run += 1;
        } else {
            if digit_run != 0 && digit_run != 1 && digit_run != 2 && digit_run != 4 {
                return false;
            }
            digit_run = 0;
        }
    }
    if digit_run != 0 && digit_run != 1 && digit_run != 2 && digit_run != 4 {
        return false;
    }
    for window in bytes.windows(3) {
        if window[0] == b':' && window[1] == b'6' && window[2] == b'0' {
            return false;
        }
    }
    for (index, &byte) in bytes.iter().enumerate() {
        let previous = index.checked_sub(1).and_then(|i| bytes.get(i)).copied();
        let next = bytes.get(index + 1).copied();
        match byte {
            b'+' => return false,
            b' ' => {
                if !previous.is_some_and(|value| value.is_ascii_digit())
                    || !next
                        .is_some_and(|value| value.is_ascii_digit() || value.is_ascii_alphabetic())
                {
                    return false;
                }
            }
            b'-' | b'/' | b':' | b'.' | b'T' => {
                if !previous.is_some_and(|value| value.is_ascii_digit())
                    || !next.is_some_and(|value| value.is_ascii_digit())
                {
                    return false;
                }
            }
            _ if byte.is_ascii_whitespace() => return false,
            _ => {}
        }
    }
    true
}

/// Format a naive whole-second UTC datetime as RFC3339 with a `+00:00` offset.
pub(crate) fn format_utc_rfc3339_seconds(dt: civil::DateTime) -> String {
    format!("{}+00:00", dt.strftime("%Y-%m-%dT%H:%M:%S"))
}

/// Validate the strict RFC3339 field layout before handing the value to Jiff.
///
/// Jiff's `Timestamp` parser accepts shortened times and other ISO-8601
/// shapes (for example `12:10` with no seconds), while stored contract
/// inputs require full `YYYY-MM-DDTHH:MM:SS[.frac](Z|+HH:MM|-HH:MM)`.
fn has_rfc3339_shape(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() < 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
        || bytes[17] > b'5'
    {
        return false;
    }

    if !has_timestamp_digits(bytes) {
        return false;
    }

    let mut index = 19;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let fraction_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == fraction_start {
            return false;
        }
    }

    let offset = &bytes[index..];
    if offset.len() == 1 {
        return matches!(offset[0], b'Z' | b'z');
    }
    if offset.len() != 6
        || !matches!(offset[0], b'+' | b'-')
        || offset[3] != b':'
        || !offset[1].is_ascii_digit()
        || !offset[2].is_ascii_digit()
        || !offset[4].is_ascii_digit()
        || !offset[5].is_ascii_digit()
    {
        return false;
    }
    let hours = (offset[1] - b'0') * 10 + (offset[2] - b'0');
    let minutes = (offset[4] - b'0') * 10 + (offset[5] - b'0');
    hours <= 23 && minutes <= 59
}

/// Parse an RFC3339 timestamp requiring the canonical `T` separator, returning
/// its UTC civil datetime (fractional seconds are compared via the timestamp).
pub(crate) fn parse_rfc3339_utc(s: &str) -> Option<civil::DateTime> {
    if !has_rfc3339_shape(s) {
        return None;
    }
    let ts = s.parse::<jiff::Timestamp>().ok()?;
    Some(ts.to_zoned_datetime(TimeZone::UTC).datetime())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_timestamp_round_trip() {
        let dt = parse_db_timestamp("2026-11-18 12:10:00").expect("canonical stamp parses");
        assert_eq!(format_db_timestamp(dt), "2026-11-18 12:10:00");
    }

    #[test]
    fn db_timestamp_rejects_non_canonical_forms() {
        for input in [
            "2026-11-18T12:10:00",
            "2026-1-18 12:10:00",
            "2026-11-18 12:10:00.5",
            "2026-02-30 12:10:00",
            "2026-11-18  12:10:00",
            "2026-11-18 12:10:0",
            "2026- 1-18 12:10:00",
            "+026-11-18 12:10:00",
            "2026-11-+1 12:10:00",
            "2026-11-18 +2:10:00",
            "2026-11-18 12:10:+0",
            "2026-11-18 12:10:60",
        ] {
            assert!(
                parse_db_timestamp(input).is_none(),
                "expected reject: {input:?}"
            );
        }
    }

    #[test]
    fn strict_numeric_layout_rejects_padding_and_signs() {
        for input in [
            "",
            "2026- 1-18 12:10:00",
            "+026-11-18 12:10:00",
            "2026-11-18 12: 10:00",
            "2026-11-18 12:10:+0",
            "-2026-11-18 12:10:00",
            "2026-11-18  12:10:00",
            "2026-11-18\t12:10:00",
            "2026-11-18 12:10:60",
        ] {
            assert!(
                !has_strict_numeric_layout(input),
                "expected strict layout reject: {input:?}"
            );
        }
        for input in [
            "2026-11-18 12:10:00",
            "2026-1-18 12:10:00",
            "07/01/2026 02:30:00 PM",
            "7/1/2026 2:30:00",
            "2026-07-01T14:30:00",
        ] {
            assert!(
                has_strict_numeric_layout(input),
                "expected strict layout accept: {input:?}"
            );
        }
    }

    #[test]
    fn strict_date_and_time_tokens_require_four_digit_year_and_seconds() {
        assert!(has_strict_date_mdy("07/01/2026"));
        assert!(has_strict_date_mdy("7/1/2026"));
        assert!(has_strict_date_iso("2026-07-01"));
        assert!(has_strict_date_iso("2026-7-1"));
        assert!(has_strict_time_hms("22:43:41"));
        assert!(has_strict_time_hms("2:3:4"));
        for input in [
            "07/01/26",
            "07/001/2026",
            "007/1/2026",
            "07/01/2026 ",
            "07/ 1/2026",
        ] {
            assert!(!has_strict_date_mdy(input), "expected reject: {input:?}");
        }
        for input in ["26-07-01", "2026-007-1", "2026-07-01 "] {
            assert!(!has_strict_date_iso(input), "expected reject: {input:?}");
        }
        for input in ["2:43:60", "22:43:600", "22: 43:41", "22:43:4x"] {
            assert!(!has_strict_time_hms(input), "expected reject: {input:?}");
        }
    }

    #[test]
    fn bare_t_timestamp_requires_canonical_digits() {
        let dt = parse_bare_t_timestamp("2026-11-18T12:10:00").expect("bare-T stamp parses");
        assert_eq!(format_db_timestamp(dt), "2026-11-18 12:10:00");
        for input in [
            "2026- 1-18T12:10:00",
            "+026-11-18T12:10:00",
            "2026-11-18T+2:10:00",
        ] {
            assert!(
                parse_bare_t_timestamp(input).is_none(),
                "expected reject: {input:?}"
            );
        }
    }

    #[test]
    fn utc_rfc3339_seconds_uses_plus_zero_offset() {
        let dt = parse_db_timestamp("2026-11-18 12:10:00").unwrap();
        assert_eq!(format_utc_rfc3339_seconds(dt), "2026-11-18T12:10:00+00:00");
    }

    #[test]
    fn rfc3339_utc_normalizes_offsets() {
        let dt = parse_rfc3339_utc("2026-11-18T17:10:00+05:00").expect("offset stamp parses");
        assert_eq!(format_db_timestamp(dt), "2026-11-18 12:10:00");
    }

    #[test]
    fn rfc3339_utc_accepts_z_and_fractional_seconds() {
        let dt = parse_rfc3339_utc("2026-11-18T12:10:00.250Z").expect("RFC3339 Z stamp parses");
        assert_eq!(format_db_timestamp(dt), "2026-11-18 12:10:00");
        assert_eq!(dt.subsec_nanosecond(), 250_000_000);
    }

    #[test]
    fn rfc3339_utc_rejects_space_or_missing_offset() {
        assert!(parse_rfc3339_utc("2026-11-18 12:10:00+00:00").is_none());
        assert!(parse_rfc3339_utc("2026-11-18T12:10:00").is_none());
    }

    #[test]
    fn rfc3339_utc_rejects_malformed_shapes() {
        for input in [
            "2026-11-18T12:10+00:00",
            "2026-11-18T12:10:00.+00:00",
            "2026-11-18T12:10:00,5+00:00",
            "2026-11-18T12:10:00+0500",
            "2026-11-18T12:10:00+05:60",
            "2026-11-18T12:10:00+24:00",
            "2026-11-18T12:10:00Zextra",
            "2026-11-18T12:10:60Z",
        ] {
            assert!(
                parse_rfc3339_utc(input).is_none(),
                "expected reject: {input:?}"
            );
        }
    }
}
