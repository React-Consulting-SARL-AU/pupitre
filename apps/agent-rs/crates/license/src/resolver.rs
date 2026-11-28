use std::sync::Arc;

use contract::License;
use sys::Sys;
use time::{Duration, OffsetDateTime};

use crate::cache::{Cache, PLATFORM_SUSPENDED, read_cache, write_cache};
use crate::{BUILD_LICENSE, State};

pub const DEFAULT_CACHE_PATH: &str = "/var/lib/pupitre/license.json";
pub const DEFAULT_TOLERANCE: Duration = Duration::days(7);

pub type Clock = Arc<dyn Fn() -> OffsetDateTime + Send + Sync>;

/// Empty paths, a zero tolerance and no clock take the defaults.
#[derive(Clone, Default)]
pub struct Options {
    pub sys: Option<Arc<dyn Sys>>,
    pub now: Option<Clock>,
    pub cache_path: String,
    pub token_path: String,
    pub tolerance: Duration,
}

/// Resolved from disk alone, the token and the platform's last answer, never the network.
pub struct Resolver {
    sys: Option<Arc<dyn Sys>>,
    now: Clock,
    cache_path: String,
    token_path: String,
    tolerance: Duration,
}

impl Resolver {
    pub fn new(options: Options) -> Resolver {
        let or = |value: String, default: &str| if value.is_empty() { default.to_string() } else { value };

        Resolver {
            sys: options.sys,
            now: options.now.unwrap_or_else(|| Arc::new(gocompat::time::now_local)),
            cache_path: or(options.cache_path, DEFAULT_CACHE_PATH),
            token_path: or(options.token_path, platform::DEFAULT_TOKEN_PATH),
            tolerance: if options.tolerance.is_zero() { DEFAULT_TOLERANCE } else { options.tolerance },
        }
    }

    pub fn state(&self) -> State {
        if BUILD_LICENSE == License::Dev {
            return State { license: License::Dev, enrolled: true };
        }

        let Some(machine) = self.sys.as_deref().filter(|machine| platform::enrolled(*machine, &self.token_path)) else {
            return State { license: License::Restricted, enrolled: false };
        };

        match read_cache(machine, &self.cache_path) {
            Ok(cache) => State { license: cache.resolve((self.now)(), self.tolerance), enrolled: true },
            Err(_) => State { license: License::Restricted, enrolled: true },
        }
    }

    pub fn current(&self) -> License {
        self.state().license
    }

    pub fn remember(&self, state: &platform::State) -> sys::Result<()> {
        self.write(&Cache { state: state.license.clone(), valid_until: state.valid_until, checked_at: (self.now)() })
    }

    pub fn suspend(&self) -> sys::Result<()> {
        self.write(&Cache { state: PLATFORM_SUSPENDED.to_string(), checked_at: (self.now)(), ..Cache::default() })
    }

    /// The zero time when the platform was never read.
    pub fn synced_at(&self) -> OffsetDateTime {
        self.sys
            .as_deref()
            .and_then(|machine| read_cache(machine, &self.cache_path).ok())
            .map_or(gocompat::time::ZERO, |cache| cache.checked_at)
    }

    fn write(&self, cache: &Cache) -> sys::Result<()> {
        let machine = self.sys.as_deref().ok_or_else(|| sys::Error::message("no machine to write to"))?;

        write_cache(machine, &self.cache_path, cache)
    }
}
