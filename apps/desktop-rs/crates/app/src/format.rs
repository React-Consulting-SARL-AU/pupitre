use std::time::{Duration, SystemTime};

use crate::i18n::{Locale, fill};

const MB_PER_GB: f64 = 1024.;
const MINUTE: u64 = 60;
const HOUR: u64 = 3600;
const DAY: u64 = 86_400;
const EMPTY: &str = "—";

pub fn decimal(locale: Locale, value: f64, digits: usize) -> String {
    let fixed = format!("{value:.digits$}");

    match locale {
        Locale::Fr => fixed.replace('.', ","),
        Locale::En => fixed,
    }
}

pub fn memory(locale: Locale, mb: Option<u64>) -> String {
    let units = &locale.strings().format;

    match mb {
        None | Some(0) => EMPTY.to_owned(),
        Some(mb) if mb as f64 >= MB_PER_GB => {
            format!(
                "{} {}",
                decimal(locale, mb as f64 / MB_PER_GB, 1),
                units.unit_gb
            )
        }
        Some(mb) => format!("{mb} {}", units.unit_mb),
    }
}

/// A service's version and port, as its row and its page say them.
pub fn service_facts(version: Option<&str>, port: Option<u16>) -> String {
    [
        version.map(str::to_owned),
        port.map(|port| format!("port {port}")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

/// Megabytes read in gigabytes: one decimal below ten, none above.
pub fn gigabytes(locale: Locale, mb: u64) -> String {
    disk(locale, mb as f64 / MB_PER_GB)
}

pub fn disk(locale: Locale, gb: f64) -> String {
    let digits = if gb >= 10. { 0 } else { 1 };

    format!(
        "{} {}",
        decimal(locale, gb, digits),
        locale.strings().format.unit_gb
    )
}

pub fn uptime(locale: Locale, seconds: Option<u64>) -> String {
    let units = &locale.strings().format;

    match seconds {
        None | Some(0) => EMPTY.to_owned(),
        Some(s) if s < MINUTE => format!("{s} {}", units.unit_second),
        Some(s) if s < HOUR => format!("{} {}", s / MINUTE, units.unit_minute),
        Some(s) if s < DAY => format!("{} {}", s / HOUR, units.unit_hour),
        Some(s) => format!("{} {}", s / DAY, units.unit_day),
    }
}

pub fn since(locale: Locale, at: SystemTime, now: SystemTime) -> String {
    let units = &locale.strings().format;
    let seconds = now
        .duration_since(at)
        .unwrap_or(Duration::ZERO)
        .as_secs_f64();
    let rounded = |unit: u64| ((seconds / unit as f64).round() as u64).to_string();

    if seconds < MINUTE as f64 {
        units.since_now.to_owned()
    } else if seconds < HOUR as f64 {
        fill(units.since_minutes, &[("count", &rounded(MINUTE))])
    } else if seconds < DAY as f64 {
        fill(units.since_hours, &[("count", &rounded(HOUR))])
    } else {
        fill(units.since_days, &[("count", &rounded(DAY))])
    }
}

/// The time of day an RFC 3339 stamp names, as the reader's clock and language write it.
pub fn clock(locale: Locale, stamp: &str) -> String {
    let Ok(moment) = chrono::DateTime::parse_from_rfc3339(stamp) else {
        return stamp.to_owned();
    };

    let local = moment.with_timezone(&chrono::Local);

    match locale {
        Locale::Fr => local.format("%H:%M:%S").to_string(),
        Locale::En => local.format("%-I:%M:%S %p").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_reads_in_megabytes_then_gigabytes() {
        assert_eq!(memory(Locale::En, Some(512)), "512 MB");
        assert_eq!(memory(Locale::Fr, Some(3072)), "3,0 Go");
        assert_eq!(memory(Locale::En, None), "—");
    }

    #[test]
    fn a_disk_drops_its_decimal_from_ten_gigabytes() {
        assert_eq!(gigabytes(Locale::En, 6120), "6.0 GB");
        assert_eq!(gigabytes(Locale::Fr, 16_384), "16 Go");
        assert_eq!(disk(Locale::En, 211.), "211 GB");
    }

    #[test]
    fn uptime_takes_the_largest_whole_unit() {
        assert_eq!(uptime(Locale::En, Some(42)), "42 s");
        assert_eq!(uptime(Locale::En, Some(7200)), "2 h");
        assert_eq!(uptime(Locale::Fr, Some(3 * 86_400)), "3 j");
    }

    #[test]
    fn since_rounds_to_its_unit() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(10_000);

        assert_eq!(since(Locale::En, now, now), "just now");
        assert_eq!(
            since(Locale::Fr, now - Duration::from_secs(180), now),
            "il y a 3 min"
        );
    }

    #[test]
    fn a_stamp_that_does_not_parse_is_shown_as_is() {
        assert_eq!(clock(Locale::En, "soon"), "soon");
    }
}
