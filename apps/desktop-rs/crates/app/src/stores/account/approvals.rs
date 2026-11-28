//! Electron's `useKeyApprovals`: the devices of the organization waiting for this computer to sign them in.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use gpui::{App, AppContext, Context, Entity, Global, Task};
use platform::{
    Account, KeyApprovalError, KeyApprovals, KeyApprovalsDeps, PendingKeyApproval, SshKeygenSigner,
};

use crate::i18n::{Strings, fill};
use crate::runtime::Runtime;
use crate::stores::account::AccountArea;

const SSH_KEYGEN: &str = "ssh-keygen";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    Signing,
    Allowed,
    Refused(KeyApprovalError),
}

/// Keyed by server and device, so only the row pressed waits or shows its refusal.
pub fn approval_key(approval: &PendingKeyApproval) -> String {
    format!("{}:{}", approval.server.id, approval.device.id)
}

pub struct Approvals {
    /// What the console asks this computer to sign; a list it could not read shows nothing, as Electron's does.
    pub list: Option<Vec<PendingKeyApproval>>,
    pub progress: HashMap<String, Progress>,
    reading: Option<Task<()>>,
    signing: HashMap<String, Task<()>>,
}

struct Held(Entity<Approvals>);

impl Global for Held {}

/// Built for each call: the list is read again before an approval, so only what the console still asks is signed.
fn approvals(account: &Account, keys: Option<PathBuf>) -> KeyApprovals<'_> {
    KeyApprovals::new(KeyApprovalsDeps {
        account,
        device_public_key: Box::new(move || {
            account.state().view.device.map(|device| device.public_key)
        }),
        device_key_path: keys.unwrap_or_default().join("device"),
        signer: Box::new(SshKeygenSigner {
            binary: PathBuf::from(SSH_KEYGEN),
        }),
        now_ms: Box::new(|| chrono::Utc::now().timestamp_millis()),
    })
}

impl Approvals {
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let approvals = cx.new(|_| Self {
            list: None,
            progress: HashMap::new(),
            reading: None,
            signing: HashMap::new(),
        });

        cx.set_global(Held(approvals.clone()));
        approvals
    }

    fn account(cx: &mut App) -> (Arc<Account>, Option<PathBuf>) {
        let account = AccountArea::get(cx).read(cx).platform();
        let keys = Runtime::data_folder(cx).map(|folder| folder.join("keys"));

        (account, keys)
    }

    pub fn read(&mut self, cx: &mut Context<Self>) {
        let (account, keys) = Self::account(cx);

        self.reading = Some(cx.spawn(async move |this, cx| {
            let listed = cx
                .background_executor()
                .spawn(async move { approvals(&account, keys).list() })
                .await;

            let _ = this.update(cx, |approvals, cx| {
                match listed {
                    Ok(listed) => approvals.list = Some(listed),
                    Err(error) => log::warn!("key approvals: {error}"),
                }

                cx.notify();
            });
        }));
    }

    pub fn approve(&mut self, approval: &PendingKeyApproval, cx: &mut Context<Self>) {
        let key = approval_key(approval);
        let (account, keys) = Self::account(cx);
        let (server, device) = (approval.server.id.clone(), approval.device.id.clone());

        self.progress.insert(key.clone(), Progress::Signing);
        cx.notify();

        let task = cx.spawn({
            let key = key.clone();

            async move |this, cx| {
                let answer = cx
                    .background_executor()
                    .spawn(async move {
                        let held = approvals(&account, keys);

                        held.list()?;
                        held.approve(&server, &device)
                    })
                    .await;

                let _ = this.update(cx, |approvals, cx| {
                    approvals.progress.insert(
                        key.clone(),
                        match answer {
                            Ok(_) => Progress::Allowed,
                            Err(error) => Progress::Refused(error),
                        },
                    );
                    approvals.signing.remove(&key);
                    cx.notify();
                });
            }
        });

        self.signing.insert(key, task);
    }
}

/// A key approval's refusal in the reader's language, with the device and server it is about.
pub fn approval_said(
    error: &KeyApprovalError,
    approval: &PendingKeyApproval,
    strings: &Strings,
) -> (String, Option<String>) {
    let words = &strings.key_approvals;
    let named = [
        ("device", approval.device.name.as_str()),
        ("server", approval.server.name.as_str()),
    ];
    let line = |message: &str, fix: &str| (fill(message, &named), Some(fill(fix, &named)));

    match error {
        KeyApprovalError::NoDeviceKey => {
            line(words.refused_no_device_key, words.refused_no_device_key_fix)
        }
        KeyApprovalError::Unknown => line(words.refused_unknown, words.refused_unknown_fix),
        KeyApprovalError::NotSigner { .. } => {
            line(words.refused_not_signer, words.refused_not_signer_fix)
        }
        KeyApprovalError::Mismatch { .. } => {
            line(words.refused_mismatch, words.refused_mismatch_fix)
        }
        KeyApprovalError::Malformed { .. } => {
            line(words.refused_malformed, words.refused_malformed_fix)
        }
        KeyApprovalError::SshKeygenMissing => line(
            words.refused_ssh_keygen_missing,
            words.refused_ssh_keygen_missing_fix,
        ),
        KeyApprovalError::SignFailed { reason } => (
            fill(words.refused_sign_failed, &[("reason", reason)]),
            Some(words.refused_sign_failed_fix.to_owned()),
        ),
        KeyApprovalError::Account(failure) => {
            crate::views::scaffold::account_said(strings, failure)
        }
    }
}
