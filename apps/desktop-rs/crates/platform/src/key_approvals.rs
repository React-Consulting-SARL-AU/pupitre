use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

use agent_client::ssh_run::{SshCommand, SshRun, last_line, run_ssh};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use contract::instant::format_millis;
use regex::Regex;
use sha2::{Digest, Sha256};

use crate::account::{Account, AccountError};
use crate::models::{KeyApprovalReceipt, KeyApprovalSubmission, PendingKeyApproval};

pub use contract::schema::KEY_APPROVAL_NAMESPACE;

const SIGN_TIMEOUT: Duration = Duration::from_secs(15);

use contract::schema::{
    KEY_APPROVAL_FINGERPRINT_PATTERN, KEY_APPROVAL_HEADER, KEY_APPROVAL_ISSUED_AT_PATTERN,
    KEY_APPROVAL_KEY_MAX, KEY_APPROVAL_KEY_PATTERN, KEY_APPROVAL_SERVER_ID_PATTERN,
    KEY_APPROVAL_SIGNATURE_MAX, KEY_APPROVAL_SIGNATURE_PATTERN, KEY_APPROVAL_USER_ID_PATTERN,
};

fn pattern(text: &str) -> Option<Regex> {
    Regex::new(text).ok()
}

static SERVER_ID: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(KEY_APPROVAL_SERVER_ID_PATTERN));
static USER_ID: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(KEY_APPROVAL_USER_ID_PATTERN));
static APPROVED_KEY: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(KEY_APPROVAL_KEY_PATTERN));
static FINGERPRINT: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(KEY_APPROVAL_FINGERPRINT_PATTERN));
static ISSUED_AT: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(KEY_APPROVAL_ISSUED_AT_PATTERN));
static SIGNATURE: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(KEY_APPROVAL_SIGNATURE_PATTERN));

fn fits(regex: &LazyLock<Option<Regex>>, text: &str) -> bool {
    regex.as_ref().is_some_and(|regex| regex.is_match(text))
}

/// What the approval binds; the signer and the signature come after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyApprovalFields {
    pub server_id: String,
    pub public_key: String,
    pub user_id: String,
    pub issued_at: String,
}

/// The exact bytes signed: nothing is trimmed, escaped or reordered on either side.
pub fn key_approval_message(fields: &KeyApprovalFields) -> String {
    format!(
        "{KEY_APPROVAL_HEADER}\nserver_id:{}\npublic_key:{}\nuser_id:{}\nissued_at:{}\n",
        fields.server_id, fields.public_key, fields.user_id, fields.issued_at
    )
}

/// The milliseconds are dropped, never rounded up.
pub fn issued_at_of(millis: i64) -> String {
    format!("{}Z", &format_millis(millis)[..19])
}

pub fn is_approved_key(line: &str) -> bool {
    line.len() <= KEY_APPROVAL_KEY_MAX && fits(&APPROVED_KEY, line)
}

pub fn public_key_fingerprint(line: &str) -> Option<String> {
    let body = line.split_whitespace().nth(1)?;
    let blob = STANDARD.decode(body).ok()?;

    Some(format!(
        "SHA256:{}",
        STANDARD_NO_PAD.encode(Sha256::digest(blob))
    ))
}

/// The platform and the agent refuse anything else; checked here so the refusal names the device.
pub fn submission_fits(submission: &KeyApprovalSubmission) -> bool {
    fits(&SERVER_ID, &submission.server_id)
        && is_approved_key(&submission.public_key)
        && fits(&USER_ID, &submission.user_id)
        && fits(&ISSUED_AT, &submission.issued_at)
        && fits(&FINGERPRINT, &submission.signer)
        && submission.signature.len() <= KEY_APPROVAL_SIGNATURE_MAX
        && fits(&SIGNATURE, &submission.signature)
        && !submission.device_id.is_empty()
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeyApprovalError {
    #[error("ssh-keygen is not installed on this computer")]
    SshKeygenMissing,
    #[error("the approval could not be signed: {reason}")]
    SignFailed { reason: String },
    #[error("this computer holds no device key")]
    NoDeviceKey,
    #[error("no pending approval for that device on that server")]
    Unknown,
    #[error("this computer's key is not trusted by {server}")]
    NotSigner { server: String },
    #[error("the key shown for {device} is not the one its fingerprint names")]
    Mismatch { device: String },
    #[error("the approval for {device} is not well formed")]
    Malformed { device: String },
    #[error(transparent)]
    Account(#[from] AccountError),
}

impl KeyApprovalError {
    pub fn code(&self) -> &str {
        match self {
            Self::SshKeygenMissing | Self::SignFailed { .. } | Self::Malformed { .. } => "internal",
            Self::NoDeviceKey | Self::Unknown | Self::NotSigner { .. } | Self::Mismatch { .. } => {
                "bad_request"
            }
            Self::Account(error) => error.code(),
        }
    }
}

pub trait ApprovalSigner: Send + Sync {
    fn sign(&self, message: &str, key_path: &Path) -> Result<String, KeyApprovalError>;
}

/// `ssh-keygen -Y sign` over the device key: the private key never leaves the file it lives in.
pub struct SshKeygenSigner {
    pub binary: PathBuf,
}

impl ApprovalSigner for SshKeygenSigner {
    fn sign(&self, message: &str, key_path: &Path) -> Result<String, KeyApprovalError> {
        if !self.binary.is_absolute() && which(&self.binary).is_none() {
            return Err(KeyApprovalError::SshKeygenMissing);
        }

        let run = run_ssh(SshCommand {
            program: &self.binary,
            args: vec![
                "-Y".to_owned(),
                "sign".to_owned(),
                "-n".to_owned(),
                KEY_APPROVAL_NAMESPACE.to_owned(),
                "-f".to_owned(),
                key_path.display().to_string(),
                "-q".to_owned(),
            ],
            stdin: message.as_bytes().to_vec(),
            env: Vec::new(),
            timeout: SIGN_TIMEOUT,
            scope: "key-approval",
        });

        match run {
            SshRun::Exited {
                code: Some(0),
                stdout,
                ..
            } if !stdout.is_empty() => Ok(stdout),
            SshRun::Exited { code, stderr, .. } => {
                let complaint = last_line(&stderr);

                Err(KeyApprovalError::SignFailed {
                    reason: if complaint.is_empty() {
                        code.map_or_else(|| "exit killed".to_owned(), |code| format!("exit {code}"))
                    } else {
                        complaint
                    },
                })
            }
            SshRun::Timeout { .. } => Err(KeyApprovalError::SignFailed {
                reason: "timed out".to_owned(),
            }),
            SshRun::Failed { message } => Err(KeyApprovalError::SignFailed { reason: message }),
        }
    }
}

fn which(binary: &Path) -> Option<PathBuf> {
    let named = if binary.extension().is_none() {
        binary.with_extension(std::env::consts::EXE_EXTENSION)
    } else {
        binary.to_owned()
    };

    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join(&named))
            .find(|candidate| candidate.is_file())
    })
}

