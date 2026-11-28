use std::io::Cursor;

use modtest::{FakeSys, Options, new_context, secrets};
use modules::Context;

use super::backup::{databases, dump_to, restore_from};
use super::manifest::manifest;
use super::module::TOOLS_CONFIG_PATH;
use crate::stream::Captured;

const APP_PASSWORD: &str = "s3cret-de-test-app";

fn context(fake: &FakeSys) -> Context {
    new_context(fake, Options { manifest: manifest(), secrets: secrets(&[("app_password", APP_PASSWORD)]), ..Options::default() })
}

fn archive() -> Box<Cursor<&'static [u8]>> {
    Box::new(Cursor::new(b"archive bytes".as_slice()))
}

#[test]
fn the_databases_are_listed_through_a_script_that_signs_in() {
    let fake = FakeSys::new();
    fake.lock().answer("mongosh", "pupitre-db admin\npupitre-db app\npupitre-db config\npupitre-db local\npupitre-script-done\n");

    assert_eq!(databases(&context(&fake)).unwrap(), ["app"]);

    let state = fake.lock();
    let call = &state.calls[0];
    assert!(
        String::from_utf8_lossy(&call.stdin).contains(APP_PASSWORD) && !call.argv.join(" ").contains(APP_PASSWORD),
        "the password goes on the standard input, never on the command line"
    );
}

#[test]
fn a_script_that_never_said_its_word_has_failed() {
    let fake = FakeSys::new();
    fake.lock().answer("mongosh", "MongoServerError: Authentication failed.\n");

    let error = databases(&context(&fake)).expect_err("the refusal").to_string();
    assert!(error.contains("Authentication failed"), "got {error}");
}

#[test]
fn a_dump_and_a_restore_read_the_password_from_the_tools_file_alone() {
    let fake = FakeSys::new();
    fake.lock().answer("mongodump", "archive bytes");
    fake.lock().answer("mongosh", "pupitre-script-done\n");
    let ctx = context(&fake);
    let out = Captured::default();

    dump_to(&ctx, "app", Box::new(out.clone())).unwrap();
    assert_eq!(out.bytes(), b"archive bytes");

    restore_from(&ctx, "app", 13, archive()).unwrap();

    let state = fake.lock();
    assert_eq!(state.fed_to("mongorestore").unwrap_or_default(), b"archive bytes");
    assert!(state.commands().join("\n").contains("--nsInclude=app.*"), "commands = {:?}", state.commands());
    assert!(!state.files.contains_key(TOOLS_CONFIG_PATH), "the credentials file lives for one command");

    for line in state.commands() {
        assert!(!line.contains(APP_PASSWORD), "password on a command line: {line}");
    }
}

#[test]
fn a_database_the_disk_cannot_hold_again_is_never_dropped() {
    let fake = FakeSys::new();
    fake.lock().answer("mongosh", "pupitre-bytes 1073741824\npupitre-script-done\n");
    fake.lock().answer(
        "df -P -B1 /var/lib/mongodb",
        "Filesystem 1-blocks Used Available Capacity Mounted on\n/dev/sda1 42949672960 0 1073741824 97% /\n",
    );

    let error = restore_from(&context(&fake), "app", 3 << 30, archive()).expect_err("refused").to_string();
    assert!(error.contains("/var/lib/mongodb"), "err = {error}");

    for call in &fake.lock().calls {
        assert!(
            !String::from_utf8_lossy(&call.stdin).contains("dropDatabase") && !call.argv.join(" ").contains("mongorestore"),
            "a restore that cannot fit leaves the database as it is"
        );
    }
}
