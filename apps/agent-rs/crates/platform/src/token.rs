use sys::Sys;

use crate::client::Client;
use crate::error::StoreError;
use crate::{DEFAULT_BASE_URL_PATH, DEFAULT_SERVER_ID_PATH, DEFAULT_TOKEN_PATH};

const TOKEN_MODE: u32 = 0o600;
const TOKEN_DIR: u32 = 0o700;

/// The address is not a secret, and its folder is already root's own.
const URL_MODE: u32 = 0o644;

fn or_default<'a>(path: &'a str, default: &'a str) -> &'a str {
    if path.is_empty() { default } else { path }
}

fn parent(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some(("", _)) => "/",
        Some((folder, _)) => folder,
        None => ".",
    }
}

fn read_trimmed(machine: &dyn Sys, path: &str) -> Option<String> {
    let raw = machine.read_file(path).ok()?;

    Some(String::from_utf8_lossy(&raw).trim().to_string())
}

pub fn load_token(machine: &dyn Sys, path: &str) -> Result<String, StoreError> {
    read_trimmed(machine, or_default(path, DEFAULT_TOKEN_PATH)).filter(|token| !token.is_empty()).ok_or(StoreError::NoToken)
}

pub fn enrolled(machine: &dyn Sys, path: &str) -> bool {
    load_token(machine, path).is_ok()
}

pub fn save_token(machine: &dyn Sys, path: &str, token: &str) -> Result<(), StoreError> {
    let path = or_default(path, DEFAULT_TOKEN_PATH);

    let token = token.trim();
    if token.is_empty() {
        return Err(StoreError::EmptyToken);
    }

    machine.mkdir_all(parent(path), TOKEN_DIR)?;
    machine.write_file(path, format!("{token}\n").as_bytes(), TOKEN_MODE)?;

    Ok(())
}

pub fn load_base_url(machine: &dyn Sys, path: &str) -> String {
    read_trimmed(machine, or_default(path, DEFAULT_BASE_URL_PATH)).unwrap_or_default()
}

pub fn save_base_url(machine: &dyn Sys, path: &str, base_url: &str) -> Result<(), StoreError> {
    let path = or_default(path, DEFAULT_BASE_URL_PATH);

    let base_url = base_url.trim();
    if base_url.is_empty() {
        return Ok(());
    }

    machine.mkdir_all(parent(path), TOKEN_DIR)?;
    machine.write_file(path, format!("{base_url}\n").as_bytes(), URL_MODE)?;

    Ok(())
}

pub fn located(machine: &dyn Sys, mut client: Client, base_url_path: &str) -> Client {
    let stored = load_base_url(machine, base_url_path);
    if !stored.is_empty() {
        client.base_url = stored;
    }

    client
}

pub fn stored(machine: &dyn Sys, client: Client, token_path: &str, base_url_path: &str) -> Result<Client, StoreError> {
    let token = load_token(machine, token_path)?;

    Ok(Client { token, ..located(machine, client, base_url_path) })
}

pub fn load_server_id(machine: &dyn Sys, path: &str) -> String {
    read_trimmed(machine, or_default(path, DEFAULT_SERVER_ID_PATH)).unwrap_or_default()
}

/// Sticky because approvals are checked against it: only an enrolment, made on the machine, clears it.
pub fn save_server_id(machine: &dyn Sys, path: &str, id: &str) -> Result<bool, StoreError> {
    let path = or_default(path, DEFAULT_SERVER_ID_PATH);

    let id = id.trim();
    if id.is_empty() {
        return Ok(false);
    }

    if !keys::valid_server_id(id) {
        return Err(StoreError::ServerIdInvalid);
    }

    let stored = load_server_id(machine, path);
    if stored == id {
        return Ok(false);
    }

    if keys::valid_server_id(&stored) {
        return Err(StoreError::ServerIdChanged);
    }

    machine.mkdir_all(parent(path), TOKEN_DIR)?;
    machine.write_file(path, format!("{id}\n").as_bytes(), URL_MODE)?;

    Ok(true)
}

pub fn forget_server_id(machine: &dyn Sys, path: &str) -> Result<(), StoreError> {
    match machine.remove(or_default(path, DEFAULT_SERVER_ID_PATH)) {
        Err(error) if !error.is_not_exist() => Err(error.into()),
        _ => Ok(()),
    }
}
