use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::names::{APP_MCP_NAME, SERVER_MCP_COMMAND, is_pupitre_mcp_name, machine_mcp_name};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpEntry {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Client {
    ClaudeCode,
    ClaudeDesktop,
    Codex,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientState {
    pub id: Client,
    pub found: bool,
    /// The `pupitre*` entries the client holds, read back from it rather than assumed.
    pub declared: Vec<String>,
    pub problem: Option<String>,
}

pub struct CliRun {
    pub code: Option<i32>,
    pub stdout: String,
}

/// Every path and CLI comes from here, so tests lay clients in a temporary folder and never touch the real ones.
pub trait ClientDeps {
    fn claude_cli(&self) -> Option<String>;

    fn codex_cli(&self) -> Option<String>;

    fn claude_desktop_config(&self) -> Option<String>;

    fn claude_code_config(&self) -> String;

    fn run(&self, file: &str, args: &[String]) -> CliRun;

    fn read_file(&self, path: &str) -> Option<String>;

    fn write_file(&self, path: &str, content: &str);
}

type Held = BTreeMap<String, McpEntry>;

/// An app opened from the Finder gets a bare PATH: the places installers use are looked at too.
pub fn binary_dirs(home: &str, path: Option<&str>) -> Vec<String> {
    let usual = [
        format!("{home}/.local/bin"),
        format!("{home}/.claude/local"),
        format!("{home}/.bun/bin"),
        format!("{home}/.npm-global/bin"),
        "/opt/homebrew/bin".to_owned(),
        "/usr/local/bin".to_owned(),
        "/usr/bin".to_owned(),
        "/bin".to_owned(),
    ];
    let mut dirs: Vec<String> = Vec::new();

    for dir in usual.into_iter().chain(
        path.unwrap_or_default()
            .split(':')
            .filter(|dir| !dir.is_empty())
            .map(str::to_owned),
    ) {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }

    dirs
}

pub fn first_executable(
    name: &str,
    dirs: &[String],
    executable: impl Fn(&str) -> bool,
) -> Option<String> {
    dirs.iter()
        .map(|dir| format!("{dir}/{name}"))
        .find(|path| executable(path))
}

pub fn app_entry(nc: &str, socket: &str) -> McpEntry {
    McpEntry {
        name: APP_MCP_NAME.to_owned(),
        command: nc.to_owned(),
        args: vec!["-U".to_owned(), socket.to_owned()],
    }
}

/// BatchMode: a key that needs a passphrase fails at once instead of waiting on a prompt nobody sees.
pub fn machine_entry(ssh: &str, ssh_name: &str, config: Option<&str>, host: &str) -> McpEntry {
    let mut args: Vec<String> = config
        .map(|config| vec!["-F".to_owned(), config.to_owned()])
        .unwrap_or_default();

    args.extend(["-o", "BatchMode=yes", host, SERVER_MCP_COMMAND, "mcp"].map(str::to_owned));

    McpEntry {
        name: machine_mcp_name(ssh_name),
        command: ssh.to_owned(),
        args,
    }
}

/// Only the entries Pupitre may own: a client's other servers are never read further.
fn held_from(servers: Option<&Value>) -> Held {
    let Some(Value::Object(servers)) = servers else {
        return Held::new();
    };

    servers
        .iter()
        .filter(|(name, _)| is_pupitre_mcp_name(name))
        .filter_map(|(name, raw)| {
            let entry = raw.as_object()?;
            let args = entry
                .get("args")
                .and_then(Value::as_array)
                .map(|args| {
                    args.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();

            Some((
                name.clone(),
                McpEntry {
                    name: name.clone(),
                    command: entry
                        .get("command")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    args,
                },
            ))
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    pub remove: Vec<String>,
    pub add: Vec<McpEntry>,
}

/// A changed entry is taken out then laid again: no client CLI rewrites one in place.
pub fn plan(held: &Held, wanted: &[McpEntry]) -> Plan {
    let remove = held
        .values()
        .filter(|entry| !wanted.contains(entry))
        .map(|entry| entry.name.clone())
        .collect();
    let add = wanted
        .iter()
        .filter(|entry| held.get(&entry.name) != Some(entry))
        .cloned()
        .collect();

    Plan { remove, add }
}

fn parsed(content: Option<String>) -> Option<Map<String, Value>> {
    let Some(content) = content else {
        return Some(Map::new());
    };

    match serde_json::from_str(&content) {
        Ok(Value::Object(document)) => Some(document),
        _ => None,
    }
}

fn outcome(id: Client, held: Option<&Held>, problem: Option<String>) -> ClientState {
    ClientState {
        id,
        found: true,
        declared: held
            .map(|held| held.keys().cloned().collect())
            .unwrap_or_default(),
        problem,
    }
}

fn absent(id: Client) -> ClientState {
    ClientState {
        id,
        found: false,
        declared: Vec::new(),
        problem: None,
    }
}

fn through_cli(
    cli: &str,
    held: &Held,
    wanted: &[McpEntry],
    remove_args: impl Fn(&str) -> Vec<String>,
    add_args: impl Fn(&McpEntry) -> Vec<String>,
    deps: &dyn ClientDeps,
) -> Option<String> {
    let Plan { remove, add } = plan(held, wanted);

    for name in remove {
        let done = deps.run(cli, &remove_args(&name));

        if done.code != Some(0) {
            return Some(format!("{name}: remove exited {:?}", done.code));
        }
    }

    for entry in add {
        let done = deps.run(cli, &add_args(&entry));

        if done.code != Some(0) {
            return Some(format!("{}: add exited {:?}", entry.name, done.code));
        }
    }

    None
}

fn strings(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| (*part).to_owned()).collect()
}

fn claude_code_held(deps: &dyn ClientDeps) -> Option<Held> {
    let document = parsed(deps.read_file(&deps.claude_code_config()))?;

    Some(held_from(document.get("mcpServers")))
}

fn claude_code(wanted: Option<&[McpEntry]>, deps: &dyn ClientDeps) -> ClientState {
    let Some(cli) = deps.claude_cli() else {
        return absent(Client::ClaudeCode);
    };
    let Some(held) = claude_code_held(deps) else {
        let problem = format!("{} does not parse", deps.claude_code_config());
        return outcome(Client::ClaudeCode, None, Some(problem));
    };
    let Some(wanted) = wanted else {
        return outcome(Client::ClaudeCode, Some(&held), None);
    };

    let problem = through_cli(
        &cli,
        &held,
        wanted,
        |name| strings(&["mcp", "remove", "--scope", "user", name]),
        |entry| {
            let mut args = strings(&[
                "mcp",
                "add",
                "--scope",
                "user",
                &entry.name,
                "--",
                &entry.command,
            ]);
            args.extend(entry.args.iter().cloned());
            args
        },
        deps,
    );

    outcome(Client::ClaudeCode, claude_code_held(deps).as_ref(), problem)
}

fn codex_held(cli: &str, deps: &dyn ClientDeps) -> Option<Held> {
    let listing = deps.run(cli, &strings(&["mcp", "list", "--json"]));
    let Value::Array(items) = serde_json::from_str::<Value>(&listing.stdout).ok()? else {
        return Some(Held::new());
    };

    let servers: Map<String, Value> = items
        .into_iter()
        .filter_map(|item| {
            let name = item.get("name")?.as_str()?.to_owned();
            Some((name, item.get("transport").cloned().unwrap_or(Value::Null)))
        })
        .collect();

    Some(held_from(Some(&Value::Object(servers))))
}

fn codex(wanted: Option<&[McpEntry]>, deps: &dyn ClientDeps) -> ClientState {
    let Some(cli) = deps.codex_cli() else {
        return absent(Client::Codex);
    };
    let Some(held) = codex_held(&cli, deps) else {
        return outcome(
            Client::Codex,
            None,
            Some("codex mcp list --json does not parse".to_owned()),
        );
    };
    let Some(wanted) = wanted else {
        return outcome(Client::Codex, Some(&held), None);
    };

    let problem = through_cli(
        &cli,
        &held,
        wanted,
        |name| strings(&["mcp", "remove", name]),
        |entry| {
            let mut args = strings(&["mcp", "add", &entry.name, "--", &entry.command]);
            args.extend(entry.args.iter().cloned());
            args
        },
        deps,
    );

    outcome(Client::Codex, codex_held(&cli, deps).as_ref(), problem)
}

/// No CLI here: the file is read, only `pupitre*` entries change, and every other key is written back as read.
fn claude_desktop(wanted: Option<&[McpEntry]>, deps: &dyn ClientDeps) -> ClientState {
    let Some(path) = deps.claude_desktop_config() else {
        return absent(Client::ClaudeDesktop);
    };
    let Some(mut document) = parsed(deps.read_file(&path)) else {
        return outcome(
            Client::ClaudeDesktop,
            None,
            Some(format!("{path} does not parse")),
        );
    };

    let servers = match document.get("mcpServers") {
        Some(Value::Object(servers)) => servers.clone(),
        _ => Map::new(),
    };
    let held = held_from(Some(&Value::Object(servers.clone())));

    let Some(wanted) = wanted else {
        return outcome(Client::ClaudeDesktop, Some(&held), None);
    };

    let Plan { remove, add } = plan(&held, wanted);

    if remove.is_empty() && add.is_empty() {
        return outcome(Client::ClaudeDesktop, Some(&held), None);
    }

    let mut written: Map<String, Value> = servers
        .into_iter()
        .filter(|(name, _)| !remove.contains(name))
        .collect();

    for entry in add {
        written.insert(
            entry.name,
            json!({ "args": entry.args, "command": entry.command }),
        );
    }

    let laid = held_from(Some(&Value::Object(written.clone())));

    document.insert("mcpServers".to_owned(), Value::Object(written));

    let mut text = serde_json::to_string_pretty(&Value::Object(document)).unwrap_or_default();
    text.push('\n');
    deps.write_file(&path, &text);

    outcome(Client::ClaudeDesktop, Some(&laid), None)
}

/// Every client found gets exactly `wanted` among its `pupitre*` entries; `None` only reads them back.
pub fn sync_clients(wanted: Option<&[McpEntry]>, deps: &dyn ClientDeps) -> Vec<ClientState> {
    vec![
        claude_code(wanted, deps),
        claude_desktop(wanted, deps),
        codex(wanted, deps),
    ]
}

fn claude_desktop_held(deps: &dyn ClientDeps) -> Option<Held> {
    let path = deps.claude_desktop_config()?;
    let document = parsed(deps.read_file(&path))?;

    Some(held_from(document.get("mcpServers")))
}

/// What each client holds among its `pupitre*` entries, in full, so a later `sync_client` can put it back;
/// `None` for a client that is absent or unreadable.
pub fn held_entries(deps: &dyn ClientDeps) -> Vec<(Client, Option<Vec<McpEntry>>)> {
    let entries = |held: Option<Held>| held.map(|held| held.into_values().collect());

    vec![
        (
            Client::ClaudeCode,
            entries(deps.claude_cli().and_then(|_| claude_code_held(deps))),
        ),
        (Client::ClaudeDesktop, entries(claude_desktop_held(deps))),
        (
            Client::Codex,
            entries(deps.codex_cli().and_then(|cli| codex_held(&cli, deps))),
        ),
    ]
}

/// One client given exactly `wanted` among its `pupitre*` entries, as `sync_clients` does for each.
pub fn sync_client(client: Client, wanted: &[McpEntry], deps: &dyn ClientDeps) -> ClientState {
    match client {
        Client::ClaudeCode => claude_code(Some(wanted), deps),
        Client::ClaudeDesktop => claude_desktop(Some(wanted), deps),
        Client::Codex => codex(Some(wanted), deps),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use super::*;

    #[derive(Default)]
    struct Fake {
        files: RefCell<HashMap<String, String>>,
        runs: RefCell<Vec<Vec<String>>>,
        codex_listing: String,
        claude: bool,
        codex: bool,
        desktop: bool,
        failing: bool,
    }

    impl ClientDeps for Fake {
        fn claude_cli(&self) -> Option<String> {
            self.claude.then(|| "/tmp/fake/claude".to_owned())
        }

        fn codex_cli(&self) -> Option<String> {
            self.codex.then(|| "/tmp/fake/codex".to_owned())
        }

        fn claude_desktop_config(&self) -> Option<String> {
            self.desktop.then(|| "desktop.json".to_owned())
        }

        fn claude_code_config(&self) -> String {
            "claude.json".to_owned()
        }

        fn run(&self, file: &str, args: &[String]) -> CliRun {
            let mut line = vec![file.to_owned()];
            line.extend(args.iter().cloned());
            self.runs.borrow_mut().push(line);

            CliRun {
                code: Some(if self.failing { 1 } else { 0 }),
                stdout: self.codex_listing.clone(),
            }
        }

        fn read_file(&self, path: &str) -> Option<String> {
            self.files.borrow().get(path).cloned()
        }

        fn write_file(&self, path: &str, content: &str) {
            self.files
                .borrow_mut()
                .insert(path.to_owned(), content.to_owned());
        }
    }

    fn entry(name: &str, command: &str) -> McpEntry {
        McpEntry {
            name: name.to_owned(),
            command: command.to_owned(),
            args: vec!["-U".to_owned(), "/s".to_owned()],
        }
    }

    #[test]
    fn a_changed_entry_is_removed_then_laid_again() {
        let held: Held = [entry("pupitre", "/old/nc"), entry("pupitre-gone", "ssh")]
            .into_iter()
            .map(|entry| (entry.name.clone(), entry))
            .collect();

        let planned = plan(&held, &[entry("pupitre", "/new/nc")]);

        assert_eq!(planned.remove, ["pupitre", "pupitre-gone"]);
        assert_eq!(planned.add, [entry("pupitre", "/new/nc")]);
        assert_eq!(
            plan(&held, &held.values().cloned().collect::<Vec<_>>()),
            Plan {
                remove: vec![],
                add: vec![]
            }
        );
    }

    #[test]
    fn claude_desktop_keeps_every_other_key_and_server() {
        let fake = Fake {
            desktop: true,
            ..Fake::default()
        };
        fake.write_file(
            "desktop.json",
            r#"{"theme":"dark","mcpServers":{"playwright":{"command":"npx"},"pupitre-old":{"command":"ssh","args":[]}}}"#,
        );

        let states = sync_clients(Some(&[entry("pupitre", "/usr/bin/nc")]), &fake);
        let written: Value =
            serde_json::from_str(&fake.read_file("desktop.json").unwrap_or_default())
                .unwrap_or_default();

        assert_eq!(written["theme"], "dark");
        assert_eq!(written["mcpServers"]["playwright"]["command"], "npx");
        assert!(written["mcpServers"].get("pupitre-old").is_none());
        assert_eq!(
            written["mcpServers"]["pupitre"]["args"],
            json!(["-U", "/s"])
        );
        assert_eq!(states[1].declared, ["pupitre"]);
        assert!(!states[0].found);
        assert!(!states[2].found);
    }

    #[test]
    fn claude_desktop_is_written_back_in_the_order_it_was_read() {
        let fake = Fake {
            desktop: true,
            ..Fake::default()
        };
        fake.write_file(
            "desktop.json",
            r#"{"zoom":1,"mcpServers":{"zeta":{"command":"z"},"pupitre":{"command":"old","args":[]},"alpha":{"command":"a"}},"after":true}"#,
        );

        sync_clients(Some(&[entry("pupitre", "nc")]), &fake);

        assert_eq!(
            fake.read_file("desktop.json").as_deref(),
            Some(
                "{\n  \"zoom\": 1,\n  \"mcpServers\": {\n    \"zeta\": {\n      \"command\": \"z\"\n    },\n    \"alpha\": {\n      \"command\": \"a\"\n    },\n    \"pupitre\": {\n      \"args\": [\n        \"-U\",\n        \"/s\"\n      ],\n      \"command\": \"nc\"\n    }\n  },\n  \"after\": true\n}\n"
            )
        );
    }

    #[test]
    fn an_unparsable_config_is_reported_and_left_alone() {
        let fake = Fake {
            desktop: true,
            ..Fake::default()
        };
        fake.write_file("desktop.json", "{ not json");

        let states = sync_clients(Some(&[entry("pupitre", "nc")]), &fake);

        assert_eq!(
            states[1].problem.as_deref(),
            Some("desktop.json does not parse")
        );
        assert_eq!(
            fake.read_file("desktop.json").as_deref(),
            Some("{ not json")
        );
    }

    #[test]
    fn claude_code_goes_through_its_cli_at_user_scope() {
        let fake = Fake {
            claude: true,
            ..Fake::default()
        };
        fake.write_file(
            "claude.json",
            r#"{"mcpServers":{"pupitre":{"command":"/old","args":[]}}}"#,
        );

        sync_clients(Some(&[entry("pupitre", "/new")]), &fake);

        assert_eq!(
            fake.runs
                .borrow()
                .iter()
                .map(|run| run.join(" "))
                .collect::<Vec<_>>(),
            [
                "/tmp/fake/claude mcp remove --scope user pupitre",
                "/tmp/fake/claude mcp add --scope user pupitre -- /new -U /s",
            ]
        );
    }

    #[test]
    fn a_failing_cli_names_the_entry() {
        let fake = Fake {
            claude: true,
            failing: true,
            ..Fake::default()
        };

        let states = sync_clients(Some(&[entry("pupitre", "/new")]), &fake);

        assert_eq!(
            states[0].problem.as_deref(),
            Some("pupitre: add exited Some(1)")
        );
    }

    fn held_by(fake: &Fake, client: Client) -> Option<Vec<McpEntry>> {
        held_entries(fake)
            .into_iter()
            .find(|(id, _)| *id == client)
            .and_then(|(_, entries)| entries)
    }

    #[test]
    fn held_entries_reads_every_client_in_full_and_none_when_absent_or_unreadable() {
        let fake = Fake {
            claude: true,
            desktop: true,
            codex: true,
            codex_listing: "oops".to_owned(),
            ..Fake::default()
        };
        fake.write_file(
            "claude.json",
            r#"{"mcpServers":{"pupitre":{"command":"/usr/bin/nc","args":["-U","/s"]},"other":{"command":"x"}}}"#,
        );
        fake.write_file("desktop.json", "{ not json");

        assert_eq!(
            held_entries(&fake),
            [
                (
                    Client::ClaudeCode,
                    Some(vec![entry("pupitre", "/usr/bin/nc")])
                ),
                (Client::ClaudeDesktop, None),
                (Client::Codex, None),
            ]
        );
        assert_eq!(
            held_entries(&Fake::default())
                .into_iter()
                .map(|(_, entries)| entries)
                .collect::<Vec<_>>(),
            [None, None, None]
        );
    }

    #[test]
    fn read_replace_restore_gives_back_claude_desktops_original_bytes() {
        let fake = Fake {
            desktop: true,
            ..Fake::default()
        };
        let original = "{\n  \"theme\": \"dark\",\n  \"mcpServers\": {\n    \"playwright\": {\n      \"command\": \"npx\"\n    },\n    \"pupitre\": {\n      \"args\": [\n        \"-U\",\n        \"/old.sock\"\n      ],\n      \"command\": \"/usr/bin/nc\"\n    },\n    \"pupitre-mclovin\": {\n      \"args\": [\n        \"mclovin\"\n      ],\n      \"command\": \"/usr/bin/ssh\"\n    }\n  },\n  \"zoom\": 1\n}\n";
        fake.write_file("desktop.json", original);

        let backup = held_by(&fake, Client::ClaudeDesktop).expect("readable");

        sync_client(Client::ClaudeDesktop, &[entry("pupitre", "/new/nc")], &fake);
        assert_ne!(fake.read_file("desktop.json").as_deref(), Some(original));

        let restored = sync_client(Client::ClaudeDesktop, &backup, &fake);

        assert_eq!(fake.read_file("desktop.json").as_deref(), Some(original));
        assert_eq!(restored.declared, ["pupitre", "pupitre-mclovin"]);
    }

    #[test]
    fn a_restore_through_claude_codes_cli_lays_back_what_was_held() {
        let fake = Fake {
            claude: true,
            ..Fake::default()
        };
        fake.write_file(
            "claude.json",
            r#"{"mcpServers":{"pupitre":{"command":"/old","args":["-U","/s"]}}}"#,
        );

        let backup = held_by(&fake, Client::ClaudeCode).expect("readable");

        sync_client(Client::ClaudeCode, &[entry("pupitre", "/new")], &fake);
        fake.write_file(
            "claude.json",
            r#"{"mcpServers":{"pupitre":{"command":"/new","args":["-U","/s"]}}}"#,
        );
        fake.runs.borrow_mut().clear();

        sync_client(Client::ClaudeCode, &backup, &fake);

        assert_eq!(
            fake.runs
                .borrow()
                .iter()
                .map(|run| run.join(" "))
                .collect::<Vec<_>>(),
            [
                "/tmp/fake/claude mcp remove --scope user pupitre",
                "/tmp/fake/claude mcp add --scope user pupitre -- /old -U /s",
            ]
        );
    }

    #[test]
    fn a_restore_through_codexs_cli_removes_what_was_not_held() {
        let mut fake = Fake {
            codex: true,
            codex_listing: "[]".to_owned(),
            ..Fake::default()
        };

        let backup = held_by(&fake, Client::Codex).expect("readable");

        sync_client(Client::Codex, &[entry("pupitre", "/new")], &fake);
        fake.codex_listing =
            r#"[{"name":"pupitre","transport":{"command":"/new","args":["-U","/s"]}}]"#.to_owned();
        fake.runs.borrow_mut().clear();

        let restored = sync_client(Client::Codex, &backup, &fake);

        assert!(backup.is_empty());
        assert!(
            fake.runs
                .borrow()
                .iter()
                .any(|run| run.join(" ") == "/tmp/fake/codex mcp remove pupitre")
        );
        assert!(
            !fake
                .runs
                .borrow()
                .iter()
                .any(|run| run.get(2).is_some_and(|verb| verb == "add"))
        );
        assert_eq!(restored.id, Client::Codex);
    }

    #[test]
    fn sync_client_does_what_sync_clients_does_for_that_client() {
        let one = Fake {
            desktop: true,
            ..Fake::default()
        };
        let all = Fake {
            desktop: true,
            ..Fake::default()
        };

        let alone = sync_client(Client::ClaudeDesktop, &[entry("pupitre", "nc")], &one);
        let together = sync_clients(Some(&[entry("pupitre", "nc")]), &all);

        assert_eq!(alone, together[1]);
        assert_eq!(one.read_file("desktop.json"), all.read_file("desktop.json"));
    }

    #[test]
    fn codex_is_read_back_from_its_listing() {
        let fake = Fake {
            codex: true,
            codex_listing: r#"[{"name":"pupitre","transport":{"command":"nc","args":["-U","/s"]}},{"name":"other","transport":{}}]"#.to_owned(),
            ..Fake::default()
        };

        let states = sync_clients(None, &fake);

        assert_eq!(states[2].declared, ["pupitre"]);
        assert!(
            fake.runs
                .borrow()
                .iter()
                .all(|run| run[1..] == ["mcp", "list", "--json"])
        );
    }

    #[test]
    fn a_codex_listing_that_does_not_parse_is_a_problem() {
        let fake = Fake {
            codex: true,
            codex_listing: "oops".to_owned(),
            ..Fake::default()
        };

        assert_eq!(
            sync_clients(None, &fake)[2].problem.as_deref(),
            Some("codex mcp list --json does not parse")
        );
    }

    #[test]
    fn machine_entries_run_the_server_side_mcp_in_batch_mode() {
        let entry = machine_entry("/usr/bin/ssh", "mclovin", Some("/cfg"), "pupitre-mclovin");

        assert_eq!(entry.name, "pupitre-mclovin");
        assert_eq!(
            entry.args.join(" "),
            "-F /cfg -o BatchMode=yes pupitre-mclovin /usr/local/bin/pupitred mcp"
        );
        assert_eq!(app_entry("/usr/bin/nc", "/s").args, ["-U", "/s"]);
    }

    #[test]
    fn binaries_are_looked_for_beyond_a_bare_path() {
        let dirs = binary_dirs("/h", Some("/usr/bin:/custom:"));

        assert_eq!(dirs.first().map(String::as_str), Some("/h/.local/bin"));
        assert_eq!(dirs.last().map(String::as_str), Some("/custom"));
        assert_eq!(dirs.iter().filter(|dir| *dir == "/usr/bin").count(), 1);
        assert_eq!(
            first_executable("claude", &dirs, |path| path == "/opt/homebrew/bin/claude"),
            Some("/opt/homebrew/bin/claude".to_owned())
        );
    }
}
