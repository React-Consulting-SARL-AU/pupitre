use std::time::{Duration, SystemTime};

use chrono::{Datelike, Timelike};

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

/// One decimal below the ten where it still says something, and never a decimal that is zero.
fn trimmed(locale: Locale, gb: f64) -> String {
    let tenths = (gb * 10.).round() / 10.;
    let whole = tenths >= 10. || tenths.fract() == 0.;

    decimal(locale, tenths, if whole { 0 } else { 1 })
}

/// "12.4 / 32 GB": what is used keeps its decimal, as it is what moves.
pub fn used_of(locale: Locale, used_gb: f64, total_gb: f64) -> String {
    let digits = if used_gb >= 100. { 0 } else { 1 };

    format!(
        "{} / {} {}",
        decimal(locale, used_gb, digits),
        trimmed(locale, total_gb),
        locale.strings().format.unit_gb
    )
}

/// A mark of an axis in gigabytes.
pub fn mark_gb(locale: Locale, gb: f64) -> String {
    format!(
        "{} {}",
        trimmed(locale, gb),
        locale.strings().format.unit_gb
    )
}

pub fn percent(locale: Locale, value: f64) -> String {
    fill(
        locale.strings().format.percent,
        &[("value", &format!("{value:.0}"))],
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
    match chrono::DateTime::parse_from_rfc3339(stamp) {
        Ok(moment) => time_of_day(locale, moment.with_timezone(&chrono::Local)),
        Err(_) => stamp.to_owned(),
    }
}

pub fn clock_at(locale: Locale, at: SystemTime) -> String {
    time_of_day(locale, at.into())
}

fn time_of_day(locale: Locale, local: chrono::DateTime<chrono::Local>) -> String {
    match locale {
        Locale::Fr => local.format("%H:%M:%S").to_string(),
        Locale::En => local.format("%-I:%M:%S %p").to_string(),
    }
}

const BYTES_PER_KB: f64 = 1024.;

/// Electron's `weight`: bytes, kilobytes, then megabytes and gigabytes with one or two decimals.
pub fn weight(locale: Locale, bytes: u64) -> String {
    let units = &locale.strings().format;
    let kb = bytes as f64 / BYTES_PER_KB;
    let mb = kb / BYTES_PER_KB;

    if kb < 1. {
        format!("{bytes} {}", units.unit_byte)
    } else if kb < BYTES_PER_KB {
        format!("{} {}", kb.round(), units.unit_kb)
    } else if mb < BYTES_PER_KB {
        format!("{} {}", decimal(locale, mb, 1), units.unit_mb)
    } else {
        format!(
            "{} {}",
            decimal(locale, mb / BYTES_PER_KB, 2),
            units.unit_gb
        )
    }
}

pub fn rate(locale: Locale, bytes_per_second: u64) -> String {
    format!(
        "{}/{}",
        weight(locale, bytes_per_second),
        locale.strings().format.unit_second
    )
}

fn local(stamp: &str) -> Option<chrono::DateTime<chrono::Local>> {
    chrono::DateTime::parse_from_rfc3339(stamp)
        .ok()
        .map(|moment| moment.with_timezone(&chrono::Local))
}

/// Electron's `dated`: a medium date and a short time, in the reader's zone.
pub fn dated(locale: Locale, stamp: &str) -> String {
    let Some(local) = local(stamp) else {
        return stamp.to_owned();
    };
    let month = locale.strings().format.months_short[local.month0() as usize];

    match locale {
        Locale::En => {
            let (afternoon, hour) = local.hour12();

            format!(
                "{month} {}, {}, {hour}:{:02} {}",
                local.day(),
                local.year(),
                local.minute(),
                if afternoon { "PM" } else { "AM" }
            )
        }
        Locale::Fr => format!(
            "{} {month} {}, {:02}:{:02}",
            local.day(),
            local.year(),
            local.hour(),
            local.minute()
        ),
    }
}

/// A long date without the time: the day a licence or a key ends.
pub fn day(locale: Locale, stamp: &str) -> String {
    let Some(local) = local(stamp) else {
        return stamp.to_owned();
    };
    let month = locale.strings().format.months_long[local.month0() as usize];

    match locale {
        Locale::En => format!("{month} {}, {}", local.day(), local.year()),
        Locale::Fr => format!("{} {month} {}", local.day(), local.year()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_figure_out_of_its_whole_keeps_only_the_decimal_that_moves() {
        assert_eq!(used_of(Locale::En, 12.41, 31.9), "12.4 / 32 GB");
        assert_eq!(used_of(Locale::Fr, 1.96, 7.75), "2,0 / 7,8 Go");
        assert_eq!(used_of(Locale::En, 210.3, 512.), "210 / 512 GB");
        assert_eq!(mark_gb(Locale::En, 8.), "8 GB");
        assert_eq!(mark_gb(Locale::Fr, 1.5), "1,5 Go");
        assert_eq!(percent(Locale::En, 23.4), "23%");
        assert_eq!(percent(Locale::Fr, 23.4), "23 %");
    }

    #[test]
    fn a_weight_takes_the_largest_fitting_unit_and_a_rate_reads_per_second() {
        assert_eq!(weight(Locale::En, 512), "512 B");
        assert_eq!(weight(Locale::Fr, 2048), "2 Ko");
        assert_eq!(weight(Locale::En, 5 * 1024 * 1024 + 300_000), "5.3 MB");
        assert_eq!(weight(Locale::Fr, 3 * 1024 * 1024 * 1024), "3,00 Go");
        assert_eq!(rate(Locale::En, 2048), "2 KB/s");
    }

    #[test]
    fn a_day_reads_long_in_each_language() {
        assert_eq!(day(Locale::En, "2026-11-27T12:00:00Z"), "November 27, 2026");
        assert_eq!(day(Locale::Fr, "2026-11-27T12:00:00Z"), "27 novembre 2026");
        assert!(dated(Locale::Fr, "2026-11-27T12:00:00Z").starts_with("27 nov. 2026, "));
    }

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
