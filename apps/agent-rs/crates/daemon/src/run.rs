use std::time::Instant;

use gocompat::context::Context as Channel;
use i18n::t;

use crate::{Daemon, Error};

impl Daemon {
    /// A failure never stops the loop: the platform coming back is exactly what it waits for.
    pub fn run(&self, ctx: &Channel) {
        let mut next_state = Instant::now() + self.options.state_interval;
        let mut next_beat = Instant::now() + self.options.heartbeat_interval;

        self.logf(&format!(
            "agent {} idling, platform read every {}",
            self.options.agent_version,
            gocompat::time::duration(self.options.state_interval)
        ));

        self.refresh_once();

        self.sync_once(ctx);
        self.beat_once(ctx);

        loop {
            let wait = next_state.min(next_beat).saturating_duration_since(Instant::now());
            if ctx.wait(wait) {
                self.logf("agent stopped");

                return;
            }

            let now = Instant::now();

            if now >= next_state {
                next_state = following(next_state, self.options.state_interval, now);
                self.sync_once(ctx);
                self.backup_turn();
            }

            if now >= next_beat {
                next_beat = following(next_beat, self.options.heartbeat_interval, now);
                self.beat_once(ctx);
            }
        }
    }

    fn sync_once(&self, ctx: &Channel) {
        match self.sync(ctx) {
            Err(error) => self.report("state", &error),
            Ok(synced) if synced.keys_changed => {
                self.logf(&format!("license {}, target version {}", synced.license.as_str(), or_none(&synced.target_version)));
            }
            Ok(_) => {}
        }
    }

    /// Beside the loop: an agent CLI that hangs must not hold the heartbeat.
    fn refresh_once(&self) {
        let Some(refresh) = self.options.refresh.clone() else {
            return;
        };

        let journal = self.journal.clone();

        std::thread::spawn(move || {
            if let Err(error) = refresh() {
                journal.log(&format!("refresh : {error}"));
            }
        });
    }

    fn backup_turn(&self) {
        if let Some(backups) = &self.options.backups {
            backups.turn();
        }
    }

    fn beat_once(&self, ctx: &Channel) {
        if let Err(error) = self.beat(ctx) {
            self.report("heartbeat", &error);
        }
    }

    fn report(&self, what: &str, error: &Error) {
        if error.no_token() {
            return self.once(what, "this server is not enrolled");
        }

        if error.platform().is_some_and(platform::Error::unauthorized) {
            return self.once(what, "the platform refuses this server's token");
        }

        self.once(what, &error.to_string());
    }

    /// Logged only when it changes, or the same silence would fill the journal every thirty seconds.
    fn once(&self, what: &str, message: &str) {
        let line = format!("{what} : {message}");

        let mut last = self.last_report.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if *last == line {
            return;
        }

        self.logf(&line);
        *last = line;
    }
}

/// A ticker drops the ticks a slow receiver missed rather than firing them in a burst.
fn following(scheduled: Instant, interval: std::time::Duration, now: Instant) -> Instant {
    let next = scheduled + interval;

    if next > now { next } else { now + interval }
}

fn or_none(version: &str) -> String {
    if version.is_empty() {
        return t!("daemon.version.none");
    }

    version.to_string()
}
