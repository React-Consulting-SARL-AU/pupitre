//! The access keys this computer created: drawn here, hashed here, kept here; the server only receives the hash.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use data::access::AccessVault;
use gpui::{App, Global};
use sha2::{Digest, Sha256};

use crate::runtime::secrets::Secrets;
use crate::runtime::{Runtime, Source};

/// `packages/shared/src/agent-protocol/access.ts`.
pub const ACCESS_KEY_PREFIX: &str = "ppk_";
pub const ACCESS_KEY_ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
pub const ACCESS_KEY_ID_LENGTH: usize = 12;
pub const ACCESS_KEY_SECRET_LENGTH: usize = 32;
pub const ACCESS_KEY_NAME_MAX: usize = 80;
pub const ACCESS_HEADER: &str = "Pupitre-Key";
pub const ACCESS_QUERY: &str = "pupitre_key";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RunKeys {
    device: Option<String>,
    keys: Vec<(String, String)>,
}

/// Our own folder lists the keys beside the keychain; the demo and the Electron folder keep them for the run.
enum Keeping {
    Disk(AccessVault),
    Run(BTreeMap<String, RunKeys>),
}

#[derive(Clone)]
pub struct HeldKeys {
    keeping: Arc<Mutex<Keeping>>,
    secrets: Secrets,
}

impl Global for HeldKeys {}

/// Each character drawn uniformly: a byte past the last whole run of the alphabet is drawn again.
fn drawn(length: usize) -> String {
    let size = ACCESS_KEY_ALPHABET.len();
    let ceiling = 256 - 256 % size;
    let mut value = String::with_capacity(length);

    while value.len() < length {
        let mut byte = [0u8; 1];

        getrandom::fill(&mut byte).unwrap_or_else(|error| panic!("no system randomness: {error}"));

        if usize::from(byte[0]) < ceiling {
            value.push(char::from(ACCESS_KEY_ALPHABET[usize::from(byte[0]) % size]));
        }
    }

    value
}

/// `(id, key)`: the id is public, the key opens the gate.
pub fn new_key() -> (String, String) {
    let id = drawn(ACCESS_KEY_ID_LENGTH);
    let key = format!(
        "{ACCESS_KEY_PREFIX}{id}_{}",
        drawn(ACCESS_KEY_SECRET_LENGTH)
    );

    (id, key)
}

