use contract::{BACKUP_PROJECTS_NONE, BackupContentProject, BackupContentsResult, BackupDeleteResult};
use core_modules::backup::{ID, Settings, storage_refused};
use i18n::t;

use crate::manifest::ID_PATTERN;
use crate::retention::remove;
use crate::service::{Service, unconfigured, unnamed};

impl Service {
    /// An engine that does not answer is named as unreadable rather than failing the list.
    pub fn contents(&self) -> modules::Result<BackupContentsResult> {
        self.options().engine.inspect(ID, |ctx| {
            let settings = Settings::read(ctx);
            let mut result = BackupContentsResult::default();

            for project in self.options().reader.declared_projects()? {
                let included = settings.projects != BACKUP_PROJECTS_NONE && !settings.leaves_out_project(&project.name);

                result.projects.push(BackupContentProject { repo: !project.repo.is_empty(), name: project.name, included });
            }

            for held in self.holdings(ctx) {
                if held.error.is_some() {
                    result.unreadable.push(held.engine.name.into());

                    continue;
                }

                for mut item in held.items() {
                    item.included = settings.databases && !settings.leaves_out_database(&item.item);
                    result.databases.push(item);
                }
            }

            Ok(result)
        })
    }

    pub fn delete(&self, id: &str) -> modules::Result<BackupDeleteResult> {
        self.options().engine.command(ID, None, |ctx| {
            if !ID_PATTERN.is_match(id) {
                return Err(protocol::Error::bad_request(t!("backup.location.invalid", id))
                    .with_fix(t!("backup.location.invalid.fix"))
                    .into());
            }

            let settings = Settings::read(ctx);
            if !settings.configured() {
                return Err(unconfigured().into());
            }

            let server = self.server_id();
            if server.is_empty() {
                return Err(unnamed().into());
            }

            let client = self.bucket(settings.client());
            let prefix = format!("{}{id}/", settings.server_prefix(&server));

            let removed = remove(&client, &prefix).map_err(|error| storage_refused(&error))?;

            let mut record = self.record(ctx);
            record.pending.retain(|declaration| declaration.id != id);

            if record.last.as_ref().is_some_and(|last| last.id == id) {
                record.last = None;
            }

            let forgotten = self.forget_one(id).is_ok();
            if !forgotten {
                record.forgotten.push(id.to_string());
            }

            self.keep(ctx, &record)?;

            Ok(BackupDeleteResult { deleted: removed > 0 || forgotten })
        })
    }
}
