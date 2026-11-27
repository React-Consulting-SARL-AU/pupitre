use chrono::{Datelike, Timelike};

use crate::format::decimal;
use crate::i18n::{Locale, fill};
use crate::views::backups::store::{Counts, Listed};

const BYTES_PER_KB: f64 = 1024.;

/// The platform keeps a backup's name: at most this many characters (`BACKUP_NAME_MAX`).
pub const NAME_MAX: usize = 80;

/// Electron's `dated`: a medium date and a short time, in the reader's zone.
pub fn dated(locale: Locale, stamp: &str) -> String {
    let Ok(moment) = chrono::DateTime::parse_from_rfc3339(stamp) else {
        return stamp.to_owned();
    };

    let local = moment.with_timezone(&chrono::Local);
    let month = locale.strings().backups.months[local.month0() as usize];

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

pub fn weight(locale: Locale, bytes: u64) -> String {
    let strings = locale.strings();
    let kb = bytes as f64 / BYTES_PER_KB;

    if kb < 1. {
        return format!("{bytes} {}", strings.backups.unit_byte);
    }

    if kb < BYTES_PER_KB {
        return format!("{} {}", kb.round(), strings.backups.unit_kb);
    }

    let mb = kb / BYTES_PER_KB;

    if mb < BYTES_PER_KB {
        format!("{} {}", decimal(locale, mb, 1), strings.format.unit_mb)
    } else {
        format!(
            "{} {}",
            decimal(locale, mb / BYTES_PER_KB, 2),
            strings.format.unit_gb
        )
    }
}

/// The schedule's own words for the usual intervals, a count of hours for any other.
pub fn frequency(locale: Locale, interval: u16) -> String {
    let words = &locale.strings().backups;

    match interval {
        0 => words.frequency_choice_0.to_owned(),
        1 => words.frequency_choice_1.to_owned(),
        6 => words.frequency_choice_6.to_owned(),
        12 => words.frequency_choice_12.to_owned(),
        24 => words.frequency_choice_24.to_owned(),
        168 => words.frequency_choice_168.to_owned(),
        hours => locale.plural(words.status_hours, usize::from(hours)),
    }
}

/// How a sentence names one backup: its name when the reader gave one, always its date.
pub fn backup_label(locale: Locale, backup: &Listed) -> String {
    let words = &locale.strings().backups;
    let date = dated(locale, &backup.created_at);

    match backup.name.as_deref() {
        Some(name) => fill(words.label_named, &[("date", &date), ("name", name)]),
        None => fill(words.label_dated, &[("date", &date)]),
    }
}

pub fn counts_label(locale: Locale, counts: &Counts) -> String {
    let words = &locale.strings().backups;
    let mut said = Vec::new();

    for (count, plural) in [
        (counts.databases, words.counts_databases),
        (counts.projects, words.counts_projects),
        (counts.paths, words.counts_paths),
    ] {
        if count > 0 {
            said.push(locale.plural(plural, count));
        }
    }

    if counts.home {
        said.push(words.counts_home.to_owned());
    }

    if said.is_empty() {
        words.counts_setup_only.to_owned()
    } else {
        said.join(" · ")
    }
}

/// `BACKUP_NAME_PATTERN`: no control character anywhere, no space at either end.
pub fn name_fits(name: &str) -> bool {
    let control = |c: char| c.is_control();
    let edge = |c: Option<char>| c.is_some_and(|c| c.is_whitespace() || control(c));

    !name.is_empty()
        && name.chars().count() <= NAME_MAX
        && !name.chars().any(control)
        && !edge(name.chars().next())
        && !edge(name.chars().last())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_climb_through_the_units() {
        assert_eq!(weight(Locale::En, 512), "512 B");
        assert_eq!(weight(Locale::En, 2048), "2 KB");
        assert_eq!(weight(Locale::Fr, 3 * 1024 * 1024 + 300_000), "3,3 Mo");
        assert_eq!(weight(Locale::En, 5 * 1024 * 1024 * 1024), "5.00 GB");
    }

    #[test]
    fn usual_intervals_have_their_own_words() {
        assert_eq!(frequency(Locale::En, 24), "Every day");
        assert_eq!(frequency(Locale::En, 48), "Every 48 hours");
        assert_eq!(frequency(Locale::Fr, 0), "À la demande seulement");
    }

    #[test]
    fn a_name_has_no_space_at_its_ends_nor_control_character() {
        assert!(name_fits("Before the migration"));
        assert!(!name_fits(" padded"));
        assert!(!name_fits("tab\tinside"));
        assert!(!name_fits(&"x".repeat(NAME_MAX + 1)));
    }

    #[test]
    fn counts_say_what_a_backup_carries() {
        let counts = Counts {
            databases: 2,
            projects: 1,
            paths: 0,
            home: true,
        };

        assert_eq!(
            counts_label(Locale::En, &counts),
            "2 databases · 1 project · dev account keys and sessions"
        );
        assert_eq!(
            counts_label(Locale::Fr, &Counts::default()),
            "configuration seule"
        );
    }

    #[test]
    fn a_date_reads_in_the_readers_language() {
        let stamp = "2026-11-27T09:05:00Z";

        assert!(dated(Locale::En, stamp).contains("2026"));
        assert!(dated(Locale::Fr, stamp).contains("nov."));
        assert_eq!(dated(Locale::En, "soon"), "soon");
    }
}
