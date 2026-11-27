use std::path::PathBuf;

use agent_client::CallError;
use data::transfers::{Direction, Status, StoredTransfer, Tool, TransferKind};
use gpui::SharedString;

use crate::i18n::{Strings, fill};
use crate::views::scaffold;
use crate::views::transfers::tools::MAX_ATTEMPTS;

/// Why a transfer did not start or stopped: the agent's refusal as it wrote it, or this side's own words.
#[derive(Debug)]
pub enum Failure {
    Call(CallError),
    ServerUnknown,
    RemotePath,
    LocalPath,
    LocalMissing {
        name: String,
    },
    Retrying {
        attempt: u64,
    },
    Network,
    Io {
        name: String,
    },
    Partial {
        name: String,
    },
    Failed {
        tool: Tool,
        name: String,
        code: Option<i32>,
    },
    Mismatch {
        name: String,
    },
}

impl Failure {
    pub fn said(&self, strings: &Strings) -> (SharedString, Option<SharedString>) {
        let words = &strings.transfers;
        let named = |text: &str, name: &str| fill(text, &[("name", name)]);
        let max = MAX_ATTEMPTS.to_string();

        let (message, fix): (String, Option<&str>) = match self {
            Self::Call(error) => return scaffold::said(strings, error),
            Self::ServerUnknown => (
                strings.refusals.server_unknown.to_owned(),
                Some(strings.refusals.server_unknown_fix),
            ),
            Self::RemotePath => (
                words.refusal_transfer_remote_path.to_owned(),
                Some(words.refusal_transfer_remote_path_fix),
            ),
            Self::LocalPath => (
                words.refusal_transfer_local_path.to_owned(),
                Some(words.refusal_transfer_local_path_fix),
            ),
            Self::LocalMissing { name } => (
                named(words.refusal_transfer_local_missing, name),
                Some(words.refusal_transfer_local_missing_fix),
            ),
            Self::Retrying { attempt } => (
                fill(
                    words.refusal_transfer_retrying,
                    &[("attempt", &attempt.to_string()), ("max", &max)],
                ),
                None,
            ),
            Self::Network => (
                fill(words.refusal_transfer_network, &[("max", &max)]),
                Some(words.refusal_transfer_network_fix),
            ),
            Self::Io { name } => (
                named(words.refusal_transfer_io, name),
                Some(words.refusal_transfer_io_fix),
            ),
            Self::Partial { name } => (
                named(words.refusal_transfer_partial, name),
                Some(words.refusal_transfer_partial_fix),
            ),
            Self::Failed { tool, name, code } => (
                fill(
                    words.refusal_transfer_failed,
                    &[
                        ("tool", tool_name(*tool)),
                        ("name", name),
                        (
                            "code",
                            &code.map_or("?".to_owned(), |code| code.to_string()),
                        ),
                    ],
                ),
                Some(words.refusal_transfer_failed_fix),
            ),
            Self::Mismatch { name } => (
                named(words.refusal_transfer_mismatch, name),
                Some(words.refusal_transfer_mismatch_fix),
            ),
        };

        (message.into(), fix.map(SharedString::new_static))
    }
}

pub fn tool_name(tool: Tool) -> &'static str {
    match tool {
        Tool::Rsync => "rsync",
        Tool::Scp => "scp",
    }
}

/// A transfer as the panel shows it: what is kept across a quit, and what is worked out while it runs.
#[derive(Debug)]
pub struct Transfer {
    pub id: String,
    pub server: String,
    pub direction: Direction,
    pub kind: TransferKind,
    pub name: String,
    /// Relative to the agent's root, as `fs.*` names it.
    pub remote_path: String,
    pub local_path: PathBuf,
    pub tool: Tool,
    pub status: Status,
    pub done: u64,
    pub total: Option<u64>,
    pub rate: Option<u64>,
    pub remaining: Option<u64>,
    pub attempt: u64,
    pub error: Option<Failure>,
    pub started_at: u64,
}

impl Transfer {
    pub fn settled(&self) -> bool {
        !self.status.unsettled()
    }

    pub fn stored(&self) -> StoredTransfer {
        StoredTransfer {
            id: self.id.clone(),
            server_id: self.server.clone(),
            direction: self.direction,
            kind: self.kind,
            name: self.name.clone(),
            remote_path: self.remote_path.clone(),
            local_path: self.local_path.clone(),
            tool: self.tool,
            status: self.status,
            done: self.done,
            total: self.total,
            attempt: self.attempt,
            started_at: self.started_at,
        }
    }

    pub fn restored(kept: StoredTransfer) -> Self {
        Self {
            id: kept.id,
            server: kept.server_id,
            direction: kept.direction,
            kind: kept.kind,
            name: kept.name,
            remote_path: kept.remote_path,
            local_path: kept.local_path,
            tool: kept.tool,
            status: kept.status,
            done: kept.done,
            total: kept.total,
            rate: None,
            remaining: None,
            attempt: kept.attempt,
            error: None,
            started_at: kept.started_at,
        }
    }

    /// Nothing reached a hundred until it is done; an unknown total draws no figure.
    pub fn percent(&self) -> Option<u64> {
        if self.status == Status::Done {
            return Some(100);
        }

        self.total
            .filter(|total| *total > 0)
            .map(|total| (self.done.saturating_mul(100) / total).min(100))
    }
}
