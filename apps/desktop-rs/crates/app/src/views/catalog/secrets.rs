use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use gpui::{App, Global};
use serde_json::{Map, Value};

const GENERATED_BYTES: usize = 24;

/// What a screen may know of a secret; the value never takes this shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    pub filled: bool,
    pub generated: bool,
    pub revealed: bool,
}

pub type Marks = BTreeMap<String, BTreeMap<String, Mark>>;

struct Held {
    value: String,
    generated: bool,
    revealed: bool,
}

/// The secrets typed or generated for an install, per server and module, until the agent takes them.
#[derive(Default)]
pub struct Vault {
    servers: BTreeMap<String, BTreeMap<String, BTreeMap<String, Held>>>,
}

impl Global for Vault {}

/// The item key of a list of secrets: `<key>.<index>`, as the secrets line numbers them.
pub fn item_key(key: &str, index: usize) -> String {
    format!("{key}.{index}")
}

/// Base64url: safe in a connection string, a systemd unit and a shell argument alike.
fn drawn() -> String {
    let mut bytes = [0u8; GENERATED_BYTES];

    getrandom::fill(&mut bytes).unwrap_or_else(|error| panic!("no system randomness: {error}"));
    URL_SAFE_NO_PAD.encode(bytes)
}

impl Vault {
    pub fn global(cx: &mut App) -> &mut Self {
        cx.default_global::<Self>()
    }

    fn module(&mut self, server: &str, module: &str) -> &mut BTreeMap<String, Held> {
        self.servers
            .entry(server.to_owned())
            .or_default()
            .entry(module.to_owned())
            .or_default()
    }

    pub fn set(&mut self, server: &str, module: &str, key: &str, value: &str) {
        if value.is_empty() {
            self.module(server, module).remove(key);
            return;
        }

        self.module(server, module).insert(
            key.to_owned(),
            Held {
                value: value.to_owned(),
                generated: false,
                revealed: false,
            },
        );
    }

    pub fn generate(&mut self, server: &str, module: &str, key: &str) {
        self.module(server, module).insert(
            key.to_owned(),
            Held {
                value: drawn(),
                generated: true,
                revealed: false,
            },
        );
    }

    /// Reveals once: a second call answers nothing, whoever asks.
    pub fn reveal(&mut self, server: &str, module: &str, key: &str) -> Option<String> {
        let held = self.module(server, module).get_mut(key)?;

        if held.revealed {
            return None;
        }

        held.revealed = true;

        Some(held.value.clone())
    }

    pub fn marks(&self, server: &str) -> Marks {
        self.servers
            .get(server)
            .map(|modules| {
                modules
                    .iter()
                    .filter(|(_, secrets)| !secrets.is_empty())
                    .map(|(module, secrets)| {
                        let marks = secrets
                            .iter()
                            .map(|(key, held)| {
                                let mark = Mark {
                                    filled: !held.value.is_empty(),
                                    generated: held.generated,
                                    revealed: held.revealed,
                                };

                                (key.clone(), mark)
                            })
                            .collect();

                        (module.clone(), marks)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The secrets line, one object per module; it stays until the agent took it, so a refused Apply resends it.
    pub fn line(&self, server: &str, modules: &[String]) -> Map<String, Value> {
        let Some(held) = self.servers.get(server) else {
            return Map::new();
        };

        modules
            .iter()
            .filter_map(|module| {
                let secrets: Map<String, Value> = held
                    .get(module)?
                    .iter()
                    .map(|(key, held)| (key.clone(), Value::String(held.value.clone())))
                    .collect();

                (!secrets.is_empty()).then(|| (module.clone(), Value::Object(secrets)))
            })
            .collect()
    }

    pub fn holds_any(&self, server: &str) -> bool {
        self.servers
            .get(server)
            .is_some_and(|modules| modules.values().any(|secrets| !secrets.is_empty()))
    }

    pub fn forget(&mut self, server: &str) {
        self.servers.remove(server);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_screen_learns_only_a_mark() {
        let mut vault = Vault::default();

        vault.set("s", "db.postgres", "password", "hunter2");

        let marks = vault.marks("s");

        assert_eq!(
            marks["db.postgres"]["password"],
            Mark {
                filled: true,
                generated: false,
                revealed: false
            }
        );
        assert!(!format!("{marks:?}").contains("hunter2"));
    }

    #[test]
    fn a_cleared_secret_is_forgotten() {
        let mut vault = Vault::default();

        vault.set("s", "m", "k", "v");
        vault.set("s", "m", "k", "");

        assert!(vault.marks("s").is_empty());
    }

    #[test]
    fn a_generated_secret_is_shown_once_then_never() {
        let mut vault = Vault::default();

        vault.generate("s", "m", "k");

        let first = vault.reveal("s", "m", "k");

        assert!(first.as_ref().is_some_and(|value| value.len() == 32));
        assert_eq!(vault.reveal("s", "m", "k"), None);
        assert!(vault.marks("s")["m"]["k"].revealed);
        assert_eq!(
            vault.line("s", &["m".to_owned()])["m"]["k"],
            Value::String(first.unwrap_or_default())
        );
    }

    #[test]
    fn the_line_numbers_list_items_and_keeps_only_the_asked_modules() {
        let mut vault = Vault::default();

        vault.set("s", "tool.keys", &item_key("keys", 0), "a");
        vault.set("s", "tool.keys", &item_key("keys", 1), "b");
        vault.set("s", "other", "k", "c");

        let line = vault.line("s", &["tool.keys".to_owned()]);

        assert_eq!(
            Value::Object(line),
            serde_json::json!({ "tool.keys": { "keys.0": "a", "keys.1": "b" } })
        );
    }

    #[test]
    fn two_servers_never_mix_and_forgetting_empties_one() {
        let mut vault = Vault::default();

        vault.set("a", "m", "k", "1");
        vault.set("b", "m", "k", "2");
        vault.forget("a");

        assert!(!vault.holds_any("a"));
        assert!(vault.holds_any("b"));
    }
}
