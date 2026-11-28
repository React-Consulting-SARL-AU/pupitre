use std::io;
use std::path::PathBuf;

use serde_json::Value;

use crate::files::{JsonObject, VersionedFile, VersionedRead};
use crate::migrations::{PREFERENCES_BASELINE, PREFERENCES_MIGRATIONS};

/// Only what the app decides without a window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Preferences {
    pub launch_at_login: bool,
    pub local_agents: bool,
    pub local_agents_unattended: bool,
    pub notifications: bool,
    /// The interface zoom (View › Zoom In / Zoom Out / Actual Size), 1 at actual size.
    pub zoom: f32,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            launch_at_login: false,
            local_agents: false,
            local_agents_unattended: false,
            notifications: true,
            zoom: 1.,
        }
    }
}

const ZOOM: &str = "zoom";

const FIELDS: [&str; 4] = [
    "launchAtLogin",
    "localAgents",
    "localAgentsUnattended",
    "notifications",
];

impl Preferences {
    fn flags(&mut self) -> [&mut bool; 4] {
        [
            &mut self.launch_at_login,
            &mut self.local_agents,
            &mut self.local_agents_unattended,
            &mut self.notifications,
        ]
    }

    fn from_document(document: &JsonObject) -> Self {
        let mut read = Self::default();

        for (key, flag) in FIELDS.iter().zip(read.flags()) {
            if let Some(Value::Bool(held)) = document.get(*key) {
                *flag = *held;
            }
        }

        if let Some(zoom) = document.get(ZOOM).and_then(Value::as_f64) {
            read.zoom = zoom as f32;
        }

        read
    }

    fn to_document(mut self) -> JsonObject {
        let zoom = self.zoom;
        let mut document: JsonObject = FIELDS
            .iter()
            .zip(self.flags())
            .map(|(key, flag)| ((*key).to_owned(), Value::Bool(*flag)))
            .collect();

        document.insert(ZOOM.to_owned(), serde_json::json!(zoom));
        document
    }
}

/// A file written by a newer version of the app is read, and never written.
pub struct PreferencesStore {
    file: VersionedFile,
    current: Preferences,
}

impl PreferencesStore {
    pub fn open(path: impl Into<PathBuf>) -> io::Result<Self> {
        let mut file = VersionedFile::new(path, PREFERENCES_MIGRATIONS, PREFERENCES_BASELINE);

        let current = match file.read()? {
            VersionedRead::Read { document, .. } => Preferences::from_document(&document),
            VersionedRead::Absent | VersionedRead::Corrupt { .. } => Preferences::default(),
        };

        Ok(Self { file, current })
    }

    pub fn read(&self) -> Preferences {
        self.current
    }

    pub fn set(&mut self, change: impl FnOnce(&mut Preferences)) -> io::Result<Preferences> {
        change(&mut self.current);
        self.file.write(&self.current.to_document())?;

        Ok(self.current)
    }
}
