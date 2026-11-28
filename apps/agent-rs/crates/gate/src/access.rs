use std::sync::Arc;
use std::time::Duration;

use contract::ErrorCode;
use i18n::t;
use modules::{Clock, Result};
use serde::Serialize;
use sys::{Context, file, lock, systemd};
use time::OffsetDateTime;

use crate::{ACCESS_PATH, Access, DIR, Key, UNIT, new_secret};

mod commands;

pub use commands::register_commands;

pub const DEFAULT_LOCK_PATH: &str = "/var/lib/pupitre/access.lock";

/// Writers release it within milliseconds.
const LOCK_WAIT: Duration = Duration::from_secs(5);

/// What the protocol shows of a key: never its hash.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub projects: Option<Vec<String>>,
    pub created_at: String,
}

pub struct Options {
    pub ctx: Arc<dyn Context + Send + Sync>,
    /// Empty means the default path.
    pub lock: String,
    pub now: Option<Clock>,
}

pub struct Store {
    ctx: Arc<dyn Context + Send + Sync>,
    lock: String,
    now: Clock,
}

impl Store {
    pub fn new(options: Options) -> Store {
        let lock = if options.lock.is_empty() { DEFAULT_LOCK_PATH.to_string() } else { options.lock };
        let now = options.now.unwrap_or_else(|| Arc::new(OffsetDateTime::now_utc));

        Store { ctx: options.ctx, lock, now }
    }

    pub fn list(&self) -> Result<Vec<Listed>> {
        let access = read(self.ctx.as_ref())?;

        Ok(listed(&access.keys))
    }

    pub fn create(&self, id: &str, name: &str, hash: &str, projects: Option<Vec<String>>) -> Result<Listed> {
        let mut created = Key::default();

        self.change(|access| {
            if access.find(id).is_some() {
                return Err(protocol::Error::bad_request(t!("access.key.taken", id)).with_fix(t!("access.key.taken.fix")).into());
            }

            created = Key {
                id: id.to_string(),
                name: name.to_string(),
                hash: hash.to_string(),
                projects: projects.clone(),
                created_at: gocompat::time::rfc3339((self.now)().to_offset(time::UtcOffset::UTC)),
            };
            access.keys.push(created.clone());

            Ok(())
        })?;

        Ok(listed_one(&created))
    }

    /// A scope of None keeps the scope; Some(None) is a scope of null in the request, which opens the whole server.
    pub fn update(&self, id: &str, name: Option<String>, projects: Option<Option<Vec<String>>>) -> Result<Listed> {
        let mut updated = Key::default();

        self.change(|access| {
            let Some(key) = access.keys.iter_mut().find(|key| key.id == id) else {
                return Err(unknown(id).into());
            };

            if let Some(name) = &name {
                key.name = name.clone();
            }

            if let Some(projects) = &projects {
                key.projects = projects.clone();
            }

            updated = key.clone();

            Ok(())
        })?;

        Ok(listed_one(&updated))
    }

    /// Revoking a key already gone answers as done: a second click must not read as a failure.
    pub fn revoke(&self, id: &str) -> Result<()> {
        self.change(|access| {
            access.keys.retain(|key| key.id != id);

            Ok(())
        })
    }

    fn change(&self, apply: impl FnOnce(&mut Access) -> Result<()>) -> Result<()> {
        let _held = match lock::hold(&self.lock, LOCK_WAIT) {
            Ok(held) => held,
            Err(error) if lock::is_held(&error) => {
                return Err(protocol::Error::new(ErrorCode::Busy, t!("access.busy")).with_fix(t!("access.busy.fix")).into());
            }
            Err(error) => return Err(error.into()),
        };

        let ctx = self.ctx.as_ref();
        let mut access = read(ctx)?;

        if access.secret.is_empty() {
            access.secret = new_secret()?;
        }

        apply(&mut access)?;
        write(ctx, &access)?;
        reload(ctx)
    }
}

/// Absent reads as no key and no secret; unreadable is an error, never an empty list that a write would then keep.
pub fn read(ctx: &dyn Context) -> Result<Access> {
    let raw = match file::read(ctx, ACCESS_PATH) {
        Ok(raw) => raw,
        Err(error) if error.is_not_exist() => return Ok(Access::default()),
        Err(error) => return Err(error.into()),
    };

    gocompat::json::unmarshal(&raw)
        .map_err(|error| protocol::Error::new(ErrorCode::Internal, t!("access.unreadable", ACCESS_PATH, error.to_string())).into())
}

pub fn write(ctx: &dyn Context, access: &Access) -> Result<()> {
    ctx.sys().mkdir_all(DIR, 0o700)?;
    file::write_atomic(ctx, ACCESS_PATH, &encode(access), 0o600)?;

    Ok(())
}

/// Draws the cookie secret once; the gate refuses to start without one.
pub fn ensure(ctx: &dyn Context) -> Result<bool> {
    let mut access = read(ctx)?;

    if !access.secret.is_empty() && file::same_at(ctx, ACCESS_PATH, &encode(&access), 0o600) {
        return Ok(false);
    }

    if access.secret.is_empty() {
        access.secret = new_secret()?;
    }

    write(ctx, &access)?;

    Ok(true)
}

fn encode(access: &Access) -> Vec<u8> {
    let mut content = gocompat::json::marshal_indent(access, "", "  ");
    content.push(b'\n');

    content
}

/// A gate that is not running reads both files when it starts.
pub fn reload(ctx: &dyn Context) -> Result<()> {
    if !systemd::active(ctx, UNIT) {
        return Ok(());
    }

    systemd::reload(ctx, UNIT)?;

    Ok(())
}

fn unknown(id: &str) -> protocol::Error {
    protocol::Error::bad_request(t!("access.key.unknown", id)).with_fix(t!("access.key.unknown.fix"))
}

fn listed(keys: &[Key]) -> Vec<Listed> {
    let mut list: Vec<Listed> = keys.iter().map(listed_one).collect();
    list.sort_by(|a, b| a.created_at.cmp(&b.created_at));

    list
}

fn listed_one(key: &Key) -> Listed {
    Listed { id: key.id.clone(), name: key.name.clone(), projects: key.projects.clone(), created_at: key.created_at.clone() }
}

#[cfg(test)]
mod tests;
