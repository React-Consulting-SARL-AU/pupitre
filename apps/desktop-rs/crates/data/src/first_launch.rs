use std::fs;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};

use crate::files::{FileModes, render, write_atomically};
use crate::import::{
    ElectronFolder, ImportReport, Importer, Inventory, SecretSink, electron_folders, inventory,
};
use crate::local_storage::LocalStorage;
use crate::safe_storage::ElectronUnsealer;

/// Written once an import ran: the app offers it again only when this is absent.
pub const MARKER: &str = "imported-from-electron.json";

const KEYRING_PREFIX: &[u8] = b"v11";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Mac,
    Linux,
    Windows,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Mac
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

/// What the system will ask the user while secrets are read; the UI says it before the import starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeychainPrompt {
    /// macOS asks to let this app read the Keychain item of that name.
    MacKeychain { item: String },
    /// The Secret Service may ask to unlock the keyring holding Electron's password.
    SecretService { application: String },
}

#[derive(Debug, PartialEq)]
pub struct ImportPlan {
    pub source: ElectronFolder,
    pub inventory: Inventory,
    pub prompt: Option<KeychainPrompt>,
}

impl ImportPlan {
    pub fn is_empty(&self) -> bool {
        let found = &self.inventory;

        found.stores.is_empty()
            && found.keys.is_empty()
            && !found.known_hosts
            && found.sealed.is_empty()
            && found.access.is_empty()
            && !found.local_storage
    }
}

#[derive(Debug)]
pub struct FirstLaunchResult {
    pub report: ImportReport,
    /// The renderer's settings as raw strings, for each screen to map; `None` when unreadable.
    pub local_storage: Option<LocalStorage>,
}

fn has_keyring_values(source: &Path, found: &Inventory) -> bool {
    let sealed_files = found.sealed.iter().any(|(relative, _)| {
        fs::read(source.join(relative)).is_ok_and(|bytes| bytes.starts_with(KEYRING_PREFIX))
    });

    let access_values = found.access.iter().any(|server| {
        let Ok(text) = fs::read_to_string(source.join(format!("access/{server}.json"))) else {
            return false;
        };
        let Ok(Value::Object(record)) = serde_json::from_str::<Value>(&text) else {
            return false;
        };

        record
            .get("keys")
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(|keys| keys.values())
            .filter_map(Value::as_str)
            .any(|sealed| {
                BASE64
                    .decode(sealed)
                    .is_ok_and(|bytes| bytes.starts_with(KEYRING_PREFIX))
            })
    });

    sealed_files || access_values
}

/// Lists what an Electron folder holds, reading names and prefixes only: nothing is unsealed, nothing prompts.
pub fn plan(source: &ElectronFolder, platform: Platform) -> ImportPlan {
    let found = inventory(&source.path);
    let sealed = !found.sealed.is_empty() || !found.access.is_empty();

    let prompt = match platform {
        Platform::Mac if sealed => Some(KeychainPrompt::MacKeychain {
            item: format!("{} Safe Storage", source.app_name),
        }),
        Platform::Linux if has_keyring_values(&source.path, &found) => {
            Some(KeychainPrompt::SecretService {
                application: source.app_name.to_owned(),
            })
        }
        _ => None,
    };

    ImportPlan {
        source: source.clone(),
        inventory: found,
        prompt,
    }
}

/// When the import is offered: at launch it stays quiet once run or declined; asked for later it always lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    AtLaunch,
    OnDemand,
}

fn leave_marker(destination: &Path, mut marker: Value) -> io::Result<()> {
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());

    marker["at"] = Value::from(at);

    write_atomically(
        &destination.join(MARKER),
        render(&marker),
        FileModes::default(),
    )
}

/// "Start without them": not offered again at launch, still listed with `Offer::OnDemand`.
pub fn decline(destination: &Path) -> io::Result<()> {
    leave_marker(destination, json!({ "declined": true }))
}

/// One plan per Electron folder found, production first, leaving out folders with nothing to take.
pub fn pending(
    app_data: &Path,
    destination: &Path,
    platform: Platform,
    offer: Offer,
) -> io::Result<Vec<ImportPlan>> {
    if offer == Offer::AtLaunch && destination.join(MARKER).exists() {
        return Ok(Vec::new());
    }

    Ok(electron_folders(app_data)?
        .iter()
        .map(|source| plan(source, platform))
        .filter(|planned| !planned.is_empty())
        .collect())
}

/// Takes everything the plan lists, never touching the Electron folder, then leaves the marker.
pub fn run(
    planned: &ImportPlan,
    destination: &Path,
    unsealer: &ElectronUnsealer,
    secrets: &mut dyn SecretSink,
) -> io::Result<FirstLaunchResult> {
    let importer = Importer {
        source: &planned.source,
        destination,
        unsealer,
    };

    let report = importer.run(secrets);
    let local_storage = importer.local_storage().ok();

    leave_marker(
        destination,
        json!({ "from": planned.source.path.to_string_lossy() }),
    )?;

    Ok(FirstLaunchResult {
        report,
        local_storage,
    })
}

/// This system's real unsealer: reading its password may prompt the user, so it is built only once they agreed.
#[cfg(target_os = "macos")]
pub fn system_unsealer(source: &ElectronFolder) -> ElectronUnsealer<'static> {
    use crate::safe_storage::Scheme;
    use crate::system_passwords::MacSafeStorage;

    ElectronUnsealer::new(Scheme::Mac {
        passwords: &MacSafeStorage,
        app_name: source.app_name.to_owned(),
    })
}

/// This system's real unsealer: reading its password may prompt the user, so it is built only once they agreed.
#[cfg(target_os = "linux")]
pub fn system_unsealer(source: &ElectronFolder) -> ElectronUnsealer<'static> {
    use crate::safe_storage::Scheme;
    use crate::system_passwords::LinuxSafeStorage;

    ElectronUnsealer::new(Scheme::Linux {
        passwords: Some(&LinuxSafeStorage),
        app_name: source.app_name.to_owned(),
    })
}

/// This system's real unsealer: the key comes from `Local State`, unprotected by DPAPI without a prompt.
#[cfg(windows)]
pub fn system_unsealer(source: &ElectronFolder) -> ElectronUnsealer<'static> {
    use crate::safe_storage::{Scheme, windows_master_key};
    use crate::system_passwords::PowerShellDpapi;

    let key = fs::read_to_string(source.path.join("Local State"))
        .ok()
        .and_then(|state| windows_master_key(&state, &PowerShellDpapi));

    ElectronUnsealer::new(Scheme::Windows { key })
}
