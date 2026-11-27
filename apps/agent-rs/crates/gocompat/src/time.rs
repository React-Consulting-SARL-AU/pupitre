use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, UtcOffset};

/// `t.UTC().Format(time.RFC3339)`: seconds, no fraction, `Z`.
pub fn rfc3339(moment: OffsetDateTime) -> String {
    let moment = moment.to_offset(UtcOffset::UTC);

    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        moment.year(),
        u8::from(moment.month()),
        moment.day(),
        moment.hour(),
        moment.minute(),
        moment.second()
    )
}

/// `time.Now()`: in the machine's own zone, as TZ or /etc/localtime say, so a file Go would write carries the same offset.
pub fn now_local() -> OffsetDateTime {
    local(OffsetDateTime::now_utc())
}

/// `t.Local()`, through the C library's localtime_r, which reads TZ and /etc/localtime as Go does.
pub fn local(moment: OffsetDateTime) -> OffsetDateTime {
    let seconds = moment.unix_timestamp() as libc::time_t;
    let mut broken = std::mem::MaybeUninit::<libc::tm>::zeroed();

    // SAFETY: localtime_r only writes the tm it is handed and is thread-safe.
    let converted = unsafe { libc::localtime_r(&seconds, broken.as_mut_ptr()) };
    if converted.is_null() {
        return moment;
    }

    // SAFETY: localtime_r succeeded, so the tm is initialised.
    let offset = unsafe { broken.assume_init() }.tm_gmtoff;

    match UtcOffset::from_whole_seconds(offset as i32) {
        Ok(offset) => moment.to_offset(offset),
        Err(_) => moment,
    }
}

/// `time.Parse(time.RFC3339, text)`, which also takes a fraction of a second.
pub fn parse_rfc3339(text: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(text, &Rfc3339).ok()
}

/// Go's zero `time.Time`, which `IsZero` reports and JSON writes as `0001-01-01T00:00:00Z`.
pub const ZERO: OffsetDateTime = time::macros::datetime!(0001-01-01 0:00 UTC);

/// `t.Format(time.RFC3339Nano)`: the offset kept, the fraction without its trailing zeros.
pub fn rfc3339_nano(moment: OffsetDateTime) -> String {
    let mut text = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        moment.year(),
        u8::from(moment.month()),
        moment.day(),
        moment.hour(),
        moment.minute(),
        moment.second()
    );

    let fraction = format!("{:09}", moment.nanosecond());
    let fraction = fraction.trim_end_matches('0');
    if !fraction.is_empty() {
        text.push('.');
        text.push_str(fraction);
    }

    let offset = moment.offset();
    if offset.is_utc() {
        text.push('Z');
    } else {
        let sign = if offset.is_negative() { '-' } else { '+' };
        text.push_str(&format!("{sign}{:02}:{:02}", offset.whole_hours().abs(), offset.minutes_past_hour().abs()));
    }

    text
}

/// `time.Duration.String`.
pub fn duration(value: std::time::Duration) -> String {
    let nanos = value.as_nanos();
    if nanos == 0 {
        return "0s".to_string();
    }

    if nanos < 1_000_000_000 {
        let (unit, scale, digits) = match nanos {
            0..1_000 => ("ns", 1, 0),
            1_000..1_000_000 => ("µs", 1_000, 3),
            _ => ("ms", 1_000_000, 6),
        };

        return format!("{}{}{unit}", nanos / scale, fraction(nanos % scale, digits));
    }

    let seconds = nanos / 1_000_000_000;
    let rest = fraction(nanos % 1_000_000_000, 9);
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);

    match (hours, minutes) {
        (0, 0) => format!("{seconds}{rest}s"),
        (0, _) => format!("{minutes}m{seconds}{rest}s"),
        _ => format!("{hours}h{minutes}m{seconds}{rest}s"),
    }
}

fn fraction(value: u128, digits: usize) -> String {
    if value == 0 || digits == 0 {
        return String::new();
    }

    let padded = format!("{value:0digits$}");

    format!(".{}", padded.trim_end_matches('0'))
}

/// A `time.Time` field as encoding/json reads and writes it: RFC 3339 with nanoseconds, null leaving the zero time.
pub mod json {
    use serde::{Deserialize, Deserializer, Serializer};
    use time::OffsetDateTime;

    pub fn serialize<S: Serializer>(moment: &OffsetDateTime, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&super::rfc3339_nano(*moment))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<OffsetDateTime, D::Error> {
        match Option::<String>::deserialize(deserializer)? {
            None => Ok(super::ZERO),
            Some(text) => {
                super::parse_rfc3339(&text).ok_or_else(|| serde::de::Error::custom(format!("parsing time {}", crate::fmt::quote(&text))))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use time::macros::datetime;

    use super::*;

    #[test]
    fn rfc3339_nano_writes_what_go_marshals() {
        assert_eq!(rfc3339_nano(ZERO), "0001-01-01T00:00:00Z");
        assert_eq!(rfc3339_nano(datetime!(2026-09-05 12:00:00.120 UTC)), "2026-09-05T12:00:00.12Z");
        assert_eq!(rfc3339_nano(datetime!(2026-09-05 12:00:00.000000001 -03:30)), "2026-09-05T12:00:00.000000001-03:30");
    }

    #[test]
    fn a_go_time_field_reads_null_as_the_zero_time() {
        #[derive(serde::Deserialize)]
        struct Holder {
            #[serde(with = "json")]
            at: OffsetDateTime,
        }

        let read = |raw: &str| serde_json::from_str::<Holder>(raw).map(|holder| holder.at).ok();

        assert_eq!(read(r#"{"at":null}"#), Some(ZERO));
        assert_eq!(read(r#"{"at":"2026-09-05T12:00:00.000Z"}"#), Some(datetime!(2026-09-05 12:00 UTC)));
        assert_eq!(read(r#"{"at":"tomorrow"}"#), None);
    }

    #[test]
    fn durations_print_as_go_prints_them() {
        use std::time::Duration;

        for (value, text) in [
            (Duration::ZERO, "0s"),
            (Duration::from_nanos(15), "15ns"),
            (Duration::from_nanos(1500), "1.5µs"),
            (Duration::from_millis(1), "1ms"),
            (Duration::from_millis(1500), "1.5s"),
            (Duration::from_secs(30), "30s"),
            (Duration::from_secs(5 * 60), "5m0s"),
            (Duration::from_secs(2 * 3600), "2h0m0s"),
        ] {
            assert_eq!(duration(value), text);
        }
    }

    #[test]
    fn rfc3339_writes_and_reads_as_go_does() {
        assert_eq!(rfc3339(datetime!(2026-09-04 14:00:00.5 +02:00)), "2026-09-04T12:00:00Z");
        assert_eq!(parse_rfc3339("2026-09-04T12:00:00Z"), Some(datetime!(2026-09-04 12:00 UTC)));
        assert!(parse_rfc3339("yesterday").is_none());
    }
}
