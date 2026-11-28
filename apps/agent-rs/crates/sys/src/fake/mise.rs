use std::collections::BTreeMap;

use gocompat::sprintf;

use super::{FakeState, MISE_GLOBAL_CONFIG, Outcome, copy, fail, printed};
use crate::{Command, Output, Result};

const MISE_INSTALLS: &str = "/home/dev/.local/share/mise/installs/";

impl FakeState {
    /// Tools holds each tool's default, versions everything installed beside it; mise ls prints the union.
    pub(super) fn mise(&mut self, args: &[String]) -> Result<Output> {
        let words: Vec<&String> = args.iter().filter(|arg| !arg.starts_with('-')).collect();

        let Some(verb) = words.first() else {
            return fail("mise", "error: a subcommand is required");
        };

        match verb.as_str() {
            "use" => {
                for spec in &words[1..] {
                    let (tool, version) = parse_tool(spec);

                    if let Some(previous) = self.tools.get(&tool).cloned() {
                        let resolved = self.resolved(&tool, &previous);
                        self.add_version(&tool, resolved);
                    }

                    self.tools.insert(tool.clone(), version.clone());

                    let resolved = self.resolved(&tool, &version);
                    self.add_version(&tool, resolved);
                    self.mutate(format!("mise use {tool}@{version}"));
                }

                self.write_mise_global();
            }
            "install" => {
                for spec in &words[1..] {
                    let (tool, version) = parse_tool(spec);
                    let resolved = self.resolved(&tool, &version);

                    self.add_version(&tool, resolved);
                    self.mutate(format!("mise install {tool}@{version}"));
                }
            }
            "uninstall" => {
                for spec in &words[1..] {
                    let (tool, version) = parse_tool(spec);

                    self.drop_version(&tool, &version);
                    self.mutate(format!("mise uninstall {spec}"));
                }
            }
            "upgrade" => {
                for tool in &words[1..] {
                    let Some(next) = self.upgrades.remove(&format!("mise:{tool}")) else {
                        continue;
                    };

                    self.tools.insert(tool.to_string(), next);
                    self.mutate(format!("mise upgrade {tool}"));
                }
            }
            "where" => {
                let tool = words.get(1).map(|tool| tool.as_str()).unwrap_or_default();

                let Some(version) = self.tools.get(tool) else {
                    return fail("mise", &format!("mise {tool} not installed"));
                };

                return Ok(printed(&format!("{MISE_INSTALLS}{tool}/{version}\n")));
            }
            "trust" => {
                let folders: Vec<&str> = words[1..].iter().map(|word| word.as_str()).collect();
                self.mutate(format!("mise trust {}", folders.join(" ")));
            }
            "ls" | "list" => return Ok(printed(&self.tool_list())),
            other => return fail("mise", &format!("error: unrecognized subcommand '{other}'")),
        }

        Ok(Output::default())
    }

    /// The program after -- runs as the same user; its output and failures are its own.
    pub(super) fn mise_exec(&self, cmd: &Command) -> Outcome {
        let args = &cmd.argv[2..];

        match args.iter().position(|arg| arg == "--") {
            Some(at) if at + 1 < args.len() => Outcome::Exec(Command { argv: args[at + 1..].to_vec(), ..copy(cmd) }),
            _ => Outcome::Answered(fail("mise", "error: a command is required after --")),
        }
    }

    /// A fuzzy request resolves to the release a test announced under upgrades ("mise:node@22"), else stays as asked.
    fn resolved(&self, tool: &str, version: &str) -> String {
        self.upgrades.get(&format!("mise:{tool}@{version}")).cloned().unwrap_or_else(|| version.to_string())
    }

    pub fn add_version(&mut self, tool: &str, version: String) {
        let held = self.versions.entry(tool.to_string()).or_default();

        if !held.contains(&version) {
            held.push(version);
        }
    }

    /// The default goes only with the last version, as a request in the real configuration outlives its release.
    fn drop_version(&mut self, tool: &str, version: &str) {
        if version == "latest" {
            self.tools.remove(tool);
            self.versions.remove(tool);

            return;
        }

        if let Some(held) = self.versions.get_mut(tool) {
            held.retain(|kept| kept != version);

            if !held.is_empty() {
                return;
            }
        }

        self.versions.remove(tool);

        if self.tools.get(tool).is_some_and(|default| default == version) {
            self.tools.remove(tool);
        }
    }

    fn write_mise_global(&mut self) {
        let mut out = String::from("[tools]\n");

        for (name, version) in &self.tools {
            out.push_str(&sprintf!("%q = %q\n", name.as_str(), version.as_str()));
        }

        self.dirs.insert("/home/dev/.config/mise".to_string());
        self.files.insert(MISE_GLOBAL_CONFIG.to_string(), out.into_bytes());
    }

    fn tool_list(&self) -> String {
        let mut held: BTreeMap<&str, Vec<&str>> = BTreeMap::new();

        for (name, version) in &self.tools {
            held.entry(name).or_default().push(version);
        }

        for (name, versions) in &self.versions {
            let listed = held.entry(name).or_default();

            for version in versions {
                if !listed.contains(&version.as_str()) {
                    listed.push(version);
                }
            }
        }

        let mut out = String::new();

        for (name, mut versions) in held {
            versions.sort_unstable();

            for version in versions {
                out.push_str(&format!("{name}  {version}  ~/.config/mise/config.toml\n"));
            }
        }

        out
    }
}

/// The last "@" splits only when it opens a version, not a scoped npm package as in npm:@openai/codex@latest.
fn parse_tool(spec: &str) -> (String, String) {
    match spec.rfind('@') {
        Some(at) if at > 0 && !spec[..at].ends_with(['/', ':']) && at != spec.len() - 1 => {
            (spec[..at].to_string(), spec[at + 1..].to_string())
        }
        _ => (spec.to_string(), "latest".to_string()),
    }
}
