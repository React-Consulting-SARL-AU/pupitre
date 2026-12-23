use std::sync::Arc;

use contract::{ErrorCode, License};
use modtest::FakeSys;
use modules::Registry;
use time::Duration;

use super::*;

mod agents;
mod attach;
mod backup;
mod bare;
mod completions;
mod cpu;
mod detached;
mod detect;
mod environment;
mod files;
mod follow_cut;
mod git;
mod holders;
mod links;
mod login;
mod monorepo;
mod processes;
mod projects;
mod redact;
mod resume;
mod routes;
mod secret;
mod service;
mod spans;
mod state;
mod system;
mod transcripts;

const CONF: &str = "# name|dir|repo|pkgmgr|host|port|sub|cmd|install
web|web|https://github.com/me/web|bun|127.0.0.1|3000|web|bun run dev --port 3000
shots|.|-|service|127.0.0.1|8099|shots|-|-
";

fn machine(fake: &FakeSys) {
    let mut state = fake.lock();

    state.files.insert("/etc/hostname".into(), b"pupitre-staging\n".to_vec());
    state.files.insert("/etc/os-release".into(), b"ID=ubuntu\nVERSION_ID=\"24.04\"\n".to_vec());
    state.files.insert(
        "/proc/meminfo".into(),
        b"MemTotal: 8127744 kB\nMemAvailable: 6291456 kB\nSwapTotal: 2097152 kB\nSwapFree: 2097152 kB\n".to_vec(),
    );
    state.files.insert("/proc/loadavg".into(), b"0.12 0.34 0.56 1/512 900\n".to_vec());
    state.files.insert("/proc/uptime".into(), b"98765.43 700000.00\n".to_vec());
    state.replies.insert(
        "df -P -B1 /".into(),
        "Filesystem 1B-blocks Used Available Capacity Mounted\n/dev/sda1 85899345920 21474836480 64424509440 25% /\n".into(),
    );
    state.replies.insert("uname -m".into(), "aarch64\n".into());
}

fn quick() -> Sleep {
    Arc::new(|_| {})
}

fn new_reader(fake: &FakeSys, catalog: Registry, sleep: Sleep) -> Reader {
    Reader::new(Options {
        sys: Some(Arc::new(fake.clone())),
        now: Some(modtest::clock(Duration::milliseconds(1))),
        registry: Some(Arc::new(catalog)),
        license: Some(Arc::new(|| License::Dev)),
        agent_version: "0.0.0-test".into(),
        follow: FollowOptions { interval: Duration::milliseconds(1), limit: Duration::milliseconds(50), sleep: Some(sleep) },
        ..Options::default()
    })
}

fn fixture() -> (FakeSys, Reader) {
    let fake = FakeSys::new();
    machine(&fake);

    {
        let mut state = fake.lock();
        state.files.insert(registry::DEFAULT_CONF.into(), CONF.as_bytes().to_vec());
        state.dirs.insert("/home/dev/projects/web".into());
        state.serves("web/web", 3000);
    }

    let reader = new_reader(&fake, Registry::new(), quick());

    (fake, reader)
}

fn declared(name: &str, port: i64, cmd: &str) -> (registry::Project, Vec<ProcessRequest>) {
    let project = registry::Project { name: name.into(), dir: name.into(), ..registry::Project::default() };
    let processes = vec![ProcessRequest {
        id: registry::label_from(name),
        dir: registry::ROOT_DIR.into(),
        pkgmgr: "bun".into(),
        host: "127.0.0.1".into(),
        port,
        cmd: cmd.into(),
        ..ProcessRequest::default()
    }];

    (project, processes)
}

fn process_of(project: &contract::Project, id: &str) -> contract::ProjectProcess {
    let processes = project.processes.clone().unwrap_or_default();

    processes.iter().find(|process| process.id == id).cloned().unwrap_or_else(|| panic!("{id} missing from {processes:?}"))
}

fn project_of(projects: &[contract::Project], name: &str) -> contract::Project {
    projects.iter().find(|project| project.name == name).cloned().unwrap_or_else(|| panic!("{name} missing from {projects:?}"))
}

fn code<T: std::fmt::Debug>(result: Result<T>) -> ErrorCode {
    match result {
        Err(error) => error.downcast_ref::<protocol::Error>().unwrap_or_else(|| panic!("expected a protocol error, got {error}")).code,
        Ok(value) => panic!("expected a protocol error, got {value:?}"),
    }
}
