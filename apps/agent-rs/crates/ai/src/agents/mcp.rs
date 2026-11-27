use std::collections::BTreeMap;

use gocompat::fmt::quote;
use gocompat::json::{self, nullable};
use i18n::t;
use modules::{Context, Outcome, Result};
use serde::Deserialize;
use sys::user;

use super::{HOME, Target, USER, allow, browser};

pub const MCP_NAME: &str = "pupitre";
pub const MCP_SUBCOMMAND: &str = "mcp";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Client {
    Claude,
    Codex,
}

/// The client's own CLI writes its configuration: the file is the client's, and its format moves with its releases.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mcp {
    pub cli: String,
    /// Relative to dev's home, read through the rooted primitives.
    pub config: &'static str,
    /// The settings whose permissions.allow lets the tools run without a prompt; empty for a client without that list.
    pub settings: &'static str,
    client: Client,
}

/// A stdio MCP server as a client declares it: a name, then the command that starts it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub name: String,
    pub command: Vec<String>,
}

pub(super) fn pupitre_server() -> Server {
    Server { name: MCP_NAME.into(), command: vec![sudo::BINARY.into(), MCP_SUBCOMMAND.into()] }
}

pub fn claude_mcp(cli: &str) -> Mcp {
    Mcp { cli: cli.into(), config: ".claude.json", settings: ".claude/settings.json", client: Client::Claude }
}

pub fn codex_mcp(cli: &str) -> Mcp {
    Mcp { cli: cli.into(), config: ".codex/config.toml", settings: "", client: Client::Codex }
}

impl Mcp {
    fn add(&self, server: &Server) -> Vec<String> {
        let scope: &[&str] = match self.client {
            Client::Claude => &["--scope", "user"],
            Client::Codex => &[],
        };

        let mut argv = vec![self.cli.clone(), "mcp".into(), "add".into()];
        argv.extend(scope.iter().map(|word| word.to_string()));
        argv.extend([server.name.clone(), "--".into()]);
        argv.extend(server.command.iter().cloned());

        argv
    }

    fn remove(&self, name: &str) -> Vec<String> {
        let mut argv = vec![self.cli.clone(), "mcp".into(), "remove".into()];

        if self.client == Client::Claude {
            argv.extend(["--scope".into(), "user".into()]);
        }

        argv.push(name.into());

        argv
    }

    fn registered(&self, config: &[u8], server: &Server) -> bool {
        match self.client {
            Client::Claude => claude_registered(config, server),
            Client::Codex => codex_registered(config, server),
        }
    }
}

pub(super) fn has_server(ctx: &Context, client: &Mcp, server: &Server) -> bool {
    ctx.sys().read_file_in(HOME, client.config).is_ok_and(|raw| client.registered(&raw, server))
}

pub(super) fn has_name(ctx: &Context, client: &Mcp, name: &str) -> bool {
    ctx.sys().read_file_in(HOME, client.config).is_ok_and(|raw| named_in(&raw, name))
}

pub(super) fn register_mcp(ctx: &Context, target: &Target) -> Result<()> {
    let Some(client) = &target.mcp else {
        return Ok(());
    };

    register(ctx, client, "register-mcp", &pupitre_server())
}

/// An entry under our name that runs something else is replaced: the name is Pupitre's.
pub(super) fn register(ctx: &Context, client: &Mcp, step: &str, server: &Server) -> Result<()> {
    ctx.step(step, || {
        if has_server(ctx, client, server) {
            return Ok(Outcome::Skipped);
        }

        let _ = user::run(ctx, USER, &client.remove(&server.name));
        user::run(ctx, USER, &client.add(server))?;

        if !has_server(ctx, client, server) {
            return Err(t!("module.ai.mcp.unregistered", client.config).into());
        }

        Ok(Outcome::Done)
    })
}

pub(super) fn unregister_name(ctx: &Context, client: &Mcp, step: &str, name: &str) -> Result<()> {
    ctx.step(step, || {
        if !has_name(ctx, client, name) {
            return Ok(Outcome::Skipped);
        }

        user::run(ctx, USER, &client.remove(name))?;

        Ok(Outcome::Done)
    })
}

pub fn unregister(ctx: &Context, target: &Target) -> Result<()> {
    let Some(client) = &target.mcp else {
        return Ok(());
    };

    allow::disallow_tools(ctx, target, "disallow-mcp-tools", allow::ALLOW_RULE)?;
    unregister_name(ctx, client, "unregister-mcp", MCP_NAME)?;

    browser::forget_browser(ctx, target)
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct ClaudeServer {
    #[serde(default, deserialize_with = "nullable")]
    pub command: String,
    #[serde(default, deserialize_with = "nullable")]
    pub args: Vec<String>,
}

#[derive(Default, Deserialize)]
struct ClaudeDocument {
    #[serde(rename = "mcpServers", default, deserialize_with = "nullable")]
    servers: BTreeMap<String, Nullable<ClaudeServer>>,
}

/// A null entry reads as Go's zero struct rather than failing the whole file.
#[derive(Default)]
struct Nullable<T>(T);

impl<'de, T: Deserialize<'de> + Default> Deserialize<'de> for Nullable<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        Ok(Nullable(Option::<T>::deserialize(deserializer)?.unwrap_or_default()))
    }
}

pub(super) fn claude_servers(config: &[u8]) -> BTreeMap<String, ClaudeServer> {
    json::unmarshal::<ClaudeDocument>(config)
        .map(|document| document.servers.into_iter().map(|(name, server)| (name, server.0)).collect())
        .unwrap_or_default()
}

pub(super) fn claude_registered(config: &[u8], server: &Server) -> bool {
    claude_servers(config).get(&server.name).is_some_and(|found| found.command == server.command[0] && found.args == server.command[1..])
}

/// Claude's file is JSON and Codex's TOML: a name is declared when either reader finds its entry.
fn named_in(config: &[u8], name: &str) -> bool {
    claude_servers(config).contains_key(name) || codex_server(config, name).2
}

pub(super) fn codex_registered(config: &[u8], server: &Server) -> bool {
    let (command, args, declared) = codex_server(config, &server.name);
    if !declared {
        return false;
    }

    let quoted: Vec<String> = server.command[1..].iter().map(|arg| quote(arg)).collect();

    command == quote(&server.command[0]) && args == format!("[{}]", quoted.join(","))
}

/// Only our table is read, line by line: a TOML parser for two keys would be one more dependency of the binary.
fn codex_server(config: &[u8], name: &str) -> (String, String, bool) {
    let (mut command, mut args) = (String::new(), String::new());
    let (mut inside, mut declared) = (false, false);
    let header = format!("[mcp_servers.{name}]");

    for line in String::from_utf8_lossy(config).split('\n') {
        let trimmed = line.trim();

        if trimmed.starts_with('[') {
            inside = trimmed == header;
            declared = declared || inside;

            continue;
        }

        let Some((key, value)) = trimmed.split_once('=') else {
            continue;
        };

        if !inside {
            continue;
        }

        match key.trim() {
            "command" => command = value.trim().to_string(),
            "args" => args = value.trim().replace(' ', ""),
            _ => {}
        }
    }

    (command, args, declared)
}
