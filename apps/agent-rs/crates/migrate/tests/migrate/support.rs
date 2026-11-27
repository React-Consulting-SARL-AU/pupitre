use std::sync::Arc;

use migrate::{Ledger, Migration, Options, Paths, Runner, Target};
use sys::fake::FakeSys;
use time::macros::datetime;

pub const LEDGER: &str = "/etc/pupitre/migrations.json";
pub const INSTALL: &str = "/etc/pupitre/install.json";
pub const PROJECTS: &str = "/etc/pupitre/projects.local.json";
pub const LEGACY: &str = "/etc/pupitre/projects.local.conf";
pub const ENV: &str = "/etc/pupitre/env";
pub const BACKUPS: &str = "/var/lib/pupitre/config-backups";

pub fn new_sys() -> FakeSys {
    let fake = FakeSys::new();
    fake.lock().now = datetime!(2026-09-11 10:00 UTC);

    fake
}

pub fn paths() -> Paths {
    Paths { backups: BACKUPS.into(), install: INSTALL.into(), ledger: LEDGER.into(), projects: PROJECTS.into(), ..Paths::default() }
}

pub fn options(fake: &FakeSys, migrations: Vec<Migration>) -> Options {
    let clock = fake.clone();

    Options {
        agent_version: "0.4.0".into(),
        now: Some(Arc::new(move || clock.lock().now)),
        paths: paths(),
        migrations: Some(migrations),
        ..Options::new(Arc::new(fake.clone()))
    }
}

pub fn runner(fake: &FakeSys, migrations: Vec<Migration>) -> Runner {
    Runner::new(options(fake, migrations))
}

pub fn keeping(fake: &FakeSys, keep: usize, migrations: Vec<Migration>) -> Runner {
    Runner::new(Options { keep, ..options(fake, migrations) })
}

pub fn writing(id: i64, target: Target, content: &'static str) -> Migration {
    let written = target.clone();

    Migration {
        id,
        slug: format!("writes-{target}"),
        since: String::new(),
        touches: vec![target],
        apply: Arc::new(move |ctx| Ok(ctx.write(&written, content.as_bytes())?)),
    }
}

pub fn refusing(id: i64, target: Target) -> Migration {
    Migration {
        id,
        slug: "refuses".into(),
        since: String::new(),
        touches: vec![target],
        apply: Arc::new(|_| Err("the shape is not the one expected".into())),
    }
}

pub fn only(id: i64) -> Migration {
    migrate::all().into_iter().find(|migration| migration.id == id).unwrap_or_else(|| panic!("no migration {id}"))
}

pub fn put(fake: &FakeSys, path: &str, content: &str) {
    fake.lock().files.insert(path.to_string(), content.as_bytes().to_vec());
}

pub fn file(fake: &FakeSys, path: &str) -> Option<String> {
    fake.lock().files.get(path).map(|raw| String::from_utf8_lossy(raw).into_owned())
}

pub fn configured(fake: &FakeSys) {
    put(fake, INSTALL, "{\"modules\":[\"core.system\"],\"config\":{}}\n");
}

pub fn ledger_of(fake: &FakeSys) -> Ledger {
    let raw = file(fake, LEDGER).expect("no ledger was written");

    serde_json::from_str(&raw).expect("ledger unreadable")
}
