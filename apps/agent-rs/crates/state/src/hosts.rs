use std::collections::BTreeSet;

use sys::{Context, file};

use crate::{Reader, Result};

const HOSTS_PATH: &str = "/etc/hosts";
const HOSTS_BLOCK: &str = "projects";

/// Unlike a laptop, a server does not resolve *.localhost; IPv4 only, where the port is probed and the tunnel knocks.
pub(crate) fn sync_local_names(ctx: &dyn Context, reg: &registry::File) -> sys::Result<()> {
    let current = match file::read(ctx, HOSTS_PATH) {
        Ok(current) => current,
        Err(error) if error.is_not_exist() => Vec::new(),
        Err(error) => return Err(error),
    };

    let updated = file::with_block(&current, HOSTS_BLOCK, &render_local_names(&reg.projects));
    if updated == current {
        return Ok(());
    }

    file::write_atomic(ctx, HOSTS_PATH, &updated, 0o644)
}

impl Reader {
    /// A restored registry skipped project.add, so its .localhost names are written here.
    pub fn sync_hosts(&self) -> Result<()> {
        self.rewrite(|reg| Ok(sync_local_names(self.ctx(), reg)?))
    }
}

fn render_local_names(projects: &[registry::Project]) -> Vec<u8> {
    let lines: BTreeSet<String> = projects
        .iter()
        .flat_map(registry::Project::hosts)
        .filter(|host| registry::LOCALHOST.is_match(host))
        .map(|host| format!("{} {host}", registry::LOOPBACK))
        .collect();

    if lines.is_empty() {
        return Vec::new();
    }

    (lines.into_iter().collect::<Vec<_>>().join("\n") + "\n").into_bytes()
}
