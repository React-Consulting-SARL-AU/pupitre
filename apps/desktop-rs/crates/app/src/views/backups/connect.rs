//! Electron's `backups-run.ts` (connect half), `backup-providers.ts` and `backup-passphrase.ts`: the bucket and the
//! identity this computer keeps, checked before anything is kept.

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use contract::backup::{BackupIdentity, normalize_passphrase};
use data::backup::{BackupConnectionInput, BackupConnectionView, BackupStorage, HeldBackup};
use platform::{PlatformBackup, ProbeRefusal};
use regex::Regex;
use sha2::{Digest, Sha256};

use crate::views::backups::console::Console;
use crate::views::backups::problem::Problem;
use crate::views::catalog::manifest::Module;

/// `BACKUP_PASSPHRASE_MIN` of Electron's `shared/backups.ts`: the app's rule, the agent never sees a passphrase.
pub const PASSPHRASE_MIN: usize = 12;

const R2_HOST: &str = ".r2.cloudflarestorage.com";
const R2_ACCOUNT_LENGTH: usize = 32;
const FINGERPRINT_HEX: usize = 16;
const FINGERPRINT_GROUP: usize = 4;

// No look-alikes (0/o, 1/l/i) so the phrase survives being copied by hand.
const ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
const GROUPS: usize = 6;
const GROUP_LENGTH: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Provider {
    #[default]
    R2,
    Aws,
    Other,
}

impl Provider {
    pub const ALL: [Self; 3] = [Self::R2, Self::Aws, Self::Other];

    pub fn slug(self) -> &'static str {
        match self {
            Self::R2 => "r2",
            Self::Aws => "aws",
            Self::Other => "other",
        }
    }

    pub fn of_slug(slug: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|one| one.slug() == slug)
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StorageField {
    Endpoint,
    Region,
    Bucket,
    Prefix,
    AccessKeyId,
}