pub struct KeyApprovalsDeps<'a> {
    pub account: &'a Account,
    pub device_public_key: Box<dyn Fn() -> Option<String> + Send + Sync + 'a>,
    pub device_key_path: PathBuf,
    pub signer: Box<dyn ApprovalSigner + 'a>,
    pub now_ms: Box<dyn Fn() -> i64 + Send + Sync + 'a>,
}

/// Only approvals this device may sign are offered, and only those listed can be approved.
pub struct KeyApprovals<'a> {
    deps: KeyApprovalsDeps<'a>,
    listed: Mutex<Vec<PendingKeyApproval>>,
}

fn shown_key_holds(approval: &PendingKeyApproval) -> bool {
    is_approved_key(&approval.device.public_key)
        && public_key_fingerprint(&approval.device.public_key).as_deref()
            == Some(approval.device.fingerprint.as_str())
}

impl<'a> KeyApprovals<'a> {
    pub fn new(deps: KeyApprovalsDeps<'a>) -> Self {
        Self {
            deps,
            listed: Mutex::new(Vec::new()),
        }
    }

    fn own_fingerprint(&self) -> Result<String, KeyApprovalError> {
        (self.deps.device_public_key)()
            .as_deref()
            .and_then(public_key_fingerprint)
            .ok_or(KeyApprovalError::NoDeviceKey)
    }

    fn listed(&self) -> std::sync::MutexGuard<'_, Vec<PendingKeyApproval>> {
        self.listed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn list(&self) -> Result<Vec<PendingKeyApproval>, KeyApprovalError> {
        let signer = self.own_fingerprint()?;
        let offered: Vec<PendingKeyApproval> = self
            .deps
            .account
            .key_approvals()?
            .into_iter()
            .filter(|approval| approval.signers.contains(&signer))
            .collect();

        self.listed().clone_from(&offered);

        Ok(offered)
    }

    pub fn approve(
        &self,
        server_id: &str,
        device_id: &str,
    ) -> Result<KeyApprovalReceipt, KeyApprovalError> {
        let approval = self
            .listed()
            .iter()
            .find(|one| one.server.id == server_id && one.device.id == device_id)
            .cloned()
            .ok_or(KeyApprovalError::Unknown)?;
        let signer = self.own_fingerprint()?;

        if !approval.signers.contains(&signer) {
            return Err(KeyApprovalError::NotSigner {
                server: approval.server.name,
            });
        }

        if !shown_key_holds(&approval) {
            return Err(KeyApprovalError::Mismatch {
                device: approval.device.name,
            });
        }

        let receipt = self.submit(&approval, signer)?;

        self.listed()
            .retain(|one| !(one.server.id == server_id && one.device.id == device_id));

        Ok(receipt)
    }

    fn submit(
        &self,
        approval: &PendingKeyApproval,
        signer: String,
    ) -> Result<KeyApprovalReceipt, KeyApprovalError> {
        let fields = KeyApprovalFields {
            server_id: approval.server.id.clone(),
            public_key: approval.device.public_key.clone(),
            user_id: approval.user.id.clone(),
            issued_at: issued_at_of((self.deps.now_ms)()),
        };
        let signature = self
            .deps
            .signer
            .sign(&key_approval_message(&fields), &self.deps.device_key_path)?;
        let submission = KeyApprovalSubmission {
            server_id: fields.server_id,
            public_key: fields.public_key,
            user_id: fields.user_id,
            issued_at: fields.issued_at,
            signer,
            signature,
            device_id: approval.device.id.clone(),
        };

        if !submission_fits(&submission) {
            return Err(KeyApprovalError::Malformed {
                device: approval.device.name.clone(),
            });
        }

        Ok(self.deps.account.approve_key(&submission)?)
    }
}
