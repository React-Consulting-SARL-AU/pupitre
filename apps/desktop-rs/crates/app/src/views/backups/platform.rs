use std::cell::RefCell;
use std::collections::HashMap;

use agent_client::CallError;
use contract::schema::{BackupPart, BackupRunResult};

use crate::views::backups::store::{Counts, Listed, Platform, Trigger};

const LISTED: &str = include_str!("../../../demo/backups/listed.json");

/// The demo's console: the recorded list, then what this run's backups and deletions told it.
pub struct DemoPlatform {
    backups: RefCell<HashMap<String, Vec<Listed>>>,
}

impl DemoPlatform {
    pub fn new() -> Self {
        let backups = serde_json::from_str(LISTED).unwrap_or_else(|error| {
            log::warn!("demo backups unreadable: {error}");
            HashMap::new()
        });

        Self {
            backups: RefCell::new(backups),
        }
    }
}

impl Platform for DemoPlatform {
    fn backups(&self, server: &str) -> Result<Vec<Listed>, CallError> {
        Ok(self
            .backups
            .borrow()
            .get(server)
            .cloned()
            .unwrap_or_default())
    }

    fn declared(&self, server: &str, run: &BackupRunResult, name: Option<&str>) {
        let counted =
            |kind: fn(&BackupPart) -> bool| run.parts.iter().filter(|part| kind(part)).count();
        let listed = Listed {
            id: run.id.clone(),
            created_at: chrono::Utc::now().to_rfc3339(),
            name: name.map(str::to_owned),
            trigger: Trigger::Manual,
            bytes: run.bytes,
            counts: Counts {
                databases: counted(|part| matches!(part, BackupPart::Database(_))),
                projects: counted(|part| matches!(part, BackupPart::Project(_))),
                paths: counted(|part| matches!(part, BackupPart::Path(_))),
                home: counted(|part| matches!(part, BackupPart::Home(_))) > 0,
            },
        };

        self.backups
            .borrow_mut()
            .entry(server.to_owned())
            .or_default()
            .insert(0, listed);
    }

    fn forgotten(&self, server: &str, id: &str) {
        if let Some(listed) = self.backups.borrow_mut().get_mut(server) {
            listed.retain(|backup| backup.id != id);
        }
    }
}
