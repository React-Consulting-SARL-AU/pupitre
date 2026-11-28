use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use sys::file;

use crate::{Reader, Result};

#[derive(Serialize, Deserialize)]
struct Running {
    #[serde(default, deserialize_with = "gocompat::json::nullable")]
    windows: Vec<String>,
}

impl Reader {
    fn recorded(&self) -> Vec<String> {
        let Ok(raw) = file::read(self.ctx(), &self.options.paths.resolved().running) else {
            return Vec::new();
        };

        gocompat::json::unmarshal::<Running>(&raw).map(|record| record.windows).unwrap_or_default()
    }

    pub fn wanted(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();

        for window in self.recorded() {
            if let Some((name, _)) = registry::split_window(&window)
                && !names.iter().any(|known| known == name)
            {
                names.push(name.to_string());
            }
        }

        names
    }

    fn record(&self, windows: &BTreeSet<String>) -> Result<()> {
        let mut encoded = gocompat::json::marshal_indent(&Running { windows: windows.iter().cloned().collect() }, "", "  ");
        encoded.push(b'\n');

        Ok(file::write_atomic(self.ctx(), &self.options.paths.resolved().running, &encoded, 0o600)?)
    }

    /// The record holds what the reader wants up, whether or not tmux currently runs it.
    pub(crate) fn note(&self, window: &str, up: bool) -> Result<()> {
        let _held = self.hold()?;

        let mut windows: BTreeSet<String> = self.recorded().into_iter().collect();

        if up {
            windows.insert(window.to_string());
        } else {
            windows.remove(window);
        }

        self.record(&windows)
    }

    /// Only a boot finds the tmux session gone; a daemon restarted for an upgrade finds it alive and touches nothing.
    pub fn resume(&self) -> Vec<String> {
        let ctx = self.ctx();

        if tmux::alive(ctx, &self.options.tmux) {
            return Vec::new();
        }

        // An unreadable registry leaves the record untouched: a boot must not lose what was up.
        let file = match self.declared() {
            Ok(file) => file,
            Err(error) => {
                ctx.log(&format!("resume: {error}"));

                return Vec::new();
            }
        };

        let mut kept = BTreeSet::new();
        let mut started = Vec::new();

        for window in self.recorded() {
            let Some((name, id)) = registry::split_window(&window) else {
                continue;
            };

            let Some(project) = file.get(name) else {
                continue;
            };

            let Some(process) = project.process(id).filter(|process| !process.is_service()) else {
                continue;
            };

            kept.insert(window.clone());

            match self.start(project, process) {
                Ok(()) => started.push(window.clone()),
                Err(error) => ctx.log(&format!("resume {window}: {error}")),
            }
        }

        for project in file.projects.iter().filter(|project| project.boot) {
            for process in &project.processes {
                let window = project.window(&process.id);
                if process.is_service() || kept.contains(&window) {
                    continue;
                }

                kept.insert(window.clone());

                match self.start(project, process) {
                    Ok(()) => started.push(window),
                    Err(error) => ctx.log(&format!("resume {window}: {error}")),
                }
            }
        }

        if let Err(error) = self.record(&kept) {
            ctx.log(&format!("resume: the record could not be written: {error}"));
        }

        started
    }
}
