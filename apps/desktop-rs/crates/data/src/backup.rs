use serde_json::Value;

use crate::connections::{ConnectionAccount, Connections};
use crate::files::JsonObject;
use crate::vault::{StoreError, Vault};

/// The connection kind whose `<kind>.json` holds the bucket and whose keychain item holds the S3 secret key.
pub const BACKUP_KIND: &str = "backup";

const RECIPIENT_LENGTH: usize = 44;
const SALT_LENGTH: usize = 24;

/// Where servers write their backups; the secret access key is never in here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupStorage {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub prefix: String,
    pub path_style: bool,
    pub access_key_id: String,
}

/// Enough for a server to encrypt, never to decrypt: the X25519 public key and the passphrase's salt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupConnectionView {
    pub storage: BackupStorage,
    pub recipient: String,
    pub kdf_salt: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldBackup {
    pub view: BackupConnectionView,
    pub secret: String,
}

/// What the connection form hands over, trimmed; an absent secret keeps the keychain's, an absent passphrase the organization's identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupConnectionInput {
    pub storage: BackupStorage,
    pub secret_access_key: Option<String>,
    pub passphrase: Option<String>,
}

fn is_base64(value: &str, length: usize) -> bool {
    let body = value.trim_end_matches('=');

    value.len() == length
        && value.len() - body.len() <= 2
        && !body.is_empty()
        && body
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/')
}

fn text<'a>(raw: &'a JsonObject, key: &str) -> Option<&'a str> {
    raw.get(key).and_then(Value::as_str)
}

fn storage_of(raw: &JsonObject, trim: bool) -> Option<BackupStorage> {
    let field =
        |key: &str| text(raw, key).map(|held| if trim { held.trim() } else { held }.to_owned());

    Some(BackupStorage {
        endpoint: field("endpoint")?,
        region: field("region")?,
        bucket: field("bucket")?,
        prefix: field("prefix")?,
        path_style: raw.get("path_style")?.as_bool()?,
        access_key_id: field("access_key_id")?,
    })
}

/// The settings kept beside the secret, or nothing when any field is missing or malformed.
pub fn backup_view_of(settings: &JsonObject) -> Option<BackupConnectionView> {
    let recipient = text(settings, "recipient").filter(|held| is_base64(held, RECIPIENT_LENGTH))?;
    let kdf_salt = text(settings, "kdf_salt").filter(|held| is_base64(held, SALT_LENGTH))?;

    Some(BackupConnectionView {
        storage: storage_of(settings, false)?,
        recipient: recipient.to_owned(),
        kdf_salt: kdf_salt.to_owned(),
    })
}

pub fn checked_connection_input(raw: &Value) -> Option<BackupConnectionInput> {
    let raw = raw.as_object()?;
    let present = |key: &str| text(raw, key).filter(|held| !held.trim().is_empty());

    Some(BackupConnectionInput {
        storage: storage_of(raw, true)?,
        secret_access_key: present("secret_access_key").map(|held| held.trim().to_owned()),
        passphrase: present("passphrase").map(str::to_owned),
    })
}

/// What `<kind>.json` keeps beside the secret key: the bucket and the organization's identity.
pub fn settings_of(view: &BackupConnectionView) -> JsonObject {
    let storage = &view.storage;
    let mut out = JsonObject::new();

    out.insert(
        "access_key_id".to_owned(),
        Value::from(storage.access_key_id.clone()),
    );
    out.insert("bucket".to_owned(), Value::from(storage.bucket.clone()));
    out.insert("endpoint".to_owned(), Value::from(storage.endpoint.clone()));
    out.insert("path_style".to_owned(), Value::from(storage.path_style));
    out.insert("prefix".to_owned(), Value::from(storage.prefix.clone()));
    out.insert("region".to_owned(), Value::from(storage.region.clone()));
    out.insert("recipient".to_owned(), Value::from(view.recipient.clone()));
    out.insert("kdf_salt".to_owned(), Value::from(view.kdf_salt.clone()));

    out
}

/// Held only when both the settings and the keychain's secret key are there.
pub fn held_backup(
    connections: &Connections,
    vault: &Vault,
) -> Result<Option<HeldBackup>, StoreError> {
    let Some(view) = connections
        .settings(BACKUP_KIND)?
        .as_ref()
        .and_then(backup_view_of)
    else {
        return Ok(None);
    };

    Ok(connections
        .token(vault, BACKUP_KIND)?
        .map(|secret| HeldBackup { view, secret }))
}

/// The bucket names the account; the secret key goes to the keychain, the rest beside it.
pub fn keep_backup(
    connections: &Connections,
    vault: &mut Vault,
    view: &BackupConnectionView,
    secret: &str,
) -> Result<(), StoreError> {
    let account = ConnectionAccount {
        id: view.storage.bucket.clone(),
        name: view.storage.bucket.clone(),
    };

    connections.connect(
        vault,
        BACKUP_KIND,
        secret,
        Some(&account),
        Some(settings_of(view)),
    )
}
