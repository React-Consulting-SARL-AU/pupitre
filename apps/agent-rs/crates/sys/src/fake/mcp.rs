use gocompat::fmt::quote;
use gocompat::json::{self, Map, Value};

use super::{FakeState, base, fail};
use crate::{Command, Output, Result};

impl FakeState {
    /// claude and codex keep their MCP servers in their own file, which `<cli> mcp add|remove` rewrites like the real ones.
    pub(super) fn mcp(&mut self, cmd: &Command) -> Result<Output> {
        let program = base(&cmd.argv[0]).to_string();
        let verb = cmd.argv[2].as_str();

        let words: Vec<&String> = cmd.argv[3..].iter().filter(|word| *word != "--scope" && *word != "user").collect();
        let separator = words.iter().position(|word| *word == "--");

        if words.is_empty() || (verb == "add" && (separator != Some(1) || words.len() < 3)) {
            return fail(&program, &format!("usage: {program} mcp add <name> -- <command> [args...]"));
        }

        let home = self.users.get(&cmd.user).filter(|home| !home.is_empty()).cloned().unwrap_or_else(|| format!("/home/{}", cmd.user));
        let name = words[0].clone();
        let command: Vec<String> = separator.map(|at| words[at + 1..].iter().map(|word| word.to_string()).collect()).unwrap_or_default();

        match (program.as_str(), verb) {
            ("claude", "add") => self.claude_servers(&home, |servers| {
                servers.insert(name, stdio(&command));
            }),
            ("claude", "remove") => self.claude_remove(&home, &name),
            ("codex", "add") => self.codex_servers(&home, &name, &command),
            ("codex", "remove") => self.codex_servers(&home, &name, &[]),
            _ => fail(&program, &format!("unknown mcp verb {verb}")),
        }
    }

    fn claude_document(&self, home: &str) -> Map<String, Value> {
        let raw = self.files.get(&format!("{home}/.claude.json")).cloned().unwrap_or_default();

        match json::decode(&raw) {
            Ok(Value::Object(document)) => document,
            _ => Map::new(),
        }
    }

    fn claude_servers(&mut self, home: &str, change: impl FnOnce(&mut Map<String, Value>)) -> Result<Output> {
        let mut document = self.claude_document(home);

        let mut servers = match document.remove("mcpServers") {
            Some(Value::Object(servers)) => servers,
            _ => Map::new(),
        };

        change(&mut servers);
        document.insert("mcpServers".to_string(), Value::Object(servers));

        self.write_file(&format!("{home}/.claude.json"), &json::marshal(&document), 0o600).map(|()| Output::default())
    }

    fn claude_remove(&mut self, home: &str, name: &str) -> Result<Output> {
        let listed = matches!(self.claude_document(home).get("mcpServers"), Some(Value::Object(servers)) if servers.get(name).is_some_and(|server| !server.is_null()));
        if !listed {
            return fail("claude", &format!("No MCP server found with name: {name}"));
        }

        self.claude_servers(home, |servers| {
            servers.remove(name);
        })
    }

    /// Drops the named table, then appends it again when a command is given.
    fn codex_servers(&mut self, home: &str, name: &str, command: &[String]) -> Result<Output> {
        let path = format!("{home}/.codex/config.toml");
        let header = format!("[mcp_servers.{name}]");
        let current = String::from_utf8_lossy(self.files.get(&path).map(Vec::as_slice).unwrap_or_default()).into_owned();

        let mut kept: Vec<String> = Vec::new();
        let mut inside = false;

        for line in current.trim_end_matches('\n').split('\n') {
            if line.starts_with('[') {
                inside = line == header;
            }

            if !inside && !line.is_empty() {
                kept.push(line.to_string());
            }
        }

        if let Some((program, args)) = command.split_first() {
            let quoted: Vec<String> = args.iter().map(|arg| quote(arg)).collect();

            kept.push(header);
            kept.push(format!("command = {}", quote(program)));
            kept.push(format!("args = [{}]", quoted.join(", ")));
        }

        self.write_file(&path, format!("{}\n", kept.join("\n")).as_bytes(), 0o600).map(|()| Output::default())
    }
}

fn stdio(command: &[String]) -> Value {
    let (program, args) = command.split_first().map(|(program, args)| (program.clone(), args.to_vec())).unwrap_or_default();

    let mut server = Map::new();
    server.insert("type".to_string(), Value::from("stdio"));
    server.insert("command".to_string(), Value::from(program));
    server.insert("args".to_string(), Value::from(args));
    server.insert("env".to_string(), Value::Object(Map::new()));

    Value::Object(server)
}
