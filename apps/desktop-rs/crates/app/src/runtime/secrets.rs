use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use data::secrets::{KeyringSecretStore, MemorySecretStore, SecretStore};
use data::vault::Vault;
use gpui::{App, Global};

use crate::runtime::folder::bundle_id_of;
use crate::runtime::{Runtime, Source};

/// The keychain service this app's own secrets live under: the own folder's bundle id, so a trial identity
/// never reads or writes the installed app's.
pub fn secrets_service(own: &Path) -> String {
    bundle_id_of(own)
}

/// The account token, connection tokens, sudo passwords and access keys, one vault for the whole run.
#[derive(Clone)]
pub struct Secrets(Arc<Mutex<Vault>>);

impl Global for Secrets {}

impl Secrets {
    /// The own folder keeps secrets in the keychain; the demo and the Electron folder keep them for the run only.
    pub fn for_source(source: &Source) -> Self {
        let store: Box<dyn SecretStore> = match source {
            Source::Own(own) => Box::new(KeyringSecretStore::new(secrets_service(own))),
            Source::Demo | Source::Electron(_) => Box::new(MemorySecretStore::default()),
        };

        Self(Arc::new(Mutex::new(Vault::new(store))))
    }

    /// Set at boot, so the launcher's privileged channel and the screens share it.
    pub fn get(cx: &mut App) -> Self {
        if let Some(held) = cx.try_global::<Self>() {
            return held.clone();
        }

        let secrets = Self::for_source(&Runtime::get(cx).source);

        cx.set_global(secrets.clone());
        secrets
    }

    #[cfg(test)]
    pub fn for_tests() -> Self {
        Self::for_source(&Source::Demo)
    }

    pub fn vault(&self) -> MutexGuard<'_, Vault> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
