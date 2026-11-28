use std::path::{Path, PathBuf};

use semver::Version;

use crate::feed::{Build, Manifest, Target};
use crate::state::{UpdateState, UpdaterEvent};
use crate::verify::{Refusal, ReleaseKey, sha256_hex, signed_app_message};

pub trait Artefacts {
    fn fetch(&self, url: &str) -> Result<Vec<u8>, String>;

    /// `bytes` is what the feed announces: a server that sends more is cut off, not trusted.
    fn download(
        &self,
        url: &str,
        bytes: u64,
        into: &Path,
        progress: &mut dyn FnMut(f64),
    ) -> Result<(), String>;
}

/// Swaps the verified build in, keeps the previous one for the launch guard, and relaunches.
pub trait Installer {
    fn apply(&self, update: &VerifiedUpdate) -> Result<(), String>;
}

impl Installer for Box<dyn Installer + Send> {
    fn apply(&self, update: &VerifiedUpdate) -> Result<(), String> {
        self.as_ref().apply(update)
    }
}

pub struct UpdaterConfig {
    pub downloads_url: String,
    pub channel: String,
    pub key: ReleaseKey,
    pub current: String,
    pub target: Target,
    pub staging: PathBuf,
}

impl UpdaterConfig {
    pub fn feed_url(&self) -> String {
        format!(
            "{}/app/{}/release.json",
            self.downloads_url.trim_end_matches('/'),
            self.channel
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedUpdate {
    pub version: String,
    pub file: PathBuf,
    pub format: String,
    pub sha256: String,
}

pub struct Updater<A: Artefacts, I: Installer> {
    config: UpdaterConfig,
    artefacts: A,
    installer: I,
    state: UpdateState,
    verified: Option<VerifiedUpdate>,
}

fn newer(offered: &str, current: &str) -> Result<Version, Refusal> {
    let not_newer = || Refusal::NotNewer {
        offered: offered.to_owned(),
        current: current.to_owned(),
    };
    let offered_version = Version::parse(offered).map_err(|_| Refusal::BadFeed)?;
    let current_version = Version::parse(current).map_err(|_| not_newer())?;

    if offered_version > current_version {
        Ok(offered_version)
    } else {
        Err(not_newer())
    }
}

fn file_name(url: &str) -> Result<&str, Refusal> {
    let name = url.rsplit('/').next().unwrap_or_default();

    if name.is_empty() || name.starts_with('.') || name.contains('\\') {
        return Err(Refusal::BadFeed);
    }

    Ok(name)
}

fn check_bytes(
    bytes: &[u8],
    version: &str,
    build: &Build,
    key: &ReleaseKey,
) -> Result<String, Refusal> {
    let found = bytes.len() as u64;

    if found != build.bytes {
        return Err(Refusal::WrongSize {
            expected: build.bytes,
            found,
        });
    }

    let sha256 = sha256_hex(bytes);

    if sha256 != build.sha256 {
        return Err(Refusal::WrongDigest);
    }

    let message = signed_app_message(version, &build.os, &build.arch, &sha256);

    if !key.holds(&message, &build.signature) {
        return Err(Refusal::BadSignature);
    }

    Ok(sha256)
}

impl<A: Artefacts, I: Installer> Updater<A, I> {
    pub fn new(config: UpdaterConfig, artefacts: A, installer: I) -> Self {
        Self {
            config,
            artefacts,
            installer,
            state: UpdateState::initial(true),
            verified: None,
        }
    }

    pub fn state(&self) -> &UpdateState {
        &self.state
    }

    fn moved(&mut self, event: UpdaterEvent, now: &dyn Fn() -> String) {
        self.state = self.state.next(event, now);
    }

    pub fn check(&mut self, now: &dyn Fn() -> String) -> Result<Option<VerifiedUpdate>, Refusal> {
        self.verified = None;
        self.moved(UpdaterEvent::Checking, now);

        let fetched = self.artefacts.fetch(&self.config.feed_url());
        let Ok(raw) = fetched else {
            self.moved(UpdaterEvent::Error, now);
            return Err(Refusal::BadFeed);
        };

        let outcome = self.vet(&raw, now);

        match &outcome {
            Ok(Some(update)) => self.moved(UpdaterEvent::Verified(update.version.clone()), now),
            Ok(None) => self.moved(UpdaterEvent::NotAvailable, now),
            Err(Refusal::BadSignature | Refusal::WrongDigest | Refusal::WrongSize { .. }) => {
                let version = self.state.version.clone().unwrap_or_default();
                self.moved(UpdaterEvent::Refused(version), now);
            }
            Err(_) => self.moved(UpdaterEvent::Error, now),
        }

        if let Ok(Some(update)) = &outcome {
            self.verified = Some(update.clone());
        }

        outcome
    }

    fn vet(
        &mut self,
        raw: &[u8],
        now: &dyn Fn() -> String,
    ) -> Result<Option<VerifiedUpdate>, Refusal> {
        let manifest = Manifest::parse(raw)?;

        match newer(&manifest.version, &self.config.current) {
            Err(Refusal::NotNewer { .. }) => return Ok(None),
            other => other?,
        };

        let build = manifest.build_for(&self.config.target)?.clone();
        let file = self.config.staging.join(file_name(&build.url)?);

        self.moved(UpdaterEvent::Available(manifest.version.clone()), now);

        let mut percents = Vec::new();
        let downloaded = self
            .artefacts
            .download(&build.url, build.bytes, &file, &mut |percent| {
                percents.push(percent)
            });

        for percent in percents {
            self.moved(UpdaterEvent::Progress(percent), now);
        }

        downloaded.map_err(|_| Refusal::BadFeed)?;
        self.moved(UpdaterEvent::Downloaded(manifest.version.clone()), now);

        let bytes = std::fs::read(&file).map_err(|_| Refusal::BadFeed)?;
        let checked = check_bytes(&bytes, &manifest.version, &build, &self.config.key);

        let Ok(sha256) = checked else {
            let _ = std::fs::remove_file(&file);
            return checked.map(|_| None);
        };

        Ok(Some(VerifiedUpdate {
            version: manifest.version,
            file,
            format: build.format,
            sha256,
        }))
    }

    /// The bytes are read again right before applying: a file swapped since `check` is never installed.
    pub fn install(&mut self, now: &dyn Fn() -> String) -> Result<(), Refusal> {
        let Some(update) = self.verified.clone() else {
            return Err(Refusal::Changed);
        };

        let still = std::fs::read(&update.file)
            .map(|bytes| sha256_hex(&bytes))
            .ok();

        if still.as_deref() != Some(update.sha256.as_str()) {
            self.verified = None;
            self.moved(UpdaterEvent::Changed, now);
            return Err(Refusal::Changed);
        }

        if self.installer.apply(&update).is_err() {
            self.moved(UpdaterEvent::Error, now);
            return Err(Refusal::NotApplied);
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use super::*;
    use crate::state::{UpdateFailure, UpdateStatus};
    use crate::verify::tests::{release_key, sign};

    const FEED: &str = "https://downloads.test/app/stable/release.json";
    const ARTEFACT: &str = "https://downloads.test/app/3.0.0/Pupitre-3.0.0-arm64.app.tar.gz";

    #[derive(Default)]
    struct FakeFeed {
        files: HashMap<String, Vec<u8>>,
    }

    impl Artefacts for FakeFeed {
        fn fetch(&self, url: &str) -> Result<Vec<u8>, String> {
            self.files.get(url).cloned().ok_or_else(|| "404".to_owned())
        }

        fn download(
            &self,
            url: &str,
            _announced: u64,
            into: &Path,
            progress: &mut dyn FnMut(f64),
        ) -> Result<(), String> {
            let bytes = self.fetch(url)?;

            progress(50.0);
            std::fs::write(into, bytes).map_err(|error| error.to_string())?;
            progress(100.0);

            Ok(())
        }
    }

    #[derive(Default)]
    struct FakeInstaller {
        applied: RefCell<Vec<VerifiedUpdate>>,
    }

    impl Installer for &FakeInstaller {
        fn apply(&self, update: &VerifiedUpdate) -> Result<(), String> {
            self.applied.borrow_mut().push(update.clone());
            Ok(())
        }
    }

    struct Release {
        version: &'static str,
        payload: Vec<u8>,
        signed_payload: Vec<u8>,
        signed_version: &'static str,
        signed_arch: &'static str,
        stated_bytes: Option<u64>,
        stated_payload: Option<Vec<u8>>,
    }

    fn release() -> Release {
        Release {
            version: "3.0.0",
            payload: b"new app".to_vec(),
            signed_payload: b"new app".to_vec(),
            signed_version: "3.0.0",
            signed_arch: "arm64",
            stated_bytes: None,
            stated_payload: None,
        }
    }

    fn feed(release: &Release) -> FakeFeed {
        let stated = release
            .stated_payload
            .clone()
            .unwrap_or_else(|| release.payload.clone());
        let signature = sign(&signed_app_message(
            release.signed_version,
            "macos",
            release.signed_arch,
            &sha256_hex(&release.signed_payload),
        ));
        let manifest = serde_json::json!({
            "version": release.version,
            "notes": "notes",
            "builds": [{
                "os": "macos",
                "arch": "arm64",
                "format": "tar.gz",
                "url": ARTEFACT,
                "bytes": release.stated_bytes.unwrap_or(stated.len() as u64),
                "sha256": sha256_hex(&stated),
                "signature": signature,
            }],
        });

        FakeFeed {
            files: HashMap::from([
                (FEED.to_owned(), manifest.to_string().into_bytes()),
                (ARTEFACT.to_owned(), release.payload.clone()),
            ]),
        }
    }

    fn config(staging: &Path) -> UpdaterConfig {
        UpdaterConfig {
            downloads_url: "https://downloads.test/".into(),
            channel: "stable".into(),
            key: release_key(),
            current: "2.7.0".into(),
            target: Target {
                os: "macos".into(),
                arch: "arm64".into(),
            },
            staging: staging.to_owned(),
        }
    }

    fn now() -> String {
        "2026-11-27T18:00:00Z".into()
    }

    fn check(
        release: &Release,
    ) -> (
        Result<Option<VerifiedUpdate>, Refusal>,
        UpdateState,
        PathBuf,
    ) {
        let staging = tempfile::tempdir().expect("tempdir");
        let installer = FakeInstaller::default();
        let mut updater = Updater::new(config(staging.path()), feed(release), &installer);
        let outcome = updater.check(&now);

        (
            outcome,
            updater.state().clone(),
            staging.path().join("Pupitre-3.0.0-arm64.app.tar.gz"),
        )
    }

    #[test]
    fn a_signed_newer_build_is_verified_and_ready() {
        let (outcome, state, file) = check(&release());
        let update = outcome.expect("verified").expect("an update");

        assert_eq!(update.version, "3.0.0");
        assert_eq!(update.file, file);
        assert_eq!(state.status, UpdateStatus::Ready);
    }

    #[test]
    fn a_tampered_download_is_refused_and_removed() {
        let tampered = Release {
            payload: b"bad app".to_vec(),
            stated_payload: Some(b"new app".to_vec()),
            ..release()
        };
        let (outcome, state, file) = check(&tampered);

        assert_eq!(outcome, Err(Refusal::WrongDigest));
        assert_eq!(state.failure, Some(UpdateFailure::Refused));
        assert!(!file.exists());
    }

    #[test]
    fn a_wrong_size_is_refused() {
        let (outcome, _, _) = check(&Release {
            stated_bytes: Some(3),
            ..release()
        });

        assert_eq!(
            outcome,
            Err(Refusal::WrongSize {
                expected: 3,
                found: 7
            })
        );
    }

    #[test]
    fn a_feed_that_states_the_evil_digest_still_fails_the_signature() {
        let evil = b"evil app".to_vec();
        let (outcome, state, _) = check(&Release {
            payload: evil.clone(),
            stated_payload: Some(evil),
            ..release()
        });

        assert_eq!(outcome, Err(Refusal::BadSignature));
        assert_eq!(state.failure, Some(UpdateFailure::Refused));
    }

    #[test]
    fn a_signature_for_another_version_or_chip_is_refused() {
        let other_version = Release {
            signed_version: "3.0.1",
            ..release()
        };
        let other_chip = Release {
            signed_arch: "x64",
            ..release()
        };

        assert_eq!(check(&other_version).0, Err(Refusal::BadSignature));
        assert_eq!(check(&other_chip).0, Err(Refusal::BadSignature));
    }

    #[test]
    fn an_older_or_equal_version_is_never_downloaded() {
        for version in ["2.7.0", "2.6.9", "1.0.0"] {
            let (outcome, state, file) = check(&Release {
                version,
                signed_version: version,
                ..release()
            });

            assert_eq!(outcome, Ok(None));
            assert_eq!(state.status, UpdateStatus::Idle);
            assert!(!file.exists());
        }
    }

    #[test]
    fn an_unreadable_feed_is_an_error() {
        let staging = tempfile::tempdir().expect("tempdir");
        let installer = FakeInstaller::default();
        let mut updater = Updater::new(config(staging.path()), FakeFeed::default(), &installer);

        assert_eq!(updater.check(&now), Err(Refusal::BadFeed));
        assert_eq!(updater.state().failure, Some(UpdateFailure::Failed));
    }

    #[test]
    fn install_applies_only_the_bytes_that_were_verified() {
        let staging = tempfile::tempdir().expect("tempdir");
        let installer = FakeInstaller::default();
        let mut updater = Updater::new(config(staging.path()), feed(&release()), &installer);

        let update = updater.check(&now).expect("verified").expect("an update");
        std::fs::write(&update.file, b"swapped").expect("swap");

        assert_eq!(updater.install(&now), Err(Refusal::Changed));
        assert_eq!(updater.state().failure, Some(UpdateFailure::Changed));
        assert!(installer.applied.borrow().is_empty());
        assert_eq!(updater.install(&now), Err(Refusal::Changed));
    }

    #[test]
    fn install_hands_the_verified_build_to_the_installer() {
        let staging = tempfile::tempdir().expect("tempdir");
        let installer = FakeInstaller::default();
        let mut updater = Updater::new(config(staging.path()), feed(&release()), &installer);

        let update = updater.check(&now).expect("verified").expect("an update");

        assert_eq!(updater.install(&now), Ok(()));
        assert_eq!(installer.applied.borrow().as_slice(), [update]);
    }

    #[test]
    fn the_feed_lives_in_the_channel_folder() {
        assert_eq!(config(Path::new("/x")).feed_url(), FEED);
    }

    #[test]
    fn a_feed_naming_a_path_outside_staging_is_refused() {
        assert_eq!(file_name("https://x/app/3.0.0/.."), Err(Refusal::BadFeed));
        assert_eq!(file_name("https://x/app/3.0.0/"), Err(Refusal::BadFeed));
        assert_eq!(file_name("https://x/a\\..\\b"), Err(Refusal::BadFeed));
    }
}
