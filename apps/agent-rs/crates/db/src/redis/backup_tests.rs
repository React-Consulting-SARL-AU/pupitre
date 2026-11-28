use std::io::{self, Cursor, Read};
use std::sync::Arc;

use modtest::{FakeSys, Options, UnitState, new_context, secrets};
use modules::Context;
use serde_json::{Value, json};
use sys::Command;

use super::backup::{INCOMING_SUFFIX, restore_snapshot, snapshot};
use super::manifest::manifest;
use super::module::{DROP_IN, UNIT};
use crate::stream::Captured;

const PASSWORD: &str = "s3cret-de-test";
const SNAPSHOT: &str = "/data/redis/snapshot.rdb";
const APPEND_ONLY: &str = "/data/redis/appendonly.aof";

fn context(fake: &FakeSys, values: Value) -> Context {
    new_context(
        fake,
        Options {
            manifest: manifest(),
            values: modtest::values(values),
            secrets: secrets(&[("password", PASSWORD)]),
            ..Options::default()
        },
    )
}

fn snapshotting(fake: &FakeSys) {
    let mut state = fake.lock();
    state.answer("CONFIG GET dir", "dir\n/data/redis\n");
    state.answer("CONFIG GET dbfilename", "dbfilename\nsnapshot.rdb\n");
    state.answer("LASTSAVE", "100\n");
    state.answer("BGSAVE", "Background saving scheduled\n");
    state.answer(
        "INFO persistence",
        "rdb_bgsave_in_progress:1\nrdb_last_bgsave_status:ok\naof_enabled:1\naof_rewrite_in_progress:0\naof_rewrite_scheduled:0\n",
    );
    state.answer("cat /data/redis/snapshot.rdb", "REDIS0011");

    let saved = fake.clone();
    state.observe = Some(Arc::new(move |cmd: &Command| {
        if cmd.argv.join(" ").contains("BGSAVE") {
            saved.lock().answer("LASTSAVE", "101\n");
        }
    }));
}

fn with_data(fake: &FakeSys) {
    let mut state = fake.lock();
    state.units.insert(UNIT.into(), UnitState::Active);
    state.dirs.insert("/data/redis".into());
    state.files.insert(SNAPSHOT.into(), b"REDIS-OLD".to_vec());
    state.files.insert(APPEND_ONLY.into(), b"SET key old".to_vec());
}

fn file(fake: &FakeSys, path: &str) -> String {
    fake.lock().files.get(path).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
}

fn restarts(fake: &FakeSys) -> usize {
    fake.lock().restarts.get(UNIT).copied().unwrap_or_default()
}

#[test]
fn a_snapshot_is_waited_for_then_streamed() {
    let fake = FakeSys::new();
    snapshotting(&fake);
    let out = Captured::default();

    snapshot(&context(&fake, Value::Null), Box::new(out.clone())).unwrap();

    assert_eq!(out.text(), "REDIS0011");

    for call in &fake.lock().calls {
        assert!(!call.argv.join(" ").contains(PASSWORD), "the password rides on REDISCLI_AUTH, never on a command line");
    }
}

#[test]
fn a_restore_on_an_append_only_server_loads_the_snapshot_then_persists_it_live() {
    let fake = FakeSys::new();
    snapshotting(&fake);
    with_data(&fake);

    restore_snapshot(&context(&fake, json!({"persistence": true})), Box::new(Cursor::new(b"REDIS0011".as_slice()))).unwrap();

    assert_eq!(file(&fake, SNAPSHOT), "REDIS0011");
    assert_eq!(fake.lock().owners.get(SNAPSHOT).map(String::as_str), Some("redis:redis"), "the snapshot belongs to the server");
    assert!(!fake.lock().files.contains_key(APPEND_ONLY), "the append-only file of before would load in place of the snapshot");
    assert!(!fake.lock().files.contains_key(&format!("{SNAPSHOT}{INCOMING_SUFFIX}")), "the snapshot is renamed into place, not copied");

    let live = fake.lock().calls.iter().any(|call| String::from_utf8_lossy(&call.stdin).contains("CONFIG SET appendonly yes"));
    assert!(live && file(&fake, DROP_IN).contains("appendonly yes"), "the append-only file is turned back on live and in the drop-in");
    assert_eq!(restarts(&fake), 1);
}

struct BrokenStream {
    sent: bool,
}

impl Read for BrokenStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.sent {
            return Err(io::Error::other("the part stopped halfway"));
        }

        self.sent = true;
        buffer[..7].copy_from_slice(b"REDIS00");

        Ok(7)
    }
}

#[test]
fn a_restore_that_breaks_leaves_the_data_of_before_and_the_server_running() {
    let fake = FakeSys::new();
    snapshotting(&fake);
    with_data(&fake);

    let error = restore_snapshot(&context(&fake, json!({"persistence": true})), Box::new(BrokenStream { sent: false }))
        .expect_err("broken")
        .to_string();
    assert!(error.contains("halfway"), "err = {error}");

    assert!(
        file(&fake, SNAPSHOT) == "REDIS-OLD" && file(&fake, APPEND_ONLY) == "SET key old",
        "a broken restore must leave the server's own files as they were"
    );
    assert!(!fake.lock().files.contains_key(&format!("{SNAPSHOT}{INCOMING_SUFFIX}")), "the half-written snapshot is taken away");
    assert!(
        restarts(&fake) == 1 && fake.lock().units.get(UNIT) == Some(&UnitState::Active),
        "the server stopped for the restore is started again"
    );
}
