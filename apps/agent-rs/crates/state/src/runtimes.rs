use std::collections::BTreeMap;

use contract::ErrorCode;
use i18n::t;
use runtime::mise;

use crate::{Reader, Result};

impl Reader {
    pub(crate) fn check_runtimes(&self, runtimes: &BTreeMap<String, String>) -> Result<()> {
        for (tool, version) in runtimes {
            let Some(runtime) = mise::runtime_of(tool) else {
                return Err(protocol::Error::new(ErrorCode::BadRequest, t!("state.project.runtime.unknown", tool))
                    .with_fix(t!("state.project.runtime.unknown.fix", runtime_tools().join(", ")))
                    .into());
            };

            if !runtime.held(self.ctx()).contains(version) {
                return Err(protocol::Error::new(
                    ErrorCode::BadRequest,
                    t!("state.project.runtime.missing", self.runtime_name(tool), version),
                )
                .with_fix(t!("state.project.runtime.missing.fix", version, self.runtime_name(tool)))
                .into());
            }
        }

        Ok(())
    }

    pub fn pin_runtimes(&self, name: &str) -> Result<()> {
        let project = self.project(name)?;

        self.pin(&project)
    }

    /// A repository not yet cloned gets its pins with the clone.
    pub(crate) fn pin(&self, project: &registry::Project) -> Result<()> {
        let root = project.path(&self.projects_root());
        if !sys::file::exists(self.ctx(), &root) {
            return Ok(());
        }

        mise::pin(self.ctx(), &root, &project.runtimes.clone().unwrap_or_default())?;

        Ok(())
    }

    /// mise trusts a pin by its path: a folder that moved is asked again.
    pub(crate) fn trust(&self, project: &registry::Project) -> Result<()> {
        mise::trust(self.ctx(), &project.path(&self.projects_root()))
    }

    fn runtime_name(&self, tool: &str) -> String {
        match self.module(&format!("runtime.{tool}")) {
            Some(module) => module.manifest().name,
            None => tool.to_string(),
        }
    }
}

fn runtime_tools() -> Vec<&'static str> {
    mise::runtimes().iter().map(|runtime| runtime.tool).collect()
}
