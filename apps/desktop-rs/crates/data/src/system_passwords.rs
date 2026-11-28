//! The real lookups behind `SafeStoragePasswords` and `Dpapi`. Each reads only, may prompt the user, and is never run by tests.

#[cfg(target_os = "macos")]
use crate::safe_storage::SafeStoragePasswords;

/// Chromium's Keychain item: service "<app> Safe Storage", account "<app> Key"; older Electron builds wrote account "<app>".
#[cfg(target_os = "macos")]
pub struct MacSafeStorage;

#[cfg(target_os = "macos")]
impl SafeStoragePasswords for MacSafeStorage {
    fn password(&self, app_name: &str) -> Option<String> {
        let service = format!("{app_name} Safe Storage");

        [format!("{app_name} Key"), app_name.to_owned()]
            .iter()
            .find_map(|account| {
                keyring::Entry::new(&service, account)
                    .ok()?
                    .get_password()
                    .ok()
            })
    }
}

/// Chromium's `KeyStorageLibsecret`: schema `chrome_libsecret_os_crypt_password_v2` (name not matched), attribute `application` = the app name.
#[cfg(target_os = "linux")]
pub struct LinuxSafeStorage;

#[cfg(target_os = "linux")]
impl crate::safe_storage::SafeStoragePasswords for LinuxSafeStorage {
    fn password(&self, app_name: &str) -> Option<String> {
        use std::collections::HashMap;

        use secret_service::EncryptionType;
        use secret_service::blocking::SecretService;

        let service = SecretService::connect(EncryptionType::Dh).ok()?;
        let found = service
            .search_items(HashMap::from([("application", app_name)]))
            .ok()?;

        found
            .unlocked
            .iter()
            .chain(found.locked.iter())
            .find_map(|item| {
                item.ensure_unlocked().ok()?;

                String::from_utf8(item.get_secret().ok()?).ok()
            })
    }
}

/// `CryptUnprotectData` through PowerShell's `ProtectedData`: this crate forbids `unsafe`, so no direct FFI.
#[cfg(windows)]
pub struct PowerShellDpapi;

#[cfg(windows)]
impl crate::safe_storage::Dpapi for PowerShellDpapi {
    fn unprotect(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        use std::io::Write;
        use std::process::{Command, Stdio};

        use base64::Engine;
        use base64::engine::general_purpose::STANDARD as BASE64;

        const SCRIPT: &str = "Add-Type -AssemblyName System.Security; \
            $in = [Convert]::FromBase64String([Console]::In.ReadToEnd().Trim()); \
            $out = [Security.Cryptography.ProtectedData]::Unprotect($in, $null, 'CurrentUser'); \
            [Console]::Out.Write([Convert]::ToBase64String($out))";

        let mut child = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;

        child
            .stdin
            .take()?
            .write_all(BASE64.encode(sealed).as_bytes())
            .ok()?;

        let output = child.wait_with_output().ok()?;

        if !output.status.success() {
            return None;
        }

        BASE64
            .decode(String::from_utf8(output.stdout).ok()?.trim())
            .ok()
    }
}
