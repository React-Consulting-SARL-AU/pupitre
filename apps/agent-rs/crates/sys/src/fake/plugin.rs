use gocompat::json::{self, Map, Value};

use super::{FakeState, fail};
use crate::{Command, Output, Result};

const SETTINGS: &str = ".claude/settings.json";
const INSTALLED: &str = ".claude/plugins/installed_plugins.json";

impl FakeState {
    /// `claude plugin marketplace add <dir>`, `install <plugin>@<marketplace>` and `update` record what the real CLI records, folder marketplaces only.
    pub(super) fn plugin(&mut self, cmd: &Command) -> Result<Output> {
        let home = self.users.get(&cmd.user).filter(|home| !home.is_empty()).cloned().unwrap_or_else(|| format!("/home/{}", cmd.user));
        let words: Vec<&str> = cmd.argv[2..].iter().map(String::as_str).filter(|word| *word != "--scope" && *word != "user").collect();

        match words.as_slice() {
            ["marketplace", "add", dir] => self.add_marketplace(&home, dir),
            ["install", id] | ["update", id] => self.record_plugin(&home, id, words[0] == "install"),
            _ => fail("claude", &format!("unknown plugin command {}", words.join(" "))),
        }
    }

    fn document(&self, path: &str) -> Map<String, Value> {
        match json::decode(self.files.get(path).map(Vec::as_slice).unwrap_or_default()) {
            Ok(Value::Object(document)) => document,
            _ => Map::new(),
        }
    }

    fn add_marketplace(&mut self, home: &str, dir: &str) -> Result<Output> {
        let Some(Value::String(name)) = self.document(&format!("{dir}/.claude-plugin/marketplace.json")).remove("name") else {
            return fail("claude", &format!("Marketplace file not found at {dir}/.claude-plugin/marketplace.json"));
        };

        let source =
            Value::Object(Map::from_iter([("source".to_string(), Value::from("directory")), ("path".to_string(), Value::from(dir))]));

        self.edit_settings(home, "extraKnownMarketplaces", &name, Value::Object(Map::from_iter([("source".to_string(), source)])))
    }

    fn record_plugin(&mut self, home: &str, id: &str, install: bool) -> Result<Output> {
        let (plugin, marketplace) = id.split_once('@').unwrap_or((id, ""));

        let dir = match self.document(&format!("{home}/{SETTINGS}")).get("extraKnownMarketplaces").and_then(|known| known.get(marketplace))
        {
            Some(known) => known.pointer("/source/path").and_then(Value::as_str).unwrap_or_default().to_string(),
            None => return fail("claude", &format!("Plugin \"{plugin}\" not found in any configured marketplace")),
        };

        let installed_path = format!("{home}/{INSTALLED}");
        let mut installed = self.document(&installed_path);
        let already = installed.get("plugins").and_then(|plugins| plugins.get(id)).is_some();

        if install && already {
            return Ok(Output::default());
        }

        if !install && !already {
            return fail("claude", &format!("Plugin \"{plugin}\" is not installed"));
        }

        let version =
            self.document(&format!("{dir}/{plugin}/.claude-plugin/plugin.json")).get("version").cloned().unwrap_or(Value::from("unknown"));
        let entry = Map::from_iter([("scope".to_string(), Value::from("user")), ("version".to_string(), version)]);

        installed.insert("version".to_string(), Value::from(2));
        let plugins = installed.entry("plugins").or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(plugins) = plugins {
            plugins.insert(id.to_string(), Value::Array(vec![Value::Object(entry)]));
        }

        self.write_file(&installed_path, &json::marshal(&installed), 0o600)?;

        self.edit_settings(home, "enabledPlugins", id, Value::Bool(true))
    }

    fn edit_settings(&mut self, home: &str, section: &str, key: &str, value: Value) -> Result<Output> {
        let path = format!("{home}/{SETTINGS}");
        let mut settings = self.document(&path);

        if let Value::Object(entries) = settings.entry(section).or_insert_with(|| Value::Object(Map::new())) {
            entries.insert(key.to_string(), value);
        }

        self.write_file(&path, &json::marshal(&settings), 0o600).map(|()| Output::default())
    }
}
