use std::io::Write;
use std::sync::Arc;

use contract::{ConfigState, ErrorCode};
use gocompat::json::Value;
use migrate::{Error, Migration, Options, Paths, Runner, Target};
use sys::fake::FakeSys;
use sys::{Command, Entry, Node, Output, Sys};
use time::{Duration, OffsetDateTime};

use crate::support::*;

#[test]
fn a_machine_never_configured_is_born_at_the_current_revision() {
    let fake = new_sys();

    let outcome = runner(&fake, vec![writing(1, Target::PROJECTS, "touched\n")]).run().unwrap();

    assert_eq!((outcome.state, outcome.revision), (ConfigState::Current, 1));
    assert!(outcome.applied.is_empty(), "nothing runs on a machine that has no configuration");
    assert_eq!(file(&fake, PROJECTS), None);

    let ledger = ledger_of(&fake);
    assert_eq!((ledger.revision, ledger.applied.len()), (1, 0));
}

#[test]
fn a_configured_machine_runs_every_migration_in_order() {
    let fake = new_sys();
    configured(&fake);

    let outcome = runner(&fake, vec![writing(2, Target::PROJECTS, "second\n"), writing(1, Target::PROJECTS, "first\n")]).run().unwrap();

    assert_eq!((outcome.state, outcome.revision), (ConfigState::Current, 2));
    assert_eq!(file(&fake, PROJECTS).as_deref(), Some("second\n"), "the second migration runs last");

    let ledger = ledger_of(&fake);
    assert_eq!(ledger.applied.iter().map(|applied| applied.id).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(ledger.agent_version, "0.4.0", "the ledger names the agent that migrated");
}

#[test]
fn a_machine_already_there_does_nothing() {
    let fake = new_sys();
    configured(&fake);
    put(&fake, LEDGER, r#"{"revision":1,"applied":[]}"#);

    let outcome = runner(&fake, vec![writing(1, Target::PROJECTS, "first\n")]).run().unwrap();

    assert_eq!(outcome.state, ConfigState::Current);
    assert!(outcome.applied.is_empty());
    assert_eq!(file(&fake, PROJECTS), None, "a migration already applied ran again");
}

#[test]
fn a_machine_configured_by_a_newer_agent_is_said_to_be_ahead() {
    let fake = new_sys();
    configured(&fake);
    put(&fake, LEDGER, r#"{"revision":7,"applied":[]}"#);

    let outcome = runner(&fake, vec![writing(1, Target::PROJECTS, "first\n")]).run().unwrap();

    assert_eq!((outcome.state, outcome.revision, outcome.expected), (ConfigState::Ahead, 7, 1));
    assert_eq!(file(&fake, PROJECTS), None, "an older agent touched a configuration it does not read");
}

#[test]
fn a_refusal_puts_the_whole_batch_back() {
    let fake = new_sys();
    configured(&fake);
    put(&fake, PROJECTS, "as it was\n");

    let outcome = runner(&fake, vec![writing(1, Target::PROJECTS, "first\n"), refusing(2, Target::PROJECTS)]).run().unwrap();

    assert_eq!((outcome.state, outcome.revision), (ConfigState::Failed, 0));
    assert_eq!(outcome.failure.as_ref().map(|failure| failure.id), Some(2));
    assert!(outcome.restored && !outcome.backup.is_empty(), "{outcome:?}");
    assert_eq!(file(&fake, PROJECTS).as_deref(), Some("as it was\n"));
    assert_eq!(file(&fake, LEDGER), None, "the ledger kept a revision the files no longer hold");
    assert_eq!(outcome.pending, [1, 2]);
}

#[test]
fn a_panic_in_a_migration_is_a_refusal_that_puts_the_batch_back() {
    let fake = new_sys();
    configured(&fake);
    put(&fake, PROJECTS, "as it was\n");

    let panicking = Migration {
        id: 2,
        slug: "panics".into(),
        since: String::new(),
        touches: vec![Target::PROJECTS],
        apply: Arc::new(|_| {
            let rows: Vec<String> = Vec::new();

            Err(rows[3].clone().into())
        }),
    };

    let outcome = runner(&fake, vec![writing(1, Target::PROJECTS, "first\n"), panicking]).run().unwrap();
    let failure = outcome.failure.clone().unwrap();

    assert_eq!((outcome.state, failure.id), (ConfigState::Failed, 2));
    assert!(failure.message.starts_with("migration 2 panicked: ") && failure.message.contains("index out of bounds"), "{failure:?}");
    assert!(outcome.restored);
    assert_eq!(file(&fake, PROJECTS).as_deref(), Some("as it was\n"));
    assert_eq!(file(&fake, LEDGER), None);
}

#[test]
fn a_refusal_removes_a_file_the_batch_had_created() {
    let fake = new_sys();
    configured(&fake);

    runner(&fake, vec![writing(1, Target::PROJECTS, "created\n"), refusing(2, Target::PROJECTS)]).run().unwrap();

    assert_eq!(file(&fake, PROJECTS), None, "a file the batch created outlived the batch");
}

fn up_to(revision: i64) -> Vec<Migration> {
    (1..=revision).map(|id| writing(id, Target::PROJECTS, "revision\n")).collect()
}

#[test]
fn the_machine_keeps_only_the_last_backups() {
    let fake = new_sys();
    configured(&fake);

    for revision in 1..=4 {
        let now = fake.lock().now;
        fake.lock().now = now + Duration::hours(1);

        keeping(&fake, 2, up_to(revision)).run().unwrap();
    }

    let kept = Runner::new(Options {
        keep: 2,
        paths: Paths { backups: BACKUPS.into(), install: INSTALL.into(), ledger: LEDGER.into(), ..Paths::default() },
        ..Options::new(Arc::new(fake.clone()))
    })
    .backups();

    assert_eq!(kept.len(), 2, "the last two");
    assert!(kept[0].from > kept[1].from, "newest first: {kept:?}");
}

#[test]
fn restore_puts_the_files_back_and_rewinds_the_ledger() {
    let fake = new_sys();
    configured(&fake);
    put(&fake, PROJECTS, "as it was\n");

    let outcome = runner(&fake, vec![writing(1, Target::PROJECTS, "migrated\n")]).run().unwrap();
    let back = runner(&fake, vec![writing(1, Target::PROJECTS, "migrated\n")]).restore(&outcome.backup).unwrap();

    assert_eq!(file(&fake, PROJECTS).as_deref(), Some("as it was\n"));
    assert_eq!((back.revision, back.state), (0, ConfigState::Pending));
}

#[test]
fn an_unknown_backup_is_refused_by_name() {
    let fake = new_sys();

    let refused = runner(&fake, migrate::all()).restore("20260101T000000Z-r0");

    assert!(
        matches!(refused, Err(Error::Refused(refusal)) if refusal.code == ErrorCode::BadRequest && refusal.message.contains("20260101T000000Z-r0"))
    );
}

#[test]
fn an_unreadable_ledger_is_refused_and_nothing_replayed() {
    let fake = new_sys();
    configured(&fake);
    put(&fake, LEDGER, "{not json");

    let migrator = runner(&fake, vec![writing(1, Target::PROJECTS, "first\n")]);

    match migrator.run() {
        Err(Error::Refused(refusal)) => {
            assert_eq!(refusal.code, ErrorCode::MigrationRequired);
            assert!(refusal.fix.contains(LEDGER), "the refusal says how to put the ledger back: {refusal:?}");
            assert!(refusal.message.contains("invalid character 'n' looking for beginning of object key string"), "{refusal:?}");
        }
        other => panic!("got {other:?}"),
    }

    assert_eq!(file(&fake, PROJECTS), None);
    assert_eq!(file(&fake, LEDGER).as_deref(), Some("{not json"), "the ledger is left as it is");
    assert_eq!(migrator.state().state, ConfigState::Failed, "every command that reads the configuration waits");
}

#[test]
fn a_missing_ledger_still_replays_everything() {
    let fake = new_sys();
    configured(&fake);

    let outcome = runner(&fake, vec![writing(1, Target::PROJECTS, "first\n")]).run().unwrap();

    assert_eq!((outcome.state, outcome.applied.len()), (ConfigState::Current, 1));
}

/// A FakeSys whose one path fails to read with EIO.
struct Unreadable {
    fake: FakeSys,
    path: &'static str,
}

impl Sys for Unreadable {
    fn run(&self, cmd: Command) -> sys::Result<Output> {
        self.fake.run(cmd)
    }

    fn stream(&self, cmd: Command, emit: &mut dyn FnMut(&str)) -> sys::Result<()> {
        self.fake.stream(cmd, emit)
    }

    fn read_file(&self, path: &str) -> sys::Result<Vec<u8>> {
        if path == self.path {
            return Err(sys::Error::io("open", path, std::io::Error::from_raw_os_error(libc::EIO)));
        }

        self.fake.read_file(path)
    }

    fn read_file_in(&self, root: &str, rel: &str) -> sys::Result<Vec<u8>> {
        self.fake.read_file_in(root, rel)
    }

    fn list_in(&self, root: &str, rel: &str) -> sys::Result<Vec<Node>> {
        self.fake.list_in(root, rel)
    }

    fn stat_in(&self, root: &str, rel: &str) -> sys::Result<Node> {
        self.fake.stat_in(root, rel)
    }

    fn write_file_in(&self, root: &str, rel: &str, owner: &str, data: &[u8]) -> sys::Result<()> {
        self.fake.write_file_in(root, rel, owner, data)
    }

    fn mkdir_in(&self, root: &str, rel: &str, owner: &str) -> sys::Result<()> {
        self.fake.mkdir_in(root, rel, owner)
    }

    fn rename_in(&self, root: &str, from: &str, to: &str) -> sys::Result<()> {
        self.fake.rename_in(root, from, to)
    }

    fn remove_in(&self, root: &str, rel: &str, recursive: bool) -> sys::Result<()> {
        self.fake.remove_in(root, rel, recursive)
    }

    fn create_in(&self, root: &str, rel: &str, owner: &str) -> sys::Result<Box<dyn Write + Send>> {
        self.fake.create_in(root, rel, owner)
    }

    fn read_dir(&self, path: &str) -> sys::Result<Vec<Entry>> {
        self.fake.read_dir(path)
    }

    fn write_file(&self, path: &str, data: &[u8], mode: u32) -> sys::Result<()> {
        self.fake.write_file(path, data, mode)
    }

    fn append_file(&self, path: &str, data: &[u8], owner: &str) -> sys::Result<()> {
        self.fake.append_file(path, data, owner)
    }

    fn stat(&self, path: &str) -> sys::Result<(i64, OffsetDateTime)> {
        self.fake.stat(path)
    }

    fn remove(&self, path: &str) -> sys::Result<()> {
        self.fake.remove(path)
    }

    fn exists(&self, path: &str) -> sys::Result<bool> {
        self.fake.exists(path)
    }

    fn chown(&self, path: &str, user: &str, group: &str) -> sys::Result<()> {
        self.fake.chown(path, user, group)
    }

    fn owner(&self, path: &str) -> sys::Result<String> {
        self.fake.owner(path)
    }

    fn mkdir_all(&self, path: &str, mode: u32) -> sys::Result<()> {
        self.fake.mkdir_all(path, mode)
    }

    fn signal(&self, pid: i32, owner: &str, signal: i32) -> sys::Result<()> {
        self.fake.signal(pid, owner, signal)
    }
}

#[test]
fn a_file_that_fails_to_read_is_never_backed_up_as_absent() {
    let fake = new_sys();
    configured(&fake);
    put(&fake, PROJECTS, "held\n");

    let migrator = Runner::new(Options {
        sys: Arc::new(Unreadable { fake: fake.clone(), path: PROJECTS }),
        ..options(&fake, vec![writing(1, Target::PROJECTS, "first\n")])
    });

    assert!(migrator.run().is_err(), "a batch whose backup could not read a file must not run");
    assert_eq!(file(&fake, PROJECTS).as_deref(), Some("held\n"), "a restore of that backup would have removed it");
}

#[test]
fn state_reads_without_writing() {
    let fake = new_sys();
    configured(&fake);

    let state = runner(&fake, vec![writing(1, Target::PROJECTS, "first\n")]).state();

    assert_eq!((state.state, state.expected), (ConfigState::Pending, 1));
    assert_eq!(file(&fake, LEDGER), None, "reading the state wrote the ledger");
}

#[test]
fn a_migration_reads_and_writes_plain_json() {
    let fake = new_sys();
    put(&fake, INSTALL, r#"{"modules":["core.system"],"config":{"core.system":{"tz":"UTC"}},"unknown":42}"#);

    let renaming = Migration {
        id: 1,
        slug: "rename-tz".into(),
        since: String::new(),
        touches: vec![Target::INSTALL],
        apply: Arc::new(|ctx| {
            let Some(mut document) = ctx.json(&Target::INSTALL)? else {
                return Ok(());
            };

            if let Some(Value::Object(values)) = document.get_mut("config").and_then(|config| config.get_mut("core.system")) {
                let tz = values.remove("tz").unwrap_or(Value::Null);
                values.insert("timezone".into(), tz);
            }

            ctx.set_json(&Target::INSTALL, &document)
        }),
    };

    runner(&fake, vec![renaming]).run().unwrap();

    let document: Value = serde_json::from_str(&file(&fake, INSTALL).unwrap()).unwrap();
    assert_eq!(document["config"]["core.system"]["timezone"], "UTC");
    assert!(!document["unknown"].is_null(), "a field the agent no longer names was dropped on the way through");
}

#[test]
fn the_process_that_saw_a_refusal_keeps_saying_so() {
    let fake = new_sys();
    configured(&fake);

    let running = runner(&fake, vec![refusing(1, Target::PROJECTS)]);
    running.run().unwrap();

    assert_eq!(running.state().state, ConfigState::Failed, "failed rather than merely behind");
    assert_eq!(runner(&fake, vec![refusing(1, Target::PROJECTS)]).state().state, ConfigState::Pending, "a process that has not tried");
}
