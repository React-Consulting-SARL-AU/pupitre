use std::sync::Arc;

use migrate::{Migration, Paths, Runner, Target};
use sys::fake::FakeSys;

use super::Captured;
use crate::cli_migrate::run_migrate;

struct Migrator {
    runner: Runner,
    _dir: tempfile::TempDir,
}

fn migrator(machine: &FakeSys, migrations: Vec<Migration>) -> Migrator {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name).to_string_lossy().into_owned();

    let runner = Runner::new(migrate::Options {
        agent_version: "test".to_string(),
        migrations: Some(migrations),
        paths: Paths {
            backups: path("backups"),
            install: "/etc/pupitre/install.json".to_string(),
            ledger: path("migrations.json"),
            ..Paths::default()
        },
        ..migrate::Options::new(Arc::new(machine.clone()))
    });

    Migrator { runner, _dir: dir }
}

fn touching(id: i64) -> Migration {
    Migration {
        id,
        slug: "touches-projects".to_string(),
        since: String::new(),
        touches: vec![Target::PROJECTS],
        apply: Arc::new(|ctx| Ok(ctx.write(&Target::PROJECTS, b"migrated\n")?)),
    }
}

fn installed() -> FakeSys {
    let machine = FakeSys::new();
    machine.lock().files.insert("/etc/pupitre/install.json".to_string(), br#"{"modules":[]}"#.to_vec());

    machine
}

fn run(migrator: &Migrator, args: &[&str]) -> (i32, String, String) {
    let (mut stdout, mut stderr) = (Captured::default(), Captured::default());
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();

    let code = run_migrate(&migrator.runner, &args, &mut stdout, &mut stderr);

    (code, stdout.text(), stderr.text())
}

#[test]
fn migrate_says_when_there_is_nothing_to_do() {
    let (code, stdout, stderr) = run(&migrator(&FakeSys::new(), vec![]), &[]);

    assert_eq!(code, 0, "stderr = {stderr}");
    assert!(stdout.contains("nothing to do"), "stdout = {stdout}");
}

#[test]
fn migrate_runs_what_the_machine_owes() {
    let (code, stdout, stderr) = run(&migrator(&installed(), vec![touching(1)]), &[]);

    assert_eq!(code, 0, "stderr = {stderr}");
    assert!(stdout.contains("revision 1"), "stdout = {stdout}");
}

#[test]
fn migrate_status_fails_when_the_machine_is_behind() {
    let (code, stdout, _) = run(&migrator(&installed(), vec![touching(1)]), &["--status"]);

    assert_eq!(code, 1, "a status that says the machine is behind");
    assert!(stdout.contains("revision 0, expected 1"), "stdout = {stdout}");
    assert!(stdout.contains("touches-projects"), "the migration still owed: {stdout}");
}

#[test]
fn migrate_refuses_an_argument_nobody_defined() {
    let (code, _, stderr) = run(&migrator(&FakeSys::new(), vec![]), &["--force"]);

    assert_eq!(code, 2, "the usage");
    assert!(stderr.contains("--force"), "stderr = {stderr}");
}
