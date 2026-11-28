use std::path::Path;

use data::files::JsonObject;
use data::memory::{MEMORY_FILE, MemoryStore, merge};
use gpui::{App, Global};
use serde_json::Value;

/// What the window remembers between runs (`data::memory`): each store owns its own keys.
pub struct Memory {
    store: Option<MemoryStore>,
    held: JsonObject,
}

impl Global for Memory {}

impl Memory {
    /// A file nobody can read starts the app on its defaults: a convenience never stops a launch.
    pub fn open(folder: &Path) -> Self {
        match MemoryStore::open(folder.join(MEMORY_FILE)) {
            Ok(store) => Self {
                held: store.read().clone(),
                store: Some(store),
            },
            Err(error) => {
                log::warn!("{MEMORY_FILE} unreadable: {error}");
                Self::for_the_run()
            }
        }
    }

    /// For `--demo`, `--data` and the tests: remembered for the run, written nowhere.
    pub fn for_the_run() -> Self {
        Self {
            store: None,
            held: JsonObject::new(),
        }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.held.get(key)
    }

    /// Merges: the stores write their keys independently, as Electron's `writeNavigation` did.
    pub fn remember(&mut self, patch: JsonObject) {
        merge(&mut self.held, patch.clone());

        if let Some(store) = self.store.as_mut()
            && let Err(error) = store.remember(patch)
        {
            log::warn!("{MEMORY_FILE} not written: {error}");
        }
    }
}

pub fn remember(cx: &mut App, patch: impl IntoIterator<Item = (&'static str, Value)>) {
    let patch: JsonObject = patch
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect();

    remember_all(cx, patch);
}

pub fn remember_all(cx: &mut App, patch: JsonObject) {
    if cx.has_global::<Memory>() {
        cx.global_mut::<Memory>().remember(patch);
    }
}

pub fn recall(cx: &App, key: &str) -> Option<Value> {
    cx.try_global::<Memory>()?.get(key).cloned()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn what_is_remembered_survives_a_reopen() {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let mut memory = Memory::open(folder.path());

        if let Value::Object(patch) = json!({ "view": "services", "theme": "dark" }) {
            memory.remember(patch);
        }

        if let Value::Object(patch) = json!({ "theme": null }) {
            memory.remember(patch);
        }

        let reopened = Memory::open(folder.path());

        assert_eq!(reopened.get("view"), Some(&json!("services")));
        assert_eq!(reopened.get("theme"), None);
    }
}
