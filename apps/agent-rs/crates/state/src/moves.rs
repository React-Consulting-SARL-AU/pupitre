use contract::ErrorCode;
use i18n::t;
use registry::{Project, same_dir};
use sys::file;

use crate::{Reader, Result};

impl Reader {
    /// Judged before anything stops: a refusal leaves the project running where it was.
    pub(crate) fn room_for_move(&self, from: &Project, to: &Project) -> Result<()> {
        let projects = self.projects_root();
        let source = from.path(&projects);
        let target = to.path(&projects);

        if !file::exists(self.ctx(), &source) {
            self.room_for_clone(to)?;

            return self.room_for_folders(to);
        }

        if let Some(repository) = self.enclosing_repository(&from.dir) {
            return Err(protocol::Error::new(ErrorCode::BadRequest, t!("state.project.move.part", &from.name, repository))
                .with_fix(t!("state.project.move.part.fix"))
                .into());
        }

        if let Some(repository) = self.enclosing_repository(&to.dir) {
            return Err(protocol::Error::new(ErrorCode::BadRequest, t!("state.project.move.repository", &to.dir, repository))
                .with_fix(t!("state.project.move.repository.fix"))
                .into());
        }

        let free = !file::exists(self.ctx(), &target) || file::list(self.ctx(), &target).is_ok_and(|entries| entries.is_empty());
        if !free {
            return Err(protocol::Error::new(ErrorCode::BadRequest, t!("state.project.dir.busy", &to.name, &target))
                .with_fix(t!("state.project.move.taken.fix"))
                .into());
        }

        Ok(())
    }

    /// The nearest folder above that is a clone of its own: git would lose what leaves it, and ignore what enters it.
    fn enclosing_repository(&self, dir: &str) -> Option<String> {
        let projects = self.projects_root();
        let mut parent = dir.trim_end_matches('/');

        while let Some((above, _)) = parent.rsplit_once('/') {
            let folder = format!("{projects}/{above}");
            if self.ctx().sys().exists(&format!("{folder}/.git")).unwrap_or(false) {
                return Some(folder);
            }

            parent = above;
        }

        None
    }

    /// Nothing to carry when the folder is not there: never cloned, or already moved by hand.
    pub(crate) fn carry(&self, from: &Project, to: &Project) -> Result<bool> {
        let ctx = self.ctx();
        let projects = self.projects_root();

        if same_dir(&from.dir, &to.dir) || !file::exists(ctx, &from.path(&projects)) {
            return Ok(false);
        }

        let failed = |error: sys::Error| -> modules::Error {
            protocol::Error::new(ErrorCode::Internal, t!("state.project.move.failed", &from.name, &to.dir, error.to_string()))
                .with_fix(t!("state.project.move.failed.fix", &from.dir))
                .into()
        };

        if let Some((parent, _)) = to.dir.rsplit_once('/') {
            ctx.sys().mkdir_in(&projects, parent, &self.options.tmux.user).map_err(failed)?;
        }

        ctx.sys().rename_in(&projects, &from.dir, &to.dir).map_err(failed)?;

        Ok(true)
    }

    pub(crate) fn carry_back(&self, from: &Project, to: &Project) {
        if let Err(error) = self.ctx().sys().rename_in(&self.projects_root(), &to.dir, &from.dir) {
            self.ctx().log(&format!("{}: {error}", from.name));
        }
    }

    /// The windows that ran, so they start again on the new folder, or on the old one when the move is given up.
    pub(crate) fn halt(&self, project: &Project) -> Result<Vec<String>> {
        let mut halted = Vec::new();

        for process in project.processes.iter().filter(|process| !process.is_service()) {
            let window = project.window(&process.id);

            if !tmux::open(self.ctx(), &self.options.tmux, &window) {
                continue;
            }

            let ran = tmux::running(self.ctx(), &self.options.tmux, &window);

            if let Err(error) = self.stop(project, process) {
                self.wake(project, &halted);

                return Err(error);
            }

            if ran {
                halted.push(process.id.clone());
            }
        }

        Ok(halted)
    }

    pub(crate) fn wake(&self, project: &Project, halted: &[String]) {
        for process in project.processes.iter().filter(|process| halted.contains(&process.id)) {
            if let Err(error) = self.start(project, process) {
                self.ctx().log(&error.to_string());
            }
        }
    }
}
