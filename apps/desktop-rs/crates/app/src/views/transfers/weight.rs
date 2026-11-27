use crate::format::decimal;
use crate::i18n::Locale;

const PER_KB: f64 = 1024.;

/// Electron's `weight`: bytes, kilobytes, then megabytes and gigabytes with one or two decimals.
pub fn weight(locale: Locale, bytes: u64) -> String {
    let strings = locale.strings();
    let kb = bytes as f64 / PER_KB;
    let mb = kb / PER_KB;

    if kb < 1. {
        format!("{bytes} {}", strings.transfers.unit_byte)
    } else if kb < PER_KB {
        format!("{} {}", kb.round(), strings.transfers.unit_kb)
    } else if mb < PER_KB {
        format!("{} {}", decimal(locale, mb, 1), strings.format.unit_mb)
    } else {
        format!(
            "{} {}",
            decimal(locale, mb / PER_KB, 2),
            strings.format.unit_gb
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_weight_takes_the_largest_fitting_unit() {
        assert_eq!(weight(Locale::En, 512), "512 B");
        assert_eq!(weight(Locale::Fr, 2048), "2 Ko");
        assert_eq!(weight(Locale::En, 5 * 1024 * 1024 + 300_000), "5.3 MB");
        assert_eq!(weight(Locale::Fr, 3 * 1024 * 1024 * 1024), "3,00 Go");
        assert_eq!(rate(Locale::En, 2048), "2 KB/s");
    }
}