pub fn hash_of(key: &str) -> String {
    Sha256::digest(key.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The address keeps its path and query; the key is added as the last parameter.
pub fn with_key(address: &str, key: &str) -> String {
    let (base, fragment) = address
        .split_once('#')
        .map_or((address, None), |(base, fragment)| (base, Some(fragment)));
    let joined = match base.split_once('?') {
        Some((_, query)) if !query.is_empty() => format!("{base}&{ACCESS_QUERY}={key}"),
        Some((path, _)) => format!("{path}?{ACCESS_QUERY}={key}"),
        None => format!("{base}?{ACCESS_QUERY}={key}"),
    };

    fragment.map_or(joined.clone(), |fragment| format!("{joined}#{fragment}"))
}

impl HeldKeys {
    pub fn get(cx: &mut App) -> Self {
        if let Some(held) = cx.try_global::<Self>() {
            return held.clone();
        }

        let keeping = match &Runtime::get(cx).source {
            Source::Own(folder) => Keeping::Disk(AccessVault::new(folder.join("access"))),
            Source::Demo | Source::Electron(_) => Keeping::Run(BTreeMap::new()),
        };
        let held = Self {
            keeping: Arc::new(Mutex::new(keeping)),
            secrets: Secrets::get(cx),
        };

        cx.set_global(held.clone());
        held
    }

    #[cfg(test)]
    pub fn for_tests() -> Self {
        Self {
            keeping: Arc::new(Mutex::new(Keeping::Run(BTreeMap::new()))),
            secrets: Secrets::for_tests(),
        }
    }

    fn keeping(&self) -> MutexGuard<'_, Keeping> {
        self.keeping.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn keep(&self, server: &str, id: &str, key: &str, device: bool) -> Result<(), String> {
        let mut vault = self.secrets.vault();

        match &mut *self.keeping() {
            Keeping::Disk(keys) => keys
                .keep(&mut vault, server, id, key, device)
                .map_err(|error| error.to_string()),
            Keeping::Run(servers) => {
                let held = servers.entry(server.to_owned()).or_default();

                held.keys.retain(|(kept, _)| kept != id);
                held.keys.push((id.to_owned(), key.to_owned()));

                if device {
                    held.device = Some(id.to_owned());
                }

                Ok(())
            }
        }
    }

    pub fn forget(&self, server: &str, id: &str) {
        let mut vault = self.secrets.vault();

        match &mut *self.keeping() {
            Keeping::Disk(keys) => {
                if let Err(error) = keys.forget(&mut vault, server, id) {
                    log::warn!("an access key was not forgotten: {error}");
                }
            }
            Keeping::Run(servers) => {
                if let Some(held) = servers.get_mut(server) {
                    held.keys.retain(|(kept, _)| kept != id);

                    if held.device.as_deref() == Some(id) {
                        held.device = None;
                    }
                }
            }
        }
    }

    /// A key the server no longer lists was revoked from another computer: it is forgotten here too.
    pub fn keep_only(&self, server: &str, listed: &[String]) {
        let mut vault = self.secrets.vault();

        match &mut *self.keeping() {
            Keeping::Disk(keys) => {
                if let Err(error) = keys.keep_only(&mut vault, server, listed) {
                    log::warn!("revoked access keys were not forgotten: {error}");
                }
            }
            Keeping::Run(servers) => {
                if let Some(held) = servers.get_mut(server) {
                    held.keys.retain(|(id, _)| listed.contains(id));
                    held.device = held.device.take().filter(|id| listed.contains(id));
                }
            }
        }
    }

    pub fn held(&self, server: &str) -> Vec<String> {
        let vault = self.secrets.vault();

        match &mut *self.keeping() {
            Keeping::Disk(keys) => keys.held(&vault, server).unwrap_or_default(),
            Keeping::Run(servers) => servers
                .get(server)
                .map(|held| held.keys.iter().map(|(id, _)| id.clone()).collect())
                .unwrap_or_default(),
        }
    }

    pub fn key(&self, server: &str, id: &str) -> Option<String> {
        let vault = self.secrets.vault();

        match &mut *self.keeping() {
            Keeping::Disk(keys) => keys.key(&vault, server, id).ok().flatten(),
            Keeping::Run(servers) => servers.get(server).and_then(|held| {
                held.keys
                    .iter()
                    .find(|(kept, _)| kept == id)
                    .map(|(_, key)| key.clone())
            }),
        }
    }

    pub fn device_key(&self, server: &str) -> Option<String> {
        let vault = self.secrets.vault();

        match &mut *self.keeping() {
            Keeping::Disk(keys) => keys.device_key(&vault, server).ok().flatten(),
            Keeping::Run(servers) => servers.get(server).and_then(|held| {
                let device = held.device.as_deref()?;

                held.keys
                    .iter()
                    .find(|(id, _)| id == device)
                    .map(|(_, key)| key.clone())
            }),
        }
    }

    /// The id of this computer's own key, read from the key itself.
    pub fn device(&self, server: &str) -> Option<String> {
        self.device_key(server)?
            .strip_prefix(ACCESS_KEY_PREFIX)?
            .split_once('_')
            .map(|(id, _)| id.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawn_key_carries_its_id_and_hashes_to_sixty_four_hex_digits() {
        let (id, key) = new_key();

        assert_eq!(id.len(), ACCESS_KEY_ID_LENGTH);
        assert!(key.starts_with(&format!("{ACCESS_KEY_PREFIX}{id}_")));
        assert_eq!(key.len(), ACCESS_KEY_PREFIX.len() + 12 + 1 + 32);
        assert_eq!(hash_of(&key).len(), 64);
        assert_ne!(new_key().1, key);
    }

    #[test]
    fn the_key_joins_the_query_without_losing_it() {
        assert_eq!(
            with_key("https://app.example/", "ppk_a_b"),
            "https://app.example/?pupitre_key=ppk_a_b"
        );
        assert_eq!(
            with_key("https://app.example/path?x=1#top", "k"),
            "https://app.example/path?x=1&pupitre_key=k#top"
        );
    }

    #[test]
    fn a_key_the_server_no_longer_lists_is_forgotten_and_the_device_with_it() {
        let held = HeldKeys::for_tests();

        held.keep("s1", "aaaaaaaaaaaa", "ppk_aaaaaaaaaaaa_x", true)
            .unwrap_or_else(|error| panic!("{error}"));
        held.keep("s1", "bbbbbbbbbbbb", "ppk_bbbbbbbbbbbb_y", false)
            .unwrap_or_else(|error| panic!("{error}"));

        assert_eq!(held.device("s1").as_deref(), Some("aaaaaaaaaaaa"));

        held.keep_only("s1", &["bbbbbbbbbbbb".to_owned()]);

        assert_eq!(held.held("s1"), ["bbbbbbbbbbbb"]);
        assert!(held.device("s1").is_none());
        assert!(held.key("s1", "aaaaaaaaaaaa").is_none());
    }
}
