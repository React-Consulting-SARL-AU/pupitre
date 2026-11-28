use std::sync::{Arc, Mutex};

use contract::License;
use daemon::{DEFAULT_HOST_KEY_PATH, DEFAULT_KEYS_PATH, Daemon, Options, Synced};
use gocompat::context::Context as Channel;
use keys::{Target, Trust};
use license::Resolver;
use sys::fake::{FakeSys, SysContext};
use time::OffsetDateTime;
use time::macros::datetime;

use crate::devices::Device;
use crate::fake_platform::Platform;

pub const LAPTOP: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILykUfO8a7qKBQHbW/KSfnaTtl1nAJxVpOzifJBri1Hl jordan@laptop";
pub const OWN: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFYbYqYFCzS+wnaB9G7NkFuFRPlBRbxJqcVJ0m8OvXKp secours";
pub const HOST_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAINPmg2sJ7wUW1eUeGGiuIYbYVWH8ihu5xMt/M39EO4Bd root@vps";

pub const NOON: OffsetDateTime = datetime!(2026-09-04 12:00 UTC);

pub struct Bench {
    pub fake: FakeSys,
    pub platform: Platform,
    now: Arc<Mutex<OffsetDateTime>>,
    dir: tempfile::TempDir,
}

impl Bench {
    pub fn new(enrolled: bool) -> Bench {
        let fake = FakeSys::new();

        {
            let mut state = fake.lock();
            state.files.insert(DEFAULT_KEYS_PATH.to_string(), format!("{OWN}\n").into_bytes());
            state.files.insert(DEFAULT_HOST_KEY_PATH.to_string(), format!("{HOST_KEY}\n").into_bytes());

            if enrolled {
                state.files.insert(platform::DEFAULT_TOKEN_PATH.to_string(), b"jeton-de-serveur\n".to_vec());
            }
        }

        Bench { fake, platform: Platform::start(), now: Arc::new(Mutex::new(NOON)), dir: tempfile::tempdir().unwrap() }
    }

    pub fn now(&self) -> OffsetDateTime {
        *self.now.lock().unwrap()
    }

    pub fn advance(&self, by: time::Duration) {
        *self.now.lock().unwrap() += by;
    }

    pub fn clock(&self) -> modules::Clock {
        let now = self.now.clone();

        Arc::new(move || *now.lock().unwrap())
    }

    pub fn resolver(&self) -> Arc<Resolver> {
        Arc::new(Resolver::new(license::Options {
            sys: Some(Arc::new(self.fake.clone())),
            now: Some(self.clock()),
            ..license::Options::default()
        }))
    }

    pub fn options(&self) -> Options {
        Options {
            now: Some(self.clock()),
            platform: platform::Client { base_url: self.platform.url.clone(), ..platform::Client::default() },
            license: Some(self.resolver()),
            agent_version: "1.2.3".to_string(),
            arch: "amd64".to_string(),
            log_path: self.log_path(),
            euid: Some(Arc::new(|| 0)),
            ..Options::new(Arc::new(self.fake.clone()))
        }
    }

    pub fn agent(&self) -> Daemon {
        Daemon::new(self.options())
    }

    pub fn log_path(&self) -> String {
        self.dir.path().join("pupitre.log").to_string_lossy().into_owned()
    }

    pub fn journal(&self) -> String {
        std::fs::read_to_string(self.log_path()).unwrap_or_default()
    }

    pub fn file(&self, path: &str) -> Option<String> {
        self.fake.lock().files.get(path).map(|raw| String::from_utf8_lossy(raw).into_owned())
    }

    pub fn authorized(&self) -> String {
        self.file(DEFAULT_KEYS_PATH).unwrap_or_default()
    }

    pub fn sync(&self, agent: &Daemon) -> Synced {
        agent.sync(&Channel::background()).unwrap_or_else(|error| panic!("sync: {error}"))
    }

    pub fn trusting(&self, devices: &[&Device]) {
        let ctx = SysContext::new(&self.fake);
        let mut trust = self.trust();

        let mut block = keys::listed(&ctx, keys::DEFAULT_PATH);
        for device in devices {
            trust.add(&device.key(), keys::VIA_ONBOARDING, self.now());
            block.push(device.key());
        }

        trust.save(&ctx, keys::DEFAULT_SIGNERS_PATH, self.now()).unwrap();
        keys::sync(&ctx, &Target { path: keys::DEFAULT_PATH.to_string(), owner: String::new() }, &block).unwrap();
    }

    pub fn trust(&self) -> Trust {
        keys::load_trust(&self.fake, keys::DEFAULT_SIGNERS_PATH).unwrap()
    }

    pub fn opens(&self, device: &Device) -> bool {
        self.authorized().contains(&device.line)
    }

    /// Resolved as a release build would: a dev build answers its own license whatever the cache holds.
    pub fn recorded(&self) -> License {
        license::read_cache(&self.fake, license::DEFAULT_CACHE_PATH)
            .map_or(License::Restricted, |cache| cache.resolve(self.now(), license::DEFAULT_TOLERANCE))
    }
}
