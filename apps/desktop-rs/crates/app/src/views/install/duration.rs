use gpui::{App, SharedString};

use crate::format::decimal;
use crate::i18n::{self, Locale};

const SECOND_MS: u64 = 1000;
const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 3_600_000;

/// Electron's `humanMs`: seconds with a decimal under a minute, then two whole units.
pub fn human_ms(locale: Locale, ms: u64) -> String {
    let units = &locale.strings().format;

    if ms < MINUTE_MS {
        return format!(
            "{} {}",
            decimal(locale, ms as f64 / SECOND_MS as f64, 1),
            units.unit_second
        );
    }

    if ms < HOUR_MS {
        let minutes = ms / MINUTE_MS;
        let seconds = ((ms - minutes * MINUTE_MS) as f64 / SECOND_MS as f64).round();

        return format!(
            "{minutes} {} {seconds} {}",
            units.unit_minute, units.unit_second
        );
    }

    let hours = ms / HOUR_MS;
    let minutes = ((ms - hours * HOUR_MS) as f64 / MINUTE_MS as f64).round();

    format!(
        "{hours} {} {minutes} {}",
        units.unit_hour, units.unit_minute
    )
}

/// `human_ms` in the screen's language, for a live count (`ui::LiveDuration`, `ui::WaitingNotice::elapsed`).
pub fn spoken(cx: &App) -> impl Fn(u64) -> SharedString + 'static {
    let locale = i18n::locale(cx);

    move |ms| human_ms(locale, ms).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn under_a_minute_stays_in_seconds_then_switches_to_minutes() {
        assert_eq!(human_ms(Locale::Fr, 900), "0,9 s");
        assert_eq!(human_ms(Locale::Fr, 12_400), "12,4 s");
        assert_eq!(human_ms(Locale::Fr, 80_000), "1 min 20 s");
        assert_eq!(human_ms(Locale::En, 3_720_000), "1 h 2 min");
    }
}