impl StorageField {
    pub fn key(self) -> &'static str {
        match self {
            Self::Endpoint => "endpoint",
            Self::Region => "region",
            Self::Bucket => "bucket",
            Self::Prefix => "prefix",
            Self::AccessKeyId => "access_key_id",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldProblem {
    Required,
    Http,
    Endpoint,
    Bucket,
    Region,
    Prefix,
    R2Account,
}

pub type StorageProblems = BTreeMap<StorageField, FieldProblem>;

fn r2_account(endpoint: &str) -> Option<&str> {
    let host = endpoint.trim().strip_prefix("https://")?;
    let host = host.strip_suffix('/').unwrap_or(host);
    let account = host.strip_suffix(R2_HOST)?;

    (!account.contains(['.', '/'])).then_some(account)
}

fn aws_region(endpoint: &str) -> Option<&str> {
    let host = endpoint.trim().strip_prefix("https://s3")?;
    let host = host.strip_suffix('/').unwrap_or(host);
    let region = host
        .strip_prefix(['.', '-'])?
        .strip_suffix(".amazonaws.com")?;

    (!region.is_empty()
        && region
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'))
    .then_some(region)
}

pub fn provider_of(endpoint: &str) -> Provider {
    let trimmed = endpoint.trim();

    if trimmed.is_empty() || r2_account(trimmed).is_some() {
        Provider::R2
    } else if aws_region(trimmed).is_some() {
        Provider::Aws
    } else {
        Provider::Other
    }
}

pub fn r2_account_of(endpoint: &str) -> String {
    r2_account(endpoint).unwrap_or_default().to_owned()
}

/// Takes either an account ID or a pasted S3 API address.
pub fn r2_endpoint(typed: &str) -> String {
    let account = r2_account(typed)
        .map(str::to_owned)
        .unwrap_or_else(|| typed.trim().to_lowercase());

    if account.is_empty() {
        String::new()
    } else {
        format!("https://{account}{R2_HOST}")
    }
}

fn r2_account_valid(endpoint: &str) -> bool {
    r2_account(endpoint).is_some_and(|account| {
        account.len() == R2_ACCOUNT_LENGTH
            && account
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

pub fn aws_endpoint(region: &str) -> String {
    let trimmed = region.trim();

    if trimmed.is_empty() {
        String::new()
    } else {
        format!("https://s3.{trimmed}.amazonaws.com")
    }
}

pub fn switched_to(provider: Provider, storage: &BackupStorage) -> BackupStorage {
    let aws = provider == Provider::Aws;

    BackupStorage {
        endpoint: String::new(),
        path_style: !aws,
        region: if aws {
            String::new()
        } else {
            "auto".to_owned()
        },
        ..storage.clone()
    }
}

pub fn storage_of(view: Option<&BackupConnectionView>) -> BackupStorage {
    view.map_or_else(
        || BackupStorage {
            endpoint: String::new(),
            region: "auto".to_owned(),
            bucket: String::new(),
            prefix: "pupitre".to_owned(),
            path_style: true,
            access_key_id: String::new(),
        },
        |view| view.storage.clone(),
    )
}

/// The patterns the server's `core.backup` manifest gives its fields: the same rule on both sides.
fn pattern_of(module: &Module, field: StorageField) -> Option<Regex> {
    module
        .field(field.key())?
        .pattern
        .as_deref()
        .and_then(|pattern| Regex::new(pattern).ok())
}

fn problem_of(value: &str, pattern: Option<Regex>, refusal: FieldProblem) -> Option<FieldProblem> {
    let trimmed = value.trim();

    if trimmed.is_empty() {
        return Some(FieldProblem::Required);
    }

    pattern
        .is_some_and(|pattern| !pattern.is_match(trimmed))
        .then_some(refusal)
}

pub fn storage_problems(
    provider: Provider,
    storage: &BackupStorage,
    module: &Module,
) -> StorageProblems {
    let endpoint = if storage.endpoint.trim().starts_with("http://") {
        Some(FieldProblem::Http)
    } else {
        problem_of(
            &storage.endpoint,
            pattern_of(module, StorageField::Endpoint),
            FieldProblem::Endpoint,
        )
    };
    let found = [
        (
            StorageField::AccessKeyId,
            problem_of(&storage.access_key_id, None, FieldProblem::Required),
        ),
        (
            StorageField::Bucket,
            problem_of(
                &storage.bucket,
                pattern_of(module, StorageField::Bucket),
                FieldProblem::Bucket,
            ),
        ),
        (StorageField::Endpoint, endpoint),
        (
            StorageField::Prefix,
            problem_of(
                &storage.prefix,
                pattern_of(module, StorageField::Prefix),
                FieldProblem::Prefix,
            ),
        ),
        (
            StorageField::Region,
            problem_of(
                &storage.region,
                pattern_of(module, StorageField::Region),
                FieldProblem::Region,
            ),
        ),
    ];
    let mut problems: StorageProblems = found
        .into_iter()
        .filter_map(|(field, problem)| problem.map(|problem| (field, problem)))
        .collect();

    if provider == Provider::R2
        && !storage.endpoint.is_empty()
        && !r2_account_valid(&storage.endpoint)
    {
        problems.insert(StorageField::Endpoint, FieldProblem::R2Account);
    }

    problems
}

/// Values of the server's configuration that differ from what this computer holds.
pub fn drifts_from(
    view: &BackupConnectionView,
    value: impl Fn(&str) -> Option<serde_json::Value>,
) -> bool {
    let storage = &view.storage;
    let held = [
        (
            "endpoint",
            serde_json::Value::from(storage.endpoint.clone()),
        ),
        ("region", storage.region.clone().into()),
        ("bucket", storage.bucket.clone().into()),
        ("prefix", storage.prefix.clone().into()),
        ("path_style", storage.path_style.into()),
        ("access_key_id", storage.access_key_id.clone().into()),
        ("recipient", view.recipient.clone().into()),
        ("kdf_salt", view.kdf_salt.clone().into()),
    ];

    held.into_iter()
        .any(|(key, held)| value(key).is_some_and(|server| server != held))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassphraseProblem {
    Short,
    Mismatch,
}

fn long_enough(passphrase: &str) -> bool {
    normalize_passphrase(passphrase).encode_utf16().count() >= PASSPHRASE_MIN
}

pub fn passphrase_problem(passphrase: &str, confirm: &str) -> Option<PassphraseProblem> {
    if !long_enough(passphrase) {
        return Some(PassphraseProblem::Short);
    }

    (passphrase != confirm).then_some(PassphraseProblem::Mismatch)
}

/// A drawn phrase counts only once the reader says it is written down.
pub fn phrase_ready(passphrase: &str, confirm: &str, drawn: bool, noted: bool) -> bool {
    passphrase_problem(passphrase, confirm).is_none() && (!drawn || noted)
}

pub fn draw_passphrase(random: &mut dyn FnMut(&mut [u8])) -> String {
    let wanted = GROUPS * GROUP_LENGTH;
    // Bytes past the last whole round of the alphabet are drawn again so no letter is favoured.
    let fair = 256 - (256 % ALPHABET.len());
    let mut letters = Vec::with_capacity(wanted);

    while letters.len() < wanted {
        let mut bytes = vec![0u8; wanted];

        random(&mut bytes);
        letters.extend(
            bytes
                .into_iter()
                .filter(|byte| usize::from(*byte) < fair)
                .map(|byte| char::from(ALPHABET[usize::from(byte) % ALPHABET.len()])),
        );
    }

    letters
        .chunks(GROUP_LENGTH)
        .take(GROUPS)
        .map(|group| group.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("-")
}

pub fn system_random(bytes: &mut [u8]) {
    if let Err(error) = getrandom::fill(bytes) {
        log::error!("no system randomness: {error}");
    }
}

/// Short enough to read aloud between two computers; the same on every computer of the organization.
pub fn fingerprint(recipient: &str) -> String {
    let digest = Sha256::digest(recipient.as_bytes());
    let hex: String = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        .chars()
        .take(FINGERPRINT_HEX)
        .collect();

    hex.as_bytes()
        .chunks(FINGERPRINT_GROUP)
        .map(|group| String::from_utf8_lossy(group).into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The identity every computer of the organization encrypts to, as the latest backup names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrganizationIdentity {
    pub created_at: String,
    pub kdf_salt: String,
    pub recipient: String,
    pub server_name: String,
}

pub fn latest_identity(backups: &[PlatformBackup]) -> Option<OrganizationIdentity> {
    backups
        .iter()
        .max_by(|a, b| a.declaration.created_at.cmp(&b.declaration.created_at))
        .map(|latest| OrganizationIdentity {
            created_at: latest.declaration.created_at.clone(),
            kdf_salt: latest.declaration.kdf_salt.clone(),
            recipient: latest.declaration.recipient.clone(),
            server_name: latest.server_name.clone(),
        })
}

pub fn platform_storage(storage: &BackupStorage) -> platform::BackupStorage {
    platform::BackupStorage {
        endpoint: storage.endpoint.clone(),
        region: storage.region.clone(),
        bucket: storage.bucket.clone(),
        prefix: storage.prefix.clone(),
        path_style: storage.path_style,
        access_key_id: storage.access_key_id.clone(),
    }
}

/// A signed write then delete in the bucket: nothing is kept that the servers could not use.
pub trait Probe: Send + Sync {
    fn probe(&self, storage: &platform::BackupStorage, secret: &str) -> Result<(), ProbeRefusal>;
}

pub struct ConnectDeps<'a> {
    pub held: Option<&'a HeldBackup>,
    pub probe: &'a dyn Probe,
    /// Absent where this computer holds no session with the console: no identity to take over.
    pub console: Option<&'a dyn Console>,
    pub derive: &'a dyn Fn(&str, &[u8]) -> BackupIdentity,
    pub random: &'a dyn Fn(&mut [u8]),
}

impl ConnectDeps<'_> {
    pub fn identity(&self) -> Result<Option<OrganizationIdentity>, Problem> {
        self.console.map_or(Ok(None), |console| {
            Ok(latest_identity(&console.backups(None)?))
        })
    }
}

/// The secret typed, or the one this computer holds: never kept here, only handed back to the caller.
pub fn probe_connection(
    input: &BackupConnectionInput,
    module: &Module,
    deps: &ConnectDeps<'_>,
) -> Result<String, Problem> {
    // The account-ID rule is the form's help for R2, not a rule of the bucket itself.
    let problems = storage_problems(Provider::Other, &input.storage, module);

    if let Some(field) = problems.into_keys().next() {
        return Err(Problem::Field(field.key()));
    }

    let secret = input
        .secret_access_key
        .clone()
        .or_else(|| deps.held.map(|held| held.secret.clone()))
        .ok_or(Problem::SecretNone)?;

    deps.probe
        .probe(&platform_storage(&input.storage), &secret)
        .map_err(Problem::Probe)?;

    Ok(secret)
}

/// Without a passphrase, a first connection takes the organization's identity: a second computer needs it only to restore.
fn identity_of(
    input: &BackupConnectionInput,
    deps: &ConnectDeps<'_>,
) -> Result<(String, String), Problem> {
    if let Some(passphrase) = &input.passphrase {
        if !long_enough(passphrase) {
            return Err(Problem::PassphraseShort);
        }

        let mut salt = vec![0u8; contract::schema::BACKUP_KDF_SALT_BYTES as usize];

        (deps.random)(&mut salt);

        let mut derived = (deps.derive)(passphrase, &salt);
        let recipient = STANDARD.encode(derived.recipient);

        derived.private_key.fill(0);

        return Ok((recipient, STANDARD.encode(&salt)));
    }

    if let Some(held) = deps.held {
        return Ok((held.view.recipient.clone(), held.view.kdf_salt.clone()));
    }

    deps.identity()?
        .map(|adopted| (adopted.recipient, adopted.kdf_salt))
        .ok_or(Problem::PassphraseNone)
}

/// The bucket proven, then the identity settled: what the caller keeps, the secret beside it in the keychain.
pub fn connect_backup(
    input: &BackupConnectionInput,
    module: &Module,
    deps: &ConnectDeps<'_>,
) -> Result<(BackupConnectionView, String), Problem> {
    let secret = probe_connection(input, module, deps)?;
    let (recipient, kdf_salt) = identity_of(input, deps)?;

    Ok((
        BackupConnectionView {
            storage: input.storage.clone(),
            recipient,
            kdf_salt,
        },
        secret,
    ))
}
