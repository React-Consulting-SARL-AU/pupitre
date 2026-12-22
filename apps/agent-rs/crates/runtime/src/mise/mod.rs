use std::collections::BTreeMap;
use std::sync::LazyLock;

use i18n::t;
use modules::{Context, Outcome, Result, download};
use regex::Regex;
use sys::{file, user};

use crate::shell::USER;

mod cli;
mod pin;
mod runtime;

pub use cli::Cli;
pub use pin::{LOCAL_CONFIG, pin, trust};
pub use runtime::{GO, JAVA, NODE, PHP, PYTHON, RUBY, RUST, Runtime, runtime_of, runtimes};

pub const BIN_DIR: &str = "/home/dev/.local/bin";
pub const PATH: &str = "/home/dev/.local/bin/mise";
pub const DATA_DIR: &str = "/home/dev/.local/share/mise";
pub const SHIMS_DIR: &str = "/home/dev/.local/share/mise/shims";

pub const GLOBAL_CONFIG: &str = "/home/dev/.config/mise/config.toml";

pub const LATEST: &str = "latest";

const PROGRAM: &str = "mise";
const VERSION_URL: &str = "https://mise.jdx.dev/VERSION";
const RELEASES_URL: &str = "https://github.com/jdx/mise/releases/download/v";
const SUMS_NAME: &str = "SHASUMS256.txt";

static VERSION_SHAPE: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"^[0-9]{4}\.[0-9]{1,2}\.[0-9]+$"));

pub fn present(ctx: &dyn sys::Context) -> bool {
    file::exists(ctx, PATH)
}

/// The binary is refused unless it matches the SHA-256 mise publishes beside it, as its own installer checks.
pub fn ensure(ctx: &Context) -> Result<()> {
    ctx.step("install-mise", || {
        if present(ctx) {
            return Ok(Outcome::Skipped);
        }

        for dir in [BIN_DIR, DATA_DIR] {
            file::ensure_owned(ctx, dir, USER, USER, 0o755)?;
        }

        let version = latest_version(ctx)?;
        let digest = published_digest(ctx, &version)?;

        let staged = download::verified(ctx, PROGRAM, &format!("{RELEASES_URL}{version}/{}", asset(&version)), &digest)?;
        download::install(ctx, &staged.path, PATH, 0o755, USER)?;

        if !present(ctx) {
            return Err(t!("modules.mise.missing_after_download", PATH).into());
        }

        Ok(Outcome::Done)
    })
}

fn latest_version(ctx: &Context) -> Result<String> {
    let version = download::text(ctx, VERSION_URL)?;

    if !VERSION_SHAPE.is_match(&version) {
        return Err(t!("modules.mise.version_unreadable", version).into());
    }

    Ok(version)
}

fn published_digest(ctx: &Context, version: &str) -> Result<String> {
    let sums = download::text(ctx, &format!("{RELEASES_URL}{version}/{SUMS_NAME}"))?;

    download::published(&sums, &asset(version)).ok_or_else(|| t!("modules.download.checksum_unpublished", asset(version), SUMS_NAME).into())
}

fn asset(version: &str) -> String {
    if cfg!(target_arch = "aarch64") { format!("mise-v{version}-linux-arm64") } else { format!("mise-v{version}-linux-x64") }
}

/// A refused listing reads as empty here; a step calls installed_tools and stops on the error.
pub fn installed(ctx: &dyn sys::Context) -> BTreeMap<String, String> {
    installed_tools(ctx).unwrap_or_default()
}

fn installed_tools(ctx: &dyn sys::Context) -> Result<BTreeMap<String, String>> {
    let mut tools = BTreeMap::new();

    for (tool, version) in listed(ctx)? {
        tools.entry(tool).or_insert(version);
    }

    Ok(tools)
}

pub fn versions(ctx: &dyn sys::Context, tool: &str) -> Vec<String> {
    versions_of(ctx, tool).unwrap_or_default()
}

fn versions_of(ctx: &dyn sys::Context, tool: &str) -> Result<Vec<String>> {
    Ok(listed(ctx)?.into_iter().filter(|(listed, _)| listed == tool).map(|(_, version)| version).collect())
}

/// Each line of `mise ls --installed` as (tool, version).
fn listed(ctx: &dyn sys::Context) -> Result<Vec<(String, String)>> {
    let out = user::run(ctx, USER, &[PROGRAM, "ls", "--installed"]).map_err(|error| t!("modules.mise.list_failed", error.to_string()))?;

    let entries = out
        .split('\n')
        .filter_map(|line| {
            let mut fields = line.split_whitespace();

            Some((fields.next()?.to_string(), fields.next()?.to_string()))
        })
        .collect();

    Ok(entries)
}

