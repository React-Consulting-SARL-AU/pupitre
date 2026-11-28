use registry::ENVIRONMENT_FILE;
use sys::user;

use crate::{Reader, Result};

impl Reader {
    pub(crate) fn process_environment(&self, project: &registry::Project, process: &registry::Process) -> Vec<String> {
        registry::list(&project.process_environment(&self.projects_root(), &self.domain(), process))
    }

    /// dev cannot read the registry, so what each folder receives is written where its shell reads it; unchanged, nothing is written.
    fn sync_environment(&self, reg: &registry::File) -> Result<()> {
        if reg.problem().is_some() {
            return Ok(());
        }

        let mut encoded = gocompat::json::marshal_indent(&reg.environment_document(), "", "  ");
        encoded.push(b'\n');

        let sys = self.ctx().sys();
        let owner = &self.options.tmux.user;
        let home = user::home(owner);

        if sys.read_file_in(&home, ENVIRONMENT_FILE).is_ok_and(|current| current == encoded) {
            return Ok(());
        }

        sys.mkdir_in(&home, &sys::path::dir(ENVIRONMENT_FILE), owner)?;

        Ok(sys.write_file_in(&home, ENVIRONMENT_FILE, owner, &encoded)?)
    }

    /// A read heals what no write of the registry announced: a domain moved by the exposure, a binary just upgraded.
    pub(crate) fn heal_environment(&self, reg: &registry::File) {
        if let Err(error) = self.sync_environment(reg) {
            let ctx = self.ctx();
            let _ = ctx.once(&format!("environment: {error}"), &mut || {
                ctx.log(&format!("{ENVIRONMENT_FILE}: not written: {error}"));

                Ok(())
            });
        }
    }
}
