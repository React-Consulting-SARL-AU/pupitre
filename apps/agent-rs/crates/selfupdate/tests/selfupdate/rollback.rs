use std::sync::{Arc, Mutex};

use contract::{ConfigState, ErrorCode};
use migrate::{Migration, Paths, Runner, Target};
use selfupdate::{Error, Request, Upgrader};
use sys::fake::FakeSys;

use crate::support::*;

const INSTALL: &str = "/etc/pupitre/install.json";
const LEDGER: &str = "/etc/pupitre/migrations.json";
const BACKUPS: &str = "/var/lib/pupitre/config-backups";
const UNSHAPED: &str = "{\"modules\":[\"core.system\"],\"config\":{\"core.system\":{\"tz\":\"UTC\"}}}\n";
const RESHAPED: &str = "{\"modules\":[\"core.system\"],\"config\":{\"core.system\":{\"timezone\":\"UTC\"}}}\n";

fn shipped() -> Migration {
    Migration { id: 1, slug: "shipped".into(), since: String::new(), touches: vec![Target::INSTALL], apply: Arc::new(|_| Ok(())) }
}

fn coming() -> Migration {
    Migration {
        id: 2,
        slug: "rename-timezone".into(),
        since: String::new(),
        touches: vec![Target::INSTALL],
        apply: Arc::new(|ctx| Ok(ctx.write(&Target::INSTALL, RESHAPED.as_bytes())?)),
    }
}

fn runner(fake: &FakeSys, migrations: Vec<Migration>) -> Runner {
    Runner::new(migrate::Options {
        migrations: Some(migrations),
        paths: Paths { install: INSTALL.into(), ledger: LEDGER.into(), backups: BACKUPS.into(), ..Paths::default() },
        ..migrate::Options::new(Arc::new(fake.clone()))
    })
}

fn file(fake: &FakeSys, path: &str) -> String {
    String::from_utf8_lossy(&fake.lock().files[path]).into_owned()
}

/// The running binary knows revision 1; the new one, once restarted, migrates to 2 before it is greeted.
fn migrating(bench: &mut Bench) -> Arc<Runner> {
    {
        let mut state = bench.fake.lock();
        state.files.insert(INSTALL.into(), UNSHAPED.as_bytes().to_vec());
        state.files.insert(LEDGER.into(), b"{\"revision\":1,\"applied\":[]}\n".to_vec());
    }

    let running = Arc::new(runner(&bench.fake, vec![shipped()]));
    let next = runner(&bench.fake, vec![shipped(), coming()]);
    bench.options.migrator = Some(running.clone());

    let fake = bench.fake.clone();
    bench.fake.lock().observe = Some(Arc::new(move |cmd| {
        let placed = fake.lock().files.get(BINARY).is_some_and(|binary| binary == NEW_BINARY);
        if cmd.argv.join(" ") != format!("systemctl restart {UNIT}") || !placed {
            return;
        }

        let outcome = next.run().expect("the new binary did not migrate");
        assert_eq!(outcome.revision, 2, "the new binary did not migrate: {outcome:?}");
    }));

    running
}

#[test]
fn a_successful_upgrade_keeps_the_configuration_the_new_binary_migrated() {
    let mut bench = Bench::new();
    let running = migrating(&mut bench);

    bench.upgrade(NEXT_AGENT).unwrap();

    assert_eq!(running.ledger().revision, 2);
    assert_eq!(file(&bench.fake, INSTALL), RESHAPED);
}

#[test]
fn a_failed_hello_puts_the_migrated_configuration_back_with_the_binary() {
    let mut bench = Bench::new();
    let running = migrating(&mut bench);
    bench.fake.lock().replies.insert(format!("{BINARY} serve"), hello(false, "", "internal"));

    assert_eq!(code_of(bench.upgrade(NEXT_AGENT)), ErrorCode::Internal);

    assert_eq!(bench.binary(), OLD_BINARY);
    assert_eq!(running.ledger().revision, 1, "the configuration must be back at revision 1");
    assert_eq!(file(&bench.fake, INSTALL), UNSHAPED);
    assert_eq!(running.state().state, ConfigState::Current, "the previous agent must read its configuration again");
    assert_eq!(bench.restarts(), 2);
}

#[test]
fn a_failed_hello_without_a_migration_leaves_the_configuration_alone() {
    let mut bench = Bench::new();
    {
        let mut state = bench.fake.lock();
        state.files.insert(INSTALL.into(), UNSHAPED.as_bytes().to_vec());
        state.files.insert(LEDGER.into(), b"{\"revision\":1,\"applied\":[]}\n".to_vec());
        state.replies.insert(format!("{BINARY} serve"), hello(false, "", "internal"));
    }
    bench.options.migrator = Some(Arc::new(runner(&bench.fake, vec![shipped()])));

    match bench.upgrade(NEXT_AGENT) {
        Err(Error::Refused(refusal)) => {
            assert_eq!(refusal.code, ErrorCode::Internal);
            assert!(!refusal.to_string().contains("migrate"), "{refusal:?}");
        }
        other => panic!("{other:?}"),
    }

    assert_eq!(file(&bench.fake, INSTALL), UNSHAPED);
}

#[test]
fn a_second_upgrade_is_refused_while_the_first_runs() {
    let dir = tempfile::tempdir().unwrap();
    let mut bench = Bench::new();
    bench.options.upgrade_lock = dir.path().join("upgrade.lock").display().to_string();

    let second = Arc::new(Mutex::new(None));
    let seen = second.clone();
    let options = bench.options.clone();
    bench.fake.lock().observe = Some(Arc::new(move |cmd| {
        if cmd.argv.join(" ") == format!("systemctl restart {UNIT}") && seen.lock().unwrap().is_none() {
            let refused = Upgrader::new(options.clone()).upgrade(&Request { version: NEXT_AGENT.into(), ..Request::default() });
            *seen.lock().unwrap() = Some(refused);
        }
    }));

    bench.upgrade(NEXT_AGENT).unwrap();

    let second = second.lock().unwrap().take().expect("no second upgrade was tried");
    assert_eq!(code_of(second), ErrorCode::Busy);
    assert_eq!(bench.restarts(), 1);

    bench.fake.lock().observe = None;
    bench.fake.lock().files.insert(BINARY.into(), OLD_BINARY.to_vec());
    bench.upgrade(NEXT_AGENT).expect("the lock must be released once an upgrade is over");
}

#[test]
fn an_upgrade_waits_for_the_backup_or_install_under_way() {
    let dir = tempfile::tempdir().unwrap();
    let mut bench = Bench::new();
    bench.options.install_lock = dir.path().join("install.lock").display().to_string();

    let held = sys::lock::acquire(&bench.options.install_lock).unwrap().expect("the lock is free");
    let before = bench.snapshot();

    assert_eq!(code_of(bench.upgrade(NEXT_AGENT)), ErrorCode::Busy);
    bench.assert_untouched(&before);

    held.release();

    bench.upgrade(NEXT_AGENT).expect("an upgrade once the lock is free");

    let again = sys::lock::acquire(&bench.options.install_lock).unwrap();
    assert!(again.is_some(), "the upgrade must let go of the install lock");
}
