use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::files::{JsonObject, VersionedFile, VersionedRead};
use crate::migrations::{TRANSFERS_BASELINE, TRANSFERS_MIGRATIONS};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Upload,
    Download,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferKind {
    File,
    Dir,
}

/// `rsync` resumes where it stopped; `scp` starts over and is checked whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Rsync,
    Scp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Queued,
    Running,
    Paused,
    Done,
    Failed,
    Cancelled,
}

impl Status {
    pub fn unsettled(self) -> bool {
        matches!(self, Self::Queued | Self::Running | Self::Paused)
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

/// What survives a quit: rate, remaining time and the last error are worked out again.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredTransfer {
    pub id: String,
    pub server_id: String,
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
    pub attempt: u64,
    pub started_at: u64,
}

/// A path under the agent's root: no NUL, no line break, not absolute, no empty, `.` or `..` segment.
pub fn remote_relative(value: &str) -> Option<String> {
    if value.contains('\0') || value.contains(['\r', '\n']) {
        return None;
    }

    let trimmed = value.trim_end_matches('/');

    if trimmed.starts_with('/') {
        return None;
    }

    if trimmed.is_empty() {
        return Some(String::new());
    }

    trimmed
        .split('/')
        .all(|segment| !matches!(segment, "" | "." | ".."))
        .then(|| trimmed.to_owned())
}

fn number(raw: &JsonObject, key: &str) -> Option<u64> {
    raw.get(key).and_then(Value::as_u64)
}

/// A restored transfer always comes back paused: nothing moves before the reader asks.
fn restored(raw: &Value) -> Option<StoredTransfer> {
    let raw = raw.as_object()?;
    let text = |key: &str| raw.get(key).and_then(Value::as_str);

    let direction = match text("direction")? {
        "upload" => Direction::Upload,
        "download" => Direction::Download,
        _ => return None,
    };
    let kind = match text("kind")? {
        "file" => TransferKind::File,
        "dir" => TransferKind::Dir,
        _ => return None,
    };
    let local_path = PathBuf::from(text("localPath")?);

    if !local_path.is_absolute() {
        return None;
    }

    let remote_path = text("remotePath")?;
    remote_relative(remote_path)?;

    let name = text("name").map(str::to_owned).unwrap_or_else(|| {
        local_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    });

    Some(StoredTransfer {
        id: text("id")?.to_owned(),
        server_id: text("serverId")?.to_owned(),
        direction,
        kind,
        name,
        remote_path: remote_path.to_owned(),
        tool: if text("tool") == Some("scp") {
            Tool::Scp
        } else {
            Tool::Rsync
        },
        status: Status::Paused,
        done: number(raw, "done").unwrap_or(0),
        total: number(raw, "total"),
        attempt: number(raw, "attempt").unwrap_or(0),
        started_at: number(raw, "startedAt").unwrap_or(0),
        local_path,
    })
}

fn stored(transfer: &StoredTransfer) -> Value {
    json!({
        "attempt": transfer.attempt,
        "direction": match transfer.direction { Direction::Upload => "upload", Direction::Download => "download" },
        "done": transfer.done,
        "endedAt": null,
        "id": transfer.id,
        "kind": match transfer.kind { TransferKind::File => "file", TransferKind::Dir => "dir" },
        "localPath": transfer.local_path.to_string_lossy(),
        "name": transfer.name,
        "remotePath": transfer.remote_path,
        "serverId": transfer.server_id,
        "startedAt": transfer.started_at,
        "status": transfer.status.as_str(),
        "tool": match transfer.tool { Tool::Rsync => "rsync", Tool::Scp => "scp" },
        "total": transfer.total,
    })
}

pub struct TransferStore {
    file: VersionedFile,
}

impl TransferStore {
    pub fn open(path: &Path) -> Self {
        Self {
            file: VersionedFile::new(path, TRANSFERS_MIGRATIONS, TRANSFERS_BASELINE),
        }
    }

    /// A newer version's file gives nothing and is never rewritten; an unreadable one is set aside, then replaced.
    pub fn restore(&mut self) -> io::Result<Vec<StoredTransfer>> {
        let held = self.file.read()?;

        if self.file.frozen() {
            return Ok(Vec::new());
        }

        let mut kept: Vec<StoredTransfer> = Vec::new();

        if let VersionedRead::Read { document, .. } = &held {
            for one in document
                .get("transfers")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(transfer) = restored(one)
                    && !kept.iter().any(|held| held.id == transfer.id)
                {
                    kept.push(transfer);
                }
            }
        }

        if !matches!(held, VersionedRead::Absent) {
            self.persist(&kept)?;
        }

        Ok(kept)
    }

    /// Only what is left to do is written: a finished transfer is not worth a restart.
    pub fn persist(&mut self, transfers: &[StoredTransfer]) -> io::Result<()> {
        let kept: Vec<Value> = transfers
            .iter()
            .filter(|one| one.status.unsettled())
            .map(stored)
            .collect();

        let mut document = JsonObject::new();
        document.insert("transfers".to_owned(), Value::Array(kept));

        self.file.write(&document).map(|_| ())
    }
}
