use std::fmt::Write as _;

use i18n::t;
use modules::{Context, Error, Result};
use serde::{Deserialize, Serialize};
use sys::{apt, file, systemd};

use crate::routes::Route;

pub const UNIT: &str = "cloudflared";
pub const PKG: &str = "cloudflared";

pub const CONFIG_DIR: &str = "/etc/cloudflared";
pub const CONFIG_PATH: &str = "/etc/cloudflared/config.yml";
pub const CREDENTIALS_PATH: &str = "/etc/cloudflared/pupitre.json";
pub const UNIT_PATH: &str = "/etc/systemd/system/cloudflared.service";
pub const SOURCE_PATH: &str = "/etc/apt/sources.list.d/cloudflared.list";

pub const KEYRING_PATH: &str = "/usr/share/keyrings/cloudflare-main.gpg";
pub const SOURCE_LINE: &str = "deb [signed-by=/usr/share/keyrings/cloudflare-main.gpg] https://pkg.cloudflare.com/cloudflared any main\n";

const KEY_URL: &str = "https://pkg.cloudflare.com/cloudflare-main.gpg";

/// Covers the edge's minute-plus propagation of a new tunnel, yet stays under the agent's 3-minute systemctl wait.
pub const UNIT_FILE: &str = "[Unit]
Description=Cloudflare Tunnel (Pupitre)
After=network-online.target
Wants=network-online.target

[Service]
Type=notify
ExecStart=/usr/bin/cloudflared --no-autoupdate --config /etc/cloudflared/config.yml tunnel run
Restart=always
RestartSec=5
TimeoutStartSec=150

[Install]
WantedBy=multi-user.target
";

const UNKNOWN_TUNNEL: &str = "Tunnel not found";

const REGISTERED: &str = "Registered tunnel connection";

/// A retry cycle is about a dozen lines; several cycles hold the answer whatever the connection was doing.
const VERIFIED_LINES: i64 = 60;

const KEPT_SAID_LINES: usize = 2;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials {
    #[serde(rename = "AccountTag", default)]
    pub account_tag: String,
    #[serde(rename = "TunnelID", default)]
    pub tunnel_id: String,
    #[serde(rename = "TunnelSecret", default)]
    pub tunnel_secret: String,
}

impl Credentials {
    pub fn encode(&self) -> Vec<u8> {
        let mut content = gocompat::json::marshal(self);
        content.push(b'\n');

        content
    }
}

pub fn recorded(ctx: &Context) -> Credentials {
    file::read(ctx, CREDENTIALS_PATH).ok().and_then(|raw| gocompat::json::unmarshal(&raw).ok()).unwrap_or_default()
}

/// systemctl only says the job failed; the daemon's own journal says why.
pub fn start_failure(ctx: &Context, error: Error) -> Error {
    let said = systemd::diagnose(ctx, UNIT);

    if said.contains(UNKNOWN_TUNNEL) {
        return t!("modules.cloudflared.start_failed", error.to_string(), t!("cloudflared.tunnel.unknown")).into();
    }

    if said.is_empty() {
        return error;
    }

    t!("modules.cloudflared.start_failed", error.to_string(), said).into()
}

/// A notify unit goes active only once a connection registered, so only an inactive one is judged on its journal.
pub fn registered(ctx: &Context) -> Result<()> {
    if systemd::active(ctx, UNIT) {
        return Ok(());
    }

    let said = systemd::recent(ctx, UNIT, VERIFIED_LINES);

    let Some(refused) = said.rfind(UNKNOWN_TUNNEL) else {
        return Ok(());
    };

    // A new tunnel's first attempts can reach an edge not yet told about it; a later registration outweighs them.
    if said.rfind(REGISTERED).is_some_and(|at| at > refused) {
        return Ok(());
    }

    Err(t!("cloudflared.tunnel.unknown").into())
}

/// Only a warning, never a verdict: a slow link gets there seconds later, and failing would refuse an install that worked.
pub fn serving(ctx: &Context) -> (bool, String) {
    let said = systemd::recent(ctx, UNIT, VERIFIED_LINES);

    if said.contains(REGISTERED) || systemd::active(ctx, UNIT) {
        return (true, String::new());
    }

    (false, last_said(&said))
}

fn last_said(said: &str) -> String {
    let lines: Vec<&str> = said.split(" / ").collect();
    let kept = &lines[lines.len().saturating_sub(KEPT_SAID_LINES)..];

    kept.join(" / ")
}

pub fn installed(ctx: &Context) -> bool {
    apt::installed(ctx, PKG)
}

pub fn version(ctx: &Context) -> Result<String> {
    Ok(apt::version(ctx, PKG)?)
}

pub fn install(ctx: &Context) -> Result<()> {
    add_repository(ctx)?;
    apt::install(ctx, &[PKG])?;

    Ok(())
}

fn add_repository(ctx: &Context) -> Result<()> {
    if !file::exists(ctx, KEYRING_PATH) {
        apt::dearmor_key(ctx, KEY_URL, KEYRING_PATH)?;
    }

    if !file::same(ctx, SOURCE_PATH, SOURCE_LINE.as_bytes()) {
        file::write_atomic(ctx, SOURCE_PATH, SOURCE_LINE.as_bytes(), 0o644)?;
    }

    apt::refresh_added(ctx, SOURCE_PATH, &[KEYRING_PATH])?;

    Ok(())
}

pub fn write_credentials(ctx: &Context, content: &Credentials) -> Result<()> {
    ctx.sys().mkdir_all(CONFIG_DIR, 0o755)?;
    file::write_atomic(ctx, CREDENTIALS_PATH, &content.encode(), 0o600)?;

    Ok(())
}

/// Rewriting Host defeats a dev server's allowedHosts check without touching its vite.config.ts.
pub fn ingress(tunnel_id: &str, published: &[Route]) -> Vec<u8> {
    let mut out = String::new();

    let _ = writeln!(out, "# Generated by pupitred — source: {}", registry::DEFAULT_CONF);
    let _ = writeln!(out, "tunnel: {tunnel_id}");
    let _ = writeln!(out, "credentials-file: {CREDENTIALS_PATH}");
    out += "originRequest:\n  connectTimeout: 30s\ningress:\n";

    // The Host is left as published: the gate reads it to pick the route, then sends the origin's own.
    for route in published {
        let _ = writeln!(out, "  # {}", route.project);
        let _ = writeln!(out, "  - hostname: {}", route.hostname);
        let _ = writeln!(out, "    service: http://{}", gate::ADDRESS);
    }

    out += "  - service: http_status:404\n";

    out.into_bytes()
}

#[cfg(test)]
mod tests;
