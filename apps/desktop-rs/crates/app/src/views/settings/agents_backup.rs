//! A trial identity shares the MCP entry names (`pupitre`, `pupitre-<machine>`) with the installed app: before its
//! switch writes them, the reader sees what changes in which file, and the entries held before are kept to put back.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use local_mcp::{Client, McpEntry, plan};
use serde_json::{Value, json};

use crate::views::settings::agents_clients::Clients;

/// In the trial's own folder: written once, before the first change, so it always holds what was there first.
pub const BACKUP_FILE: &str = "mcp-entries-before.json";
pub const DESKTOP_COPY: &str = "claude-desktop-config-before.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientChange {
    pub client: Client,
    pub file: String,
    pub replaced: Vec<String>,
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

pub type HeldEntries = Vec<(Client, Option<Vec<McpEntry>>)>;

const CLIENTS: [(Client, &str); 3] = [
    (Client::ClaudeCode, "claude-code"),
    (Client::ClaudeDesktop, "claude-desktop"),
    (Client::Codex, "codex"),
];

fn key_of(client: Client) -> &'static str {
    CLIENTS
        .iter()
        .find(|(held, _)| *held == client)
        .map_or("claude-code", |(_, key)| key)
}

fn client_of(key: &str) -> Option<Client> {
    CLIENTS
        .iter()
        .find(|(_, held)| *held == key)
        .map(|(client, _)| *client)
}

/// Where each client keeps its entries, as the reader would look for it.
fn file_of(client: Client, clients: &dyn Clients) -> String {
    match client {
        Client::ClaudeCode => clients.claude_code_config(),
        Client::ClaudeDesktop => clients.claude_desktop_config().unwrap_or_default(),
        Client::Codex => "~/.codex/config.toml".to_owned(),
    }
}

/// What turning the switch on would do to each client found, nothing for a client it leaves as is.
pub fn preview(
    held: &HeldEntries,
    wanted: &[McpEntry],
    clients: &dyn Clients,
) -> Vec<ClientChange> {
    held.iter()
        .filter_map(|(client, entries)| {
            let entries = entries.as_ref()?;
            let by_name: BTreeMap<String, McpEntry> = entries
                .iter()
                .map(|entry| (entry.name.clone(), entry.clone()))
                .collect();
            let planned = plan(&by_name, wanted);
            let added_names: Vec<String> =
                planned.add.iter().map(|entry| entry.name.clone()).collect();
            let replaced = planned
                .remove
                .iter()
                .filter(|name| added_names.contains(name))
                .cloned()
                .collect::<Vec<_>>();
            let removed = planned
                .remove
                .iter()
                .filter(|name| !added_names.contains(name))
                .cloned()
                .collect::<Vec<_>>();
            let added = added_names
                .into_iter()
                .filter(|name| !replaced.contains(name))
                .collect::<Vec<_>>();

            (!replaced.is_empty() || !added.is_empty() || !removed.is_empty()).then(|| {
                ClientChange {
                    client: *client,
                    file: file_of(*client, clients),
                    replaced,
                    added,
                    removed,
                }
            })
        })
        .collect()
}

pub fn backup_path(own: &Path) -> PathBuf {
    own.join(BACKUP_FILE)
}

fn backup_text(held: &HeldEntries) -> String {
    let clients: serde_json::Map<String, Value> = held
        .iter()
        .filter_map(|(client, entries)| {
            let entries = entries.as_ref()?;
            let listed = entries
                .iter()
                .map(|entry| json!({ "name": entry.name, "command": entry.command, "args": entry.args }))
                .collect();

            Some((key_of(*client).to_owned(), Value::Array(listed)))
        })
        .collect();

    let mut text = serde_json::to_string_pretty(&json!({ "clients": clients })).unwrap_or_default();

    text.push('\n');
    text
}

fn entry_of(value: &Value) -> Option<McpEntry> {
    Some(McpEntry {
        name: value.get("name")?.as_str()?.to_owned(),
        command: value.get("command")?.as_str()?.to_owned(),
        args: value
            .get("args")?
            .as_array()?
            .iter()
            .map(|arg| arg.as_str().map(str::to_owned))
            .collect::<Option<_>>()?,
    })
}

