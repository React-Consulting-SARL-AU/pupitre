use std::sync::Arc;

use gocompat::json::Value;
use migrate::{Migration, Options, Paths, Runner, Target};
use sys::fake::FakeSys;

use crate::support::*;

#[test]
fn command_is_part_of_the_contract() {
    let mut server = protocol::Server::new(protocol::Options { agent_version: "test".into(), ..protocol::Options::default() });
    migrate::register_commands(&mut server, Arc::new(Runner::new(Options::new(Arc::new(new_sys())))));

    let raw = server.call("agent.migrate", &serde_json::json!({}), None).expect("agent.migrate refused");
    let answer: Value = serde_json::from_str(raw.get()).unwrap();

    contract::validate("AgentMigrateResult", &answer).expect("the answer is the contract's");
    assert_eq!(answer["state"], "current");
}

fn migrator(fake: &FakeSys, dir: &tempfile::TempDir, migrations: Vec<Migration>) -> Runner {
    Runner::new(Options {
        agent_version: "test".into(),
        migrations: Some(migrations),
        paths: Paths {
            backups: dir.path().join("backups").display().to_string(),
            install: INSTALL.into(),
            ledger: dir.path().join("migrations.json").display().to_string(),
            ..Paths::default()
        },
        ..Options::new(Arc::new(fake.clone()))
    })
}

fn touching(id: i64) -> Migration {
    Migration { slug: "touches-projects".into(), ..writing(id, Target::PROJECTS, "migrated\n") }
}

fn command(runner: &Runner, args: &[&str]) -> (i32, String, String) {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());

    let code =
        i18n::isolated(|| migrate::run_command(runner, &args, &mut stdout, &mut stderr, |out| drop(writeln!(out, "usage: pupitred"))));

    (code, String::from_utf8(stdout).unwrap(), String::from_utf8(stderr).unwrap())
}

#[test]
fn migrate_says_when_there_is_nothing_to_do() {
    let dir = tempfile::tempdir().unwrap();

    let (code, stdout, stderr) = command(&migrator(&FakeSys::new(), &dir, migrate::all()), &[]);

    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("nothing to do"), "{stdout}");
}

#[test]
fn migrate_runs_what_the_machine_owes() {
    let dir = tempfile::tempdir().unwrap();
    let fake = FakeSys::new();
    put(&fake, INSTALL, r#"{"modules":[]}"#);

    let (code, stdout, stderr) = command(&migrator(&fake, &dir, vec![touching(1)]), &[]);

    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("revision 1"), "{stdout}");
}

#[test]
fn migrate_status_fails_when_the_machine_is_behind() {
    let dir = tempfile::tempdir().unwrap();
    let fake = FakeSys::new();
    put(&fake, INSTALL, r#"{"modules":[]}"#);

    let (code, stdout, _) = command(&migrator(&fake, &dir, vec![touching(1)]), &["--status"]);

    assert_eq!(code, 1, "a status that says the machine is behind");
    assert!(stdout.contains("revision 0, expected 1"), "{stdout}");
    assert!(stdout.contains("touches-projects"), "the migration still owed: {stdout}");
}

#[test]
fn migrate_refuses_an_argument_nobody_defined() {
    let dir = tempfile::tempdir().unwrap();

    let (code, _, stderr) = command(&migrator(&FakeSys::new(), &dir, migrate::all()), &["--force"]);

    assert_eq!(code, 2, "the usage");
    assert!(stderr.contains("--force") && stderr.contains("usage:"), "{stderr}");
}
