use contract::Completions;
use i18n::t;
use sys::Entry;

use crate::{Reader, Result, bad};

/// The app shows ten candidates at a time; past this a list stops helping.
const PATH_LIMIT: usize = 200;

impl Reader {
    pub fn completions(&self, wanted: &str) -> Result<Completions> {
        let root = self.projects_root();
        let folder = under(wanted)?;

        Ok(Completions {
            command: devcli::COMMAND.to_string(),
            sub: Some(devcli::grammar()),
            projects: Some(self.names()),
            paths: Some(self.entries(&root, &folder)),
            root,
            path: folder,
        })
    }

    fn names(&self) -> Vec<String> {
        self.registry().projects.into_iter().map(|project| project.name).collect()
    }

    /// A missing folder answers an empty list: a completion never turns a keystroke into an error.
    fn entries(&self, root: &str, folder: &str) -> Vec<String> {
        let dir = if folder.is_empty() { root.to_string() } else { format!("{root}/{folder}") };

        let Ok(mut listed) = sys::file::list(self.ctx(), &dir) else {
            return Vec::new();
        };

        listed.sort_by(|a, b| a.name.cmp(&b.name));

        listed.iter().take(PATH_LIMIT).map(name).collect()
    }
}

fn name(entry: &Entry) -> String {
    if entry.dir {
        return format!("{}/", entry.name);
    }

    entry.name.clone()
}

/// Only the projects root may be listed: a completion is not a file browser.
fn under(wanted: &str) -> Result<String> {
    if wanted.contains(['\0', '\n', '\r']) {
        return Err(bad(t!("state.path.unreadable"), t!("state.path.unreadable.fix")));
    }

    if wanted.starts_with('/') {
        return Err(bad(t!("state.path.absolute", wanted), t!("state.path.absolute.fix")));
    }

    if wanted.split('/').any(|segment| segment == "..") {
        return Err(bad(t!("state.path.outside", wanted), t!("state.path.outside.fix")));
    }

    Ok(sys::path::clean(&format!("/{wanted}")).trim_start_matches('/').to_string())
}
