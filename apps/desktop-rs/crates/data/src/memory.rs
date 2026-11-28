use std::io;
use std::path::PathBuf;

use serde_json::Value;

use crate::files::{JsonObject, VersionedFile, VersionedRead};
use crate::local_storage::LocalStorage;
use crate::migrations::{MEMORY_BASELINE, MEMORY_MIGRATIONS};

pub const MEMORY_FILE: &str = "memory.json";

const NAVIGATION: &str = "pupitre.navigation.v1";
const ONBOARDING: &str = "pupitre.onboarding";
const SIDEBAR_MORE: &str = "pupitre.sidebar.more";

/// What the window remembers between runs; each screen owns its keys, named as Electron's renderer named them.
pub struct MemoryStore {
    file: VersionedFile,
    held: JsonObject,
}

impl MemoryStore {
    /// A corrupt file is kept aside and the app starts on its defaults.
    pub fn open(path: impl Into<PathBuf>) -> io::Result<Self> {
        let mut file = VersionedFile::new(path, MEMORY_MIGRATIONS, MEMORY_BASELINE);
        let held = match file.read()? {
            VersionedRead::Read { document, .. } => document,
            VersionedRead::Absent | VersionedRead::Corrupt { .. } => JsonObject::new(),
        };

        Ok(Self { file, held })
    }

    pub fn read(&self) -> &JsonObject {
        &self.held
    }

    /// Merges the patch; a `null` value forgets its key. False when a newer app's file is left whole.
    pub fn remember(&mut self, patch: JsonObject) -> io::Result<bool> {
        merge(&mut self.held, patch);

        self.file.write(&self.held)
    }
}

pub fn merge(held: &mut JsonObject, patch: JsonObject) {
    for (key, value) in patch {
        if value.is_null() {
            held.remove(&key);
        } else {
            held.insert(key, value);
        }
    }
}

/// Electron's renderer keys, mapped onto this file: navigation spread as it was, onboarding and the sidebar fold under their own key.
pub fn from_local_storage(storage: &LocalStorage) -> JsonObject {
    let mut memory = JsonObject::new();

    if let Some(Ok(Value::Object(navigation))) = storage
        .values
        .get(NAVIGATION)
        .map(|text| serde_json::from_str::<Value>(text))
    {
        memory.extend(navigation);
    }

    if let Some(Ok(onboarding)) = storage
        .values
        .get(ONBOARDING)
        .map(|text| serde_json::from_str::<Value>(text))
    {
        memory.insert("onboarding".to_owned(), onboarding);
    }

    if let Some(fold) = storage.values.get(SIDEBAR_MORE) {
        memory.insert("sidebarMore".to_owned(), Value::Bool(fold == "open"));
    }

    memory
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_patch_merges_and_a_null_forgets() {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let path = folder.path().join(MEMORY_FILE);
        let mut store = MemoryStore::open(&path).unwrap_or_else(|error| panic!("{error}"));

        let first = json!({ "view": "services", "theme": "dark" });
        let second = json!({ "view": "dashboard", "theme": null });

        for patch in [first, second] {
            if let Value::Object(patch) = patch {
                store
                    .remember(patch)
                    .unwrap_or_else(|error| panic!("{error}"));
            }
        }

        let reopened = MemoryStore::open(&path).unwrap_or_else(|error| panic!("{error}"));

        assert_eq!(reopened.read().get("view"), Some(&json!("dashboard")));
        assert_eq!(reopened.read().get("theme"), None);
        assert_eq!(reopened.read().get("version"), Some(&json!(1)));
    }

    #[test]
    fn the_electron_renderer_keys_land_under_ours() {
        let mut storage = LocalStorage::default();

        storage.values.insert(
            NAVIGATION.to_owned(),
            r#"{"view":"services","project":"intranet","theme":"dark"}"#.to_owned(),
        );
        storage
            .values
            .insert(ONBOARDING.to_owned(), r#"{"step":"install"}"#.to_owned());
        storage
            .values
            .insert(SIDEBAR_MORE.to_owned(), "open".to_owned());
        storage
            .values
            .insert("pupitre.history.v1".to_owned(), "[]".to_owned());

        let memory = from_local_storage(&storage);

        assert_eq!(memory.get("view"), Some(&json!("services")));
        assert_eq!(memory.get("theme"), Some(&json!("dark")));
        assert_eq!(
            memory.get("onboarding"),
            Some(&json!({ "step": "install" }))
        );
        assert_eq!(memory.get("sidebarMore"), Some(&json!(true)));
        assert_eq!(memory.len(), 5);
    }
}
