use i18n::t;
use sys::{Command, curl_file, curl_redirect, curl_text, exec, file};

use crate::{Context, Result, quiet};

mod github;

pub use github::GitHubRelease;

pub const DIR: &str = "/var/lib/pupitre/downloads";

const VERSIONS_DIR: &str = "/var/lib/pupitre/versions";

/// A file staged as root under DIR, removed when dropped.
pub struct Staged<'a> {
    pub path: String,
    ctx: &'a Context,
}

impl Drop for Staged<'_> {
    fn drop(&mut self) {
        let _ = file::remove(self.ctx, &self.path);
    }
}

pub fn text(ctx: &Context, url: &str) -> Result<String> {
    let out = quiet(ctx, Command::new(&curl_text(&[url])))?;

    Ok(out.stdout.trim().to_string())
}

pub fn fetch<'a>(ctx: &'a Context, name: &str, url: &str) -> Result<Staged<'a>> {
    ctx.sys().mkdir_all(DIR, 0o700)?;

    let staged = Staged { path: format!("{DIR}/{name}"), ctx };
    exec(ctx, Command::new(&curl_file(&staged.path, url)))?;

    Ok(staged)
}

pub fn verified<'a>(ctx: &'a Context, name: &str, url: &str, expected: &str) -> Result<Staged<'a>> {
    let staged = fetch(ctx, name, url)?;
    let actual = checksum(ctx, &staged.path)?;

    if actual != expected.trim().to_lowercase() {
        return Err(t!("modules.download.checksum_mismatch", name, actual).into());
    }

    Ok(staged)
}

pub fn checksum(ctx: &Context, staged: &str) -> Result<String> {
    let out = exec(ctx, Command::new(&["sha256sum", staged]))?;

    match out.stdout.split_whitespace().next() {
        Some(digest) => Ok(digest.to_lowercase()),
        None => Err(t!("modules.download.checksum_missing", staged).into()),
    }
}

/// Lines as sha256sum writes them ("<digest>  ./name"); an empty name takes the first digest.
pub fn published(document: &str, name: &str) -> Option<String> {
    document.split('\n').find_map(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let first = fields.first()?;

        let named = fields.get(1).is_some_and(|listed| base(listed.strip_prefix('*').unwrap_or(listed)) == name);

        (name.is_empty() || named).then(|| first.to_lowercase())
    })
}

/// Copied rather than moved, since the staging folder is root's alone.
pub fn install(ctx: &Context, staged: &str, destination: &str, mode: u32, owner: &str) -> Result<()> {
    let content = file::read(ctx, staged)?;
    file::write_atomic(ctx, destination, &content, mode)?;

    if owner.is_empty() || owner == "root" {
        return Ok(());
    }

    Ok(file::chown(ctx, destination, owner, owner)?)
}

/// A user's folder is unpacked by that user from stdin, so a link they planted never carries a root write.
pub fn extract(ctx: &Context, staged: &str, dir: &str, strip: usize, owner: &str) -> Result<()> {
    let mut command = Command::new(&["tar", "-x", "-z", "-f", staged, "-C", dir]);

    if !owner.is_empty() && owner != "root" {
        file::ensure_owned(ctx, dir, owner, owner, 0o755)?;

        command = Command { stdin_path: staged.to_string(), ..Command::new(&["tar", "-x", "-z", "-f", "-", "-C", dir]).by(owner) };
    }

    if strip > 0 {
        command.argv.push(format!("--strip-components={strip}"));
    }

    exec(ctx, command)?;

    Ok(())
}

/// For a binary slow to report its own version, since a snapshot asks every few seconds.
pub fn record(ctx: &Context, id: &str, version: &str) -> Result<()> {
    ctx.sys().mkdir_all(VERSIONS_DIR, 0o700)?;

    Ok(file::write_atomic(ctx, &format!("{VERSIONS_DIR}/{id}"), format!("{version}\n").as_bytes(), 0o600)?)
}

pub fn recorded(ctx: &Context, id: &str) -> String {
    file::read(ctx, &format!("{VERSIONS_DIR}/{id}")).map(|raw| String::from_utf8_lossy(&raw).trim().to_string()).unwrap_or_default()
}

pub fn forget(ctx: &Context, id: &str) -> Result<bool> {
    Ok(file::remove(ctx, &format!("{VERSIONS_DIR}/{id}"))?)
}

/// GitHub answers a "latest" link with a redirect whose path names the tag.
pub fn latest_version(ctx: &Context, latest_url: &str) -> Result<String> {
    let out = exec(ctx, Command::new(&curl_redirect(latest_url)))?;
    let location = out.stdout.trim();

    location
        .split('/')
        .find(|segment| segment.starts_with('v') && segment.contains('.'))
        .map(|segment| segment[1..].to_string())
        .ok_or_else(|| t!("modules.download.version_unreadable", latest_url, location).into())
}

/// path.Base: the last element, trailing slashes dropped.
fn base(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return if path.is_empty() { "." } else { "/" };
    }

    trimmed.rsplit('/').next().unwrap_or(trimmed)
}