fn parsed(text: &str) -> Option<Vec<(Client, Vec<McpEntry>)>> {
    let document: Value = serde_json::from_str(text).ok()?;
    let clients = document.get("clients")?.as_object()?;

    clients
        .iter()
        .map(|(key, entries)| {
            let client = client_of(key)?;
            let entries = entries
                .as_array()?
                .iter()
                .map(entry_of)
                .collect::<Option<_>>()?;

            Some((client, entries))
        })
        .collect()
}

/// Kept once: a second switch-on leaves the first record, the one from before any change, in place. Claude
/// Desktop's file is also kept byte for byte: the entry-level restore matches it exactly only when Electron wrote it.
pub fn keep_backup(
    own: &Path,
    held: &HeldEntries,
    desktop_config: Option<&Path>,
) -> std::io::Result<()> {
    let path = backup_path(own);

    if path.exists() {
        return Ok(());
    }

    if let Some(config) = desktop_config.filter(|config| config.exists()) {
        std::fs::copy(config, own.join(DESKTOP_COPY))?;
    }

    std::fs::write(path, backup_text(held))
}

pub fn read_backup(own: &Path) -> Option<Vec<(Client, Vec<McpEntry>)>> {
    parsed(&std::fs::read_to_string(backup_path(own)).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::settings::agents_clients::RunClients;

    fn entry(name: &str, socket: &str) -> McpEntry {
        McpEntry {
            name: name.to_owned(),
            command: "/usr/bin/nc".to_owned(),
            args: vec!["-U".to_owned(), socket.to_owned()],
        }
    }

    #[test]
    fn the_preview_names_what_is_replaced_added_and_removed_in_each_file() {
        let clients = RunClients::default();
        let held: HeldEntries = vec![
            (
                Client::ClaudeCode,
                Some(vec![
                    entry("pupitre", "/electron/mcp.sock"),
                    entry("pupitre-gone", "/x"),
                ]),
            ),
            (Client::ClaudeDesktop, None),
            (
                Client::Codex,
                Some(vec![entry("pupitre", "/trial/mcp.sock")]),
            ),
        ];
        let wanted = vec![
            entry("pupitre", "/trial/mcp.sock"),
            entry("pupitre-atelier", "/y"),
        ];

        let changes = preview(&held, &wanted, &clients);

        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].client, Client::ClaudeCode);
        assert_eq!(changes[0].replaced, vec!["pupitre"]);
        assert_eq!(changes[0].added, vec!["pupitre-atelier"]);
        assert_eq!(changes[0].removed, vec!["pupitre-gone"]);
        assert!(changes[0].file.ends_with(".claude.json"));
        assert_eq!(changes[1].client, Client::Codex);
        assert!(changes[1].replaced.is_empty());
        assert_eq!(changes[1].added, vec!["pupitre-atelier"]);
    }

    #[test]
    fn the_backup_is_kept_once_and_reads_back_whole() {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let first: HeldEntries = vec![
            (
                Client::ClaudeCode,
                Some(vec![entry("pupitre", "/electron/mcp.sock")]),
            ),
            (Client::Codex, None),
        ];
        let later: HeldEntries = vec![(
            Client::ClaudeCode,
            Some(vec![entry("pupitre", "/trial/mcp.sock")]),
        )];

        let desktop = folder.path().join("claude_desktop_config.json");
        let written_by_electron = "{\n  \"mcpServers\": {}\n}";

        std::fs::write(&desktop, written_by_electron).unwrap_or_else(|error| panic!("{error}"));
        keep_backup(folder.path(), &first, Some(&desktop))
            .unwrap_or_else(|error| panic!("{error}"));
        std::fs::write(&desktop, "changed").unwrap_or_else(|error| panic!("{error}"));
        keep_backup(folder.path(), &later, Some(&desktop))
            .unwrap_or_else(|error| panic!("{error}"));

        assert_eq!(
            read_backup(folder.path()),
            Some(vec![(
                Client::ClaudeCode,
                vec![entry("pupitre", "/electron/mcp.sock")]
            )])
        );
        assert_eq!(
            std::fs::read_to_string(folder.path().join(DESKTOP_COPY))
                .ok()
                .as_deref(),
            Some(written_by_electron),
            "the file as Electron left it, byte for byte"
        );
    }
}
