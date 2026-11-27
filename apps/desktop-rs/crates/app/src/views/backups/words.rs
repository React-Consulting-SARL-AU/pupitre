use chrono::{Datelike, Timelike};
use contract::schema::{BackupDeclarationCounts, BackupPart, BackupPartDatabaseEngine};
use platform::PlatformBackup;

use crate::format::decimal;
use crate::i18n::{Locale, Plural, fill};

const BYTES_PER_KB: f64 = 1024.;
const HOURS_PER_DAY: u64 = 24;
const DAYS_PER_WEEK: u64 = 7;
const WEEKS_FROM_DAYS: u64 = 28;

/// The intervals the frequency field names; anything else is a custom count of hours.
pub const INTERVAL_CHOICES: [u16; 6] = [1, 6, 12, 24, 168, 0];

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

pub fn choice_label(locale: Locale, interval: u16) -> Option<&'static str> {
    let words = &locale.strings().backups;

    match interval {
        0 => Some(words.frequency_choice_0),
        1 => Some(words.frequency_choice_1),
        6 => Some(words.frequency_choice_6),
        12 => Some(words.frequency_choice_12),
        24 => Some(words.frequency_choice_24),
        168 => Some(words.frequency_choice_168),
        _ => None,
    }
}

/// The schedule's own words for the usual intervals, a count of hours for any other.
pub fn frequency(locale: Locale, interval: u16) -> String {
    choice_label(locale, interval).map_or_else(
        || locale.plural(locale.strings().backups.status_hours, usize::from(interval)),
        str::to_owned,
    )
}

/// Shorter intervals run from the previous backup, not at the configured hour.
pub fn starts_at_hour(interval: u64) -> bool {
    interval >= HOURS_PER_DAY
}

/// About how far back the kept backups reach, in the unit that reads best.
pub fn history(locale: Locale, interval: u64, keep: u64) -> String {
    let words = &locale.strings().backups;
    let hours = interval * keep;
    let (plural, count): (Plural, u64) = if hours < 2 * HOURS_PER_DAY {
        (words.frequency_span_hours, hours)
    } else {
        let days = (hours as f64 / HOURS_PER_DAY as f64).round() as u64;

        if days < WEEKS_FROM_DAYS {
            (words.frequency_span_days, days)
        } else {
            (
                words.frequency_span_weeks,
                (days as f64 / DAYS_PER_WEEK as f64).round() as u64,
            )
        }
    };

    locale.plural(plural, usize::try_from(count).unwrap_or(usize::MAX))
}

/// How a sentence names one backup: its name when the reader gave one, always its date.
pub fn backup_label(locale: Locale, backup: &PlatformBackup) -> String {
    let words = &locale.strings().backups;
    let declaration = &backup.declaration;
    let date = dated(locale, &declaration.created_at);

    match declaration.name.as_deref() {
        Some(name) => fill(words.label_named, &[("date", &date), ("name", name)]),
        None => fill(words.label_dated, &[("date", &date)]),
    }
}

pub fn counts_label(locale: Locale, counts: &BackupDeclarationCounts) -> String {
    let words = &locale.strings().backups;
    let mut said = Vec::new();

    for (count, plural) in [
        (counts.databases, words.counts_databases),
        (counts.projects, words.counts_projects),
        (counts.paths, words.counts_paths),
    ] {
        if count > 0 {
            said.push(locale.plural(plural, usize::try_from(count).unwrap_or(usize::MAX)));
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

pub fn engine_name(engine: BackupPartDatabaseEngine) -> &'static str {
    match engine {
        BackupPartDatabaseEngine::Postgres => "PostgreSQL",
        BackupPartDatabaseEngine::Mysql => "MySQL",
        BackupPartDatabaseEngine::Mongodb => "MongoDB",
        BackupPartDatabaseEngine::Redis => "Redis",
    }
}

pub fn engine_of(slug: &str) -> Option<BackupPartDatabaseEngine> {
    serde_json::from_value(serde_json::Value::from(slug)).ok()
}

/// A `*` name stands for the whole engine: its roles, accounts or snapshot.
pub fn database_label(locale: Locale, engine: BackupPartDatabaseEngine, name: &str) -> String {
    let words = &locale.strings().backups;
    let named = if name == "*" {
        match engine {
            BackupPartDatabaseEngine::Postgres => words.database_whole_postgres,
            BackupPartDatabaseEngine::Mysql => words.database_whole_mysql,
            BackupPartDatabaseEngine::Mongodb => words.database_whole_mongodb,
            BackupPartDatabaseEngine::Redis => words.database_whole_redis,
        }
    } else {
        name
    };

    format!("{} · {named}", engine_name(engine))
}

/// One part of a backup as the restore's choice of parts names it.
pub fn part_label(locale: Locale, part: &BackupPart) -> String {
    let words = &locale.strings().backups;

    match part {
        BackupPart::Setup(_) => words.part_setup.to_owned(),
        BackupPart::Home(_) => words.part_home.to_owned(),
        BackupPart::Database(part) => fill(
            words.part_database,
            &[("database", &database_label(locale, part.engine, &part.name))],
        ),
        BackupPart::Project(part) => fill(words.part_project, &[("name", &part.name)]),
        BackupPart::Path(part) => fill(words.part_path, &[("path", &part.path)]),
    }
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
    fn history_reads_in_hours_days_then_weeks() {
        assert_eq!(history(Locale::En, 1, 24), "24 hours");
        assert_eq!(history(Locale::En, 24, 14), "14 days");
        assert_eq!(history(Locale::En, 24, 60), "9 weeks");
        assert!(starts_at_hour(24));
        assert!(!starts_at_hour(12));
    }

    #[test]
    fn counts_say_what_a_backup_carries() {
        let counts = BackupDeclarationCounts {
            setup: true,
            home: true,
            databases: 2,
            projects: 1,
            paths: 0,
        };
        let bare = BackupDeclarationCounts {
            setup: true,
            home: false,
            databases: 0,
            projects: 0,
            paths: 0,
        };

        assert_eq!(
            counts_label(Locale::En, &counts),
            "2 databases · 1 project · dev account keys and sessions"
        );
        assert_eq!(counts_label(Locale::Fr, &bare), "configuration seule");
    }

    #[test]
    fn a_whole_engine_reads_as_what_it_holds() {
        assert_eq!(
            database_label(Locale::En, BackupPartDatabaseEngine::Postgres, "*"),
            "PostgreSQL · roles"
        );
        assert_eq!(engine_of("redis"), Some(BackupPartDatabaseEngine::Redis));
        assert_eq!(engine_of("sqlite"), None);
    }

    #[test]
    fn a_date_reads_in_the_readers_language() {
        let stamp = "2026-11-27T09:05:00Z";

        assert!(dated(Locale::En, stamp).contains("2026"));
        assert!(dated(Locale::Fr, stamp).contains("nov."));
        assert_eq!(dated(Locale::En, "soon"), "soon");
    }
}
