use std::sync::atomic::Ordering;

use contract::{BACKUP_TRIGGER_SCHEDULE, BackupBeat, BackupLastRun, BackupStatusResult, ErrorCode};
use core_modules::backup::{ID, Settings};
use time::{Duration, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset};

use crate::record::Record;
use crate::run::Overrides;
use crate::service::Service;

const HOURS_PER_DAY: i64 = 24;
const MAX_BEAT_TEXT: usize = 500;

/// Daily-or-longer intervals land on the configured hour; a date already past is a missed backup, run once.
pub fn next(settings: &Settings, last: OffsetDateTime, now: OffsetDateTime, zone: &dyn Fn(OffsetDateTime) -> UtcOffset) -> OffsetDateTime {
    let base = if last == gocompat::time::ZERO { now } else { last + Duration::hours(settings.interval_hours) };

    if settings.interval_hours < HOURS_PER_DAY {
        return base;
    }

    let local = base.to_offset(zone(base));
    let on_the_hour = PrimitiveDateTime::new(local.date(), Time::MIDNIGHT) + Duration::hours(settings.hour);

    let guess = on_the_hour.assume_offset(local.offset());

    on_the_hour.assume_offset(zone(guess))
}

impl Service {
    /// Never waits on the run lock: a backup under way reads as running.
    pub fn status(&self) -> modules::Result<BackupStatusResult> {
        self.options().engine.inspect(ID, |ctx| {
            let settings = Settings::read(ctx);
            let record = self.record(ctx);

            let mut status = BackupStatusResult {
                configured: settings.configured(),
                interval_hours: settings.interval_hours,
                keep: settings.keep,
                running: self.0.running.load(Ordering::SeqCst) > 0 || (!record.running_since.is_empty() && alive(record.running_pid)),
                last: last_run(&record),
                ..BackupStatusResult::default()
            };

            if status.configured && settings.interval_hours > 0 {
                status.next_run_at = gocompat::time::rfc3339(self.next_of(&settings, &record, self.now()));
            }

            Ok(status)
        })
    }

    fn next_of(&self, settings: &Settings, record: &Record, now: OffsetDateTime) -> OffsetDateTime {
        next(settings, record.last_run(), now, &|at| self.offset_at(at))
    }

    /// None when the module is not configured: the heartbeat then says nothing of backups.
    pub fn beat(&self) -> Option<BackupBeat> {
        self.options()
            .engine
            .inspect(ID, |ctx| {
                let settings = Settings::read(ctx);
                if !settings.configured() {
                    return Ok(None);
                }

                let record = self.record(ctx);

                Ok(Some(BackupBeat {
                    interval_hours: settings.interval_hours,
                    last_warnings: last_warnings(&record),
                    last_error: cut(&record.last_error, MAX_BEAT_TEXT),
                    last_run_at: record.last_run_at,
                    last_ok_at: record.last_ok_at,
                }))
            })
            .ok()
            .flatten()
    }

    /// Runs apart from the daemon's loop, one at a time; a held lock or restricted mode just waits for a later turn.
    pub fn turn(&self) {
        if self.0.turning.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return;
        }

        let service = self.clone();

        std::thread::spawn(move || {
            service.tend();
            service.0.turning.store(false, Ordering::SeqCst);
        });
    }

    pub fn tend(&self) {
        self.tell();

        if !self.due() {
            return;
        }

        if let Err(error) = self.run(None, BACKUP_TRIGGER_SCHEDULE, &Overrides::default())
            && !waiting(error.as_ref())
        {
            self.log(&format!("scheduled backup failed: {error}"));
        }
    }

    fn due(&self) -> bool {
        self.options()
            .engine
            .inspect(ID, |ctx| {
                let settings = Settings::read(ctx);
                if !settings.configured() || settings.interval_hours == 0 {
                    return Ok(false);
                }

                // Read once: a backup that never ran is due at now, and a second reading would always come later.
                let now = self.now();

                Ok(now >= self.next_of(&settings, &self.record(ctx), now))
            })
            .unwrap_or(false)
    }

    fn log(&self, line: &str) {
        let _ = self.options().engine.inspect(ID, |ctx| {
            ctx.log(line);

            Ok(())
        });
    }
}

fn last_run(record: &Record) -> Option<BackupLastRun> {
    if record.last_run_at.is_empty() {
        return None;
    }

    let ok = record.last_error.is_empty() && record.last_ok_at == record.last_run_at;
    let mut last = BackupLastRun { at: record.last_run_at.clone(), ok, ..BackupLastRun::default() };

    if !ok {
        last.error = record.last_error.clone();

        return Some(last);
    }

    if let Some(made) = &record.last {
        last.id = made.id.clone();
        last.bytes = made.bytes;
        last.warnings = made.warnings.clone();
    }

    Some(last)
}

fn last_warnings(record: &Record) -> i64 {
    match &record.last {
        Some(made) if record.last_ok_at == record.last_run_at => made.warnings.len() as i64,
        _ => 0,
    }
}

/// Probed without the run lock: an install asking for it in that instant would be told busy.
fn alive(pid: i64) -> bool {
    if pid <= 0 {
        return false;
    }

    // SAFETY: signal 0 only checks that the process exists and may be signalled.
    let sent = unsafe { libc::kill(pid as libc::pid_t, 0) };

    sent == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

fn waiting(error: &(dyn std::error::Error + 'static)) -> bool {
    error.downcast_ref::<protocol::Error>().is_some_and(|refusal| matches!(refusal.code, ErrorCode::Busy | ErrorCode::LicenseRequired))
}

fn cut(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }

    let mut kept: String = text.chars().take(limit - 1).collect();
    kept.push('…');

    kept
}

#[cfg(test)]
mod tests;
