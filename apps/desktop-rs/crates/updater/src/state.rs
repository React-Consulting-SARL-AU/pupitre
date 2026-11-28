#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateStatus {
    Idle,
    Checking,
    Available,
    Downloading,
    Verifying,
    Ready,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateFailure {
    Failed,
    Refused,
    Changed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateState {
    pub status: UpdateStatus,
    pub updates: bool,
    pub version: Option<String>,
    pub percent: Option<u8>,
    pub failure: Option<UpdateFailure>,
    pub checked_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UpdaterEvent {
    Checking,
    Available(String),
    NotAvailable,
    Progress(f64),
    Downloaded(String),
    Verified(String),
    Refused(String),
    Changed,
    Error,
}

impl UpdateState {
    pub fn initial(updates: bool) -> Self {
        Self {
            status: UpdateStatus::Idle,
            updates,
            version: None,
            percent: None,
            failure: None,
            checked_at: None,
        }
    }

    fn with(&self, status: UpdateStatus) -> Self {
        Self {
            status,
            ..Self::initial(self.updates)
        }
    }

    fn failed(&self, failure: UpdateFailure, version: Option<String>) -> Self {
        Self {
            failure: Some(failure),
            version,
            checked_at: self.checked_at.clone(),
            ..self.with(UpdateStatus::Error)
        }
    }

    /// A download stays `Verifying` until the release key vouches for it: only `Verified` reaches `Ready`.
    pub fn next(&self, event: UpdaterEvent, now: impl FnOnce() -> String) -> Self {
        match event {
            UpdaterEvent::Checking => self.with(UpdateStatus::Checking),
            UpdaterEvent::Available(version) => Self {
                checked_at: Some(now()),
                version: Some(version),
                ..self.with(UpdateStatus::Available)
            },
            UpdaterEvent::NotAvailable => Self {
                checked_at: Some(now()),
                ..self.with(UpdateStatus::Idle)
            },
            UpdaterEvent::Progress(percent) => Self {
                checked_at: self.checked_at.clone(),
                percent: Some(percent.round().clamp(0.0, 100.0) as u8),
                version: self.version.clone(),
                ..self.with(UpdateStatus::Downloading)
            },
            UpdaterEvent::Downloaded(version) => Self {
                checked_at: self.checked_at.clone(),
                version: Some(version),
                ..self.with(UpdateStatus::Verifying)
            },
            UpdaterEvent::Verified(version) => Self {
                checked_at: self.checked_at.clone(),
                version: Some(version),
                ..self.with(UpdateStatus::Ready)
            },
            UpdaterEvent::Refused(version) => self.failed(UpdateFailure::Refused, Some(version)),
            UpdaterEvent::Changed => self.failed(UpdateFailure::Changed, self.version.clone()),
            UpdaterEvent::Error => self.failed(UpdateFailure::Failed, None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> String {
        "2026-11-27T18:00:00Z".to_owned()
    }

    #[test]
    fn a_download_is_ready_only_once_verified() {
        let downloaded = UpdateState::initial(true)
            .next(UpdaterEvent::Available("3.0.0".into()), now)
            .next(UpdaterEvent::Progress(42.4), now)
            .next(UpdaterEvent::Downloaded("3.0.0".into()), now);

        assert_eq!(downloaded.status, UpdateStatus::Verifying);
        assert_eq!(
            downloaded.checked_at.as_deref(),
            Some("2026-11-27T18:00:00Z")
        );

        let ready = downloaded.next(UpdaterEvent::Verified("3.0.0".into()), now);

        assert_eq!(ready.status, UpdateStatus::Ready);
        assert_eq!(ready.version.as_deref(), Some("3.0.0"));
    }

    #[test]
    fn progress_is_rounded_and_bounded_and_keeps_the_version() {
        let available =
            UpdateState::initial(true).next(UpdaterEvent::Available("3.0.0".into()), now);

        assert_eq!(
            available.next(UpdaterEvent::Progress(42.6), now).percent,
            Some(43)
        );
        assert_eq!(
            available.next(UpdaterEvent::Progress(180.0), now).percent,
            Some(100)
        );
        assert_eq!(
            available.next(UpdaterEvent::Progress(-3.0), now).percent,
            Some(0)
        );
        assert_eq!(
            available
                .next(UpdaterEvent::Progress(1.0), now)
                .version
                .as_deref(),
            Some("3.0.0")
        );
    }

    #[test]
    fn failures_name_their_cause() {
        let verifying =
            UpdateState::initial(true).next(UpdaterEvent::Downloaded("3.0.0".into()), now);

        let refused = verifying.next(UpdaterEvent::Refused("3.0.0".into()), now);
        assert_eq!(refused.failure, Some(UpdateFailure::Refused));
        assert_eq!(refused.version.as_deref(), Some("3.0.0"));

        let changed = verifying.next(UpdaterEvent::Changed, now);
        assert_eq!(changed.failure, Some(UpdateFailure::Changed));
        assert_eq!(changed.version.as_deref(), Some("3.0.0"));

        let failed = verifying.next(UpdaterEvent::Error, now);
        assert_eq!(failed.failure, Some(UpdateFailure::Failed));
        assert_eq!(failed.version, None);
        assert_eq!(failed.status, UpdateStatus::Error);
    }

    #[test]
    fn nothing_new_returns_to_idle_with_the_check_time() {
        let idle = UpdateState::initial(true)
            .next(UpdaterEvent::Checking, now)
            .next(UpdaterEvent::NotAvailable, now);

        assert_eq!(idle.status, UpdateStatus::Idle);
        assert!(idle.updates);
        assert_eq!(idle.checked_at.as_deref(), Some("2026-11-27T18:00:00Z"));
    }
}
