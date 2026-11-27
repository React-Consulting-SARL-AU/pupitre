use contract::License;
use gocompat::json::nullable;
use serde::{Deserialize, Serialize};
use sys::Sys;
use time::{Duration, OffsetDateTime};

const CACHE_MODE: u32 = 0o600;
const CACHE_DIR: u32 = 0o700;

pub(crate) const PLATFORM_VALID: &str = "valid";
pub(crate) const PLATFORM_GRACE: &str = "grace";
pub(crate) const PLATFORM_SUSPENDED: &str = "suspended";

/// The platform's last answer about the licence, and when it was read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cache {
    #[serde(deserialize_with = "nullable")]
    pub state: String,
    #[serde(with = "gocompat::time::json")]
    pub valid_until: OffsetDateTime,
    #[serde(with = "gocompat::time::json")]
    pub checked_at: OffsetDateTime,
}

impl Default for Cache {
    fn default() -> Cache {
        Cache { state: String::new(), valid_until: gocompat::time::ZERO, checked_at: gocompat::time::ZERO }
    }
}

pub fn read_cache(machine: &dyn Sys, path: &str) -> sys::Result<Cache> {
    let raw = machine.read_file(path)?;

    let cache: Cache = gocompat::json::unmarshal(&raw).map_err(|error| sys::Error::message(error.to_string()))?;
    if cache.checked_at == gocompat::time::ZERO {
        return Err(sys::Error::message("license cache without a read date"));
    }

    Ok(cache)
}

pub fn write_cache(machine: &dyn Sys, path: &str, cache: &Cache) -> sys::Result<()> {
    let mut raw = gocompat::json::marshal(cache);
    raw.push(b'\n');

    machine.mkdir_all(parent(path), CACHE_DIR)?;

    machine.write_file(path, &raw, CACHE_MODE)
}

/// path.Dir of the absolute paths the cache is kept at.
fn parent(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some(("", _)) => "/",
        Some((folder, _)) => folder,
        None => ".",
    }
}

impl Cache {
    /// Past the platform's 24-hour grant, the tolerance keeps everything running until seven days of silence.
    pub fn resolve(&self, now: OffsetDateTime, tolerance: Duration) -> License {
        if now - self.checked_at > tolerance {
            return License::Restricted;
        }

        match self.state.as_str() {
            PLATFORM_GRACE => License::Grace,
            PLATFORM_VALID if now > self.valid_until => License::Grace,
            PLATFORM_VALID => License::Valid,
            _ => License::Restricted,
        }
    }
}
