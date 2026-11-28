use std::sync::Arc;

use contract::BackupBeat;
use modules::Engine;
use selfupdate::VERSION;

use crate::Cli;

/// The daemon's view of the backup service: a turn that never holds its loop, and the heartbeat's block.
pub(crate) struct Backups(pub(crate) backup::Service);

impl daemon::Backups for Backups {
    fn turn(&self) {
        self.0.turn();
    }

    fn beat(&self) -> Option<BackupBeat> {
        self.0.beat()
    }
}

impl Cli {
    pub(crate) fn new_backups(&self, engine: &Arc<Engine>, reader: Arc<state::Reader>) -> backup::Service {
        let projects = self.state_options().paths.resolved();
        let ledger = self.path_from_env("PUPITRE_LEDGER_PATH", migrate::DEFAULT_LEDGER);

        let template = self.migrate_options(engine);
        let (sys, paths, logf) = (template.sys, template.paths, template.logf);

        let (machine, token_path, base_url) = (engine.sys.clone(), self.token_path(), self.env("PUPITRE_PLATFORM_URL"));

        backup::Service::new(backup::Options {
            engine: engine.clone(),
            reader,
            migrate: Arc::new(move || migrate::Options {
                agent_version: VERSION.to_string(),
                paths: paths.clone(),
                logf: logf.clone(),
                ..migrate::Options::new(sys.clone())
            }),
            platform: Arc::new(move || {
                let client = platform::Client { base_url: base_url.clone(), version: VERSION.to_string(), ..platform::Client::default() };

                platform::stored(machine.as_ref(), client, &token_path, "")
            }),
            agent_version: VERSION.to_string(),
            paths: backup::Paths {
                state: self.path_from_env("PUPITRE_BACKUP_STATE_PATH", backup::record::DEFAULT_STATE_PATH),
                marker: self.path_from_env("PUPITRE_RESTORE_MARKER_PATH", backup::record::DEFAULT_MARKER_PATH),
                staging: self.path_from_env("PUPITRE_RESTORE_STAGING_PATH", backup::record::DEFAULT_STAGING_PATH),
                server_id: self.server_id_path(),
                home: self.path_from_env("PUPITRE_HOME", backup::DEFAULT_HOME),
                setup: backup::setup(engine.install_path(), &projects.local, &projects.conf, &ledger, sys::env::PATH, &projects.running),
            },
            owner: String::new(),
            now: None,
            zone: None,
            reach: None,
        })
    }
}