/// Read from the config file, not from a shell whose working folder would decide the answer.
pub fn global(ctx: &dyn sys::Context) -> BTreeMap<String, String> {
    let Ok(raw) = ctx.sys().read_file(GLOBAL_CONFIG) else {
        return BTreeMap::new();
    };

    let mut tools = BTreeMap::new();
    let mut in_tools = false;

    for line in String::from_utf8_lossy(&raw).split('\n') {
        let line = line.trim();
        if line.starts_with('[') {
            in_tools = line == "[tools]";
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            continue;
        };

        if in_tools {
            tools.insert(key.trim().trim_matches('"').to_string(), value.trim().trim_matches('"').to_string());
        }
    }

    tools
}

pub fn default(ctx: &dyn sys::Context, tool: &str) -> String {
    let installed = versions(ctx, tool);
    let Some(newest) = installed.last() else {
        return String::new();
    };

    let requested = global(ctx).remove(tool).unwrap_or_default();

    installed.iter().rev().find(|version| requested.is_empty() || matches(version, &requested)).unwrap_or(newest).clone()
}

pub fn use_tool(ctx: &dyn sys::Context, tool: &str, version: &str) -> Result<()> {
    user::run(ctx, USER, &[PROGRAM, "use", "-g", "-y", &format!("{tool}@{version}")])?;

    Ok(())
}

/// Unlike use_tool, never makes the version the default.
fn install_tool(ctx: &dyn sys::Context, tool: &str, version: &str) -> Result<()> {
    user::run(ctx, USER, &[PROGRAM, "install", "-y", &format!("{tool}@{version}")])?;

    Ok(())
}

pub fn upgrade(ctx: &dyn sys::Context, tools: &[&str]) -> Result<()> {
    let argv: Vec<&str> = [PROGRAM, "upgrade"].into_iter().chain(tools.iter().copied()).collect();
    user::run(ctx, USER, &argv)?;

    Ok(())
}

pub fn uninstall(ctx: &dyn sys::Context, tool: &str, version: &str) -> Result<()> {
    user::run(ctx, USER, &[PROGRAM, "uninstall", &format!("{tool}@{version}")])?;

    Ok(())
}

pub fn exec(ctx: &dyn sys::Context, tool: &str, version: &str, argv: &[&str]) -> Result<()> {
    let spec = format!("{tool}@{version}");
    let full: Vec<&str> = [PROGRAM, "x", &spec, "--"].into_iter().chain(argv.iter().copied()).collect();
    user::run(ctx, USER, &full)?;

    Ok(())
}

pub fn where_installed(ctx: &dyn sys::Context, tool: &str) -> String {
    let Ok(out) = user::run(ctx, USER, &[PROGRAM, "where", tool]) else {
        return String::new();
    };

    out.split_whitespace().last().unwrap_or_default().to_string()
}

/// A pinned major is satisfied by any patch under it; a tool asked for at latest is satisfied by being there at all.
pub fn matches(installed: &str, wanted: &str) -> bool {
    if installed.is_empty() {
        return false;
    }

    wanted == LATEST || installed == wanted || installed.starts_with(&format!("{wanted}."))
}

/// mise exiting 0 is no proof: the tool is read back after the install.
pub fn add(ctx: &Context, step: &str, tool: &str, wanted: &str) -> Result<bool> {
    let mut added = false;

    ctx.step(step, || {
        let installed_now = installed_tools(ctx)?;
        if matches(installed_now.get(tool).map(String::as_str).unwrap_or_default(), wanted) {
            return Ok(Outcome::Skipped);
        }

        use_tool(ctx, tool, wanted)?;

        if !matches(installed(ctx).get(tool).map(String::as_str).unwrap_or_default(), wanted) {
            return Err(t!("modules.mise.tool_not_installed", tool, wanted).into());
        }

        added = true;

        Ok(Outcome::Done)
    })?;

    Ok(added)
}

pub fn remove(ctx: &Context, step: &str, tool: &str) -> Result<()> {
    ctx.step(step, || {
        let installed_now = installed_tools(ctx)?;
        let Some(version) = installed_now.get(tool).filter(|version| !version.is_empty()) else {
            return Ok(Outcome::Skipped);
        };

        uninstall(ctx, tool, version)?;

        Ok(Outcome::Done)
    })
}
