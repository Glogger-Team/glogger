//! Shared timestamp text helpers.
//!
//! Stored database timestamps use the canonical whole-second space form
//! `YYYY-MM-DD HH:MM:SS`; explicit UTC RFC3339 stamps use `+00:00` (never `Z`)
//! unless a caller deliberately writes the `Z` form itself.

use jiff::civil;
use jiff::tz::TimeZone;

const DB_TS_FORMAT: &str = "%Y-%m-%d %H:%M:%S";

/// Format a civil datetime for canonical database storage (`YYYY-MM-DD HH:MM:SS`).
pub(crate) fn format_db_timestamp(dt: civil::DateTime) -> String {
    dt.strftime(DB_TS_FORMAT).to_string()
}

/// Parse a canonical database timestamp (`YYYY-MM-DD HH:MM:SS`).
///
/// Jiff's `%H`/`%M`/`%S` and separators tolerate whitespace, so the exact
/// byte layout is checked first to keep malformed strings rejected.
pub(crate) fn parse_db_timestamp(s: &str) -> Option<civil::DateTime> {
    let bytes = s.as_bytes();
    if s.len() != 19
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b' '
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    civil::DateTime::strptime(DB_TS_FORMAT, s).ok()
}

/// Format a naive whole-second UTC datetime as RFC3339 with a `+00:00` offset.
pub(crate) fn format_utc_rfc3339_seconds(dt: civil::DateTime) -> String {
    format!("{}+00:00", dt.strftime("%Y-%m-%dT%H:%M:%S"))
}

/// Parse an RFC3339 timestamp requiring the canonical `T` separator, returning
/// its UTC civil datetime (fractional seconds are compared via the timestamp).
pub(crate) fn parse_rfc3339_utc(s: &str) -> Option<civil::DateTime> {
    if s.as_bytes().get(10) != Some(&b'T') {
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
        ] {
            assert!(
                parse_db_timestamp(input).is_none(),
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
    fn rfc3339_utc_rejects_space_or_missing_offset() {
        assert!(parse_rfc3339_utc("2026-11-18 12:10:00+00:00").is_none());
        assert!(parse_rfc3339_utc("2026-11-18T12:10:00").is_none());
    }
}
