use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;

    era * 146_097 + of_cycle - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let of_era = shifted - era * 146_097;
    let of_cycle = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * of_cycle + of_cycle / 4 - of_cycle / 100);
    let shifted_month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = of_cycle + era * 400 + i64::from(month <= 2);

    (year, month, day)
}

/// Milliseconds since the epoch of an RFC 3339 stamp, as the agent and the platform write them.
pub fn parse_millis(stamp: &str) -> Option<i64> {
    let number = |range: std::ops::Range<usize>| stamp.get(range)?.parse::<i64>().ok();
    let seconds = days_from_civil(number(0..4)?, number(5..7)?, number(8..10)?) * 86_400
        + number(11..13)? * 3600
        + number(14..16)? * 60
        + number(17..19)?;
    let rest = stamp.get(19..)?;
    let fraction: String = rest
        .strip_prefix('.')
        .map(|digits| digits.chars().take_while(char::is_ascii_digit).collect())
        .unwrap_or_default();
    let zone = &rest[usize::from(!fraction.is_empty() || rest.starts_with('.')) + fraction.len()..];
    let millis = format!("{fraction:0<3}")[..3].parse::<i64>().ok()?;
    let offset = match zone {
        "Z" | "z" => 0,
        offset if offset.len() == 6 => {
            let sign = if offset.starts_with('-') { -1 } else { 1 };
            sign * (offset.get(1..3)?.parse::<i64>().ok()? * 3600
                + offset.get(4..6)?.parse::<i64>().ok()? * 60)
        }
        _ => return None,
    };

    Some((seconds - offset) * 1000 + millis)
}

pub fn millis_of(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

pub fn time_of(millis: i64) -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(millis.max(0) as u64)
}

/// `Date.toISOString`'s form: UTC, milliseconds, `Z`.
pub fn format_millis(millis: i64) -> String {
    let seconds = millis.div_euclid(1000);
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    let of_day = seconds.rem_euclid(86_400);

    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60,
        millis.rem_euclid(1000)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_the_stamps_both_sides_use() {
        assert_eq!(parse_millis("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_millis("2026-09-04T12:00:00Z"),
            Some(1_788_523_200_000)
        );
        assert_eq!(
            parse_millis("2026-09-04T14:00:00.250+02:00"),
            Some(1_788_523_200_250)
        );
        assert_eq!(
            parse_millis("2026-09-04T12:00:00.5Z"),
            Some(1_788_523_200_500)
        );
        assert_eq!(parse_millis("garbage"), None);
        assert_eq!(format_millis(1_788_523_200_250), "2026-09-04T12:00:00.250Z");
        assert_eq!(format_millis(951_782_400_000), "2000-02-29T00:00:00.000Z");
    }
}
