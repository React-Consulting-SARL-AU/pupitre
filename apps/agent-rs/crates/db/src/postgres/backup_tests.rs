use std::io::Cursor;

use modtest::{FakeSys, Options, new_context, secrets};
use modules::Context;

use super::backup::{aside_name, databases, dump_to, restore_from, restore_roles};
use super::manifest::manifest;
use crate::stream::Captured;

const APP_PASSWORD: &str = "s3cret-de-test-app";

fn context(fake: &FakeSys) -> Context {
    new_context(fake, Options { manifest: manifest(), secrets: secrets(&[("app_password", APP_PASSWORD)]), ..Options::default() })
}

fn reader(text: &'static str) -> Box<Cursor<&'static [u8]>> {
    Box::new(Cursor::new(text.as_bytes()))
}

fn commands(fake: &FakeSys) -> String {
    fake.lock().commands().join("\n")
}

fn scripts(fake: &FakeSys) -> String {
    fake.lock().calls.iter().map(|call| String::from_utf8_lossy(&call.stdin).into_owned()).collect::<Vec<_>>().join("\n")
}

fn position(text: &str, fragment: &str) -> isize {
    text.find(fragment).map_or(-1, |index| index as isize)
}

#[test]
fn the_databases_of_the_client_are_listed_without_the_system_ones() {
    let fake = FakeSys::new();
    fake.lock().answer("FROM pg_database WHERE datallowconn", "shop\nflyleaf\n");

    assert_eq!(databases(&context(&fake)).unwrap(), ["shop", "flyleaf"]);
    assert_eq!(fake.lock().calls[0].user, "postgres", "the cluster is read on its own socket, as postgres");
}

#[test]
fn a_dump_streams_as_postgres_behind_everything_else() {
    let fake = FakeSys::new();
    fake.lock().answer("pg_dump --format=custom --dbname=shop", "PGDMP");
    let out = Captured::default();

    dump_to(&context(&fake), "shop", Box::new(out.clone())).unwrap();

    let state = fake.lock();
    let call = &state.calls[0];
    assert_eq!(out.bytes(), b"PGDMP");
    assert_eq!(call.user, "postgres");
    assert_eq!(call.argv[..5], ["nice", "-n", "10", "ionice", "-c3"]);
    assert!(call.argv.iter().all(|word| !word.contains(APP_PASSWORD)), "no password on a command line");
}

#[test]
fn a_restore_sets_the_database_aside_and_lets_the_dump_create_it() {
    let fake = FakeSys::new();
    fake.lock().answer("datname = 'shop'", "1\n");
    let aside = aside_name("shop");

    restore_roles(&context(&fake), reader("CREATE ROLE app;")).unwrap();
    restore_from(&context(&fake), "shop", 5, reader("PGDMP")).unwrap();

    let commands = commands(&fake);
    assert!(
        !commands.contains("--force shop") && scripts(&fake).contains(&format!(r#"ALTER DATABASE "shop" RENAME TO "{aside}""#)),
        "the database of before is renamed, never dropped first:\n{commands}"
    );
    assert!(
        position(&commands, "pg_restore --create") <= position(&commands, &format!("dropdb --if-exists --force {aside}")),
        "the copy of before goes once the restore went through:\n{commands}"
    );

    let state = fake.lock();
    assert_eq!(state.fed_to("pg_restore").unwrap_or_default(), b"PGDMP", "each command reads its own stream");
    assert_eq!(
        state.fed_to("psql --no-psqlrc --quiet --dbname").unwrap_or_default(),
        b"CREATE ROLE app;",
        "each command reads its own stream"
    );
    assert!(aside.len() <= 63, "{aside} is longer than Postgres keeps");
}

#[test]
fn a_restore_that_fails_puts_the_database_of_before_back() {
    let fake = FakeSys::new();
    fake.lock().answer("datname = 'shop'", "1\n");
    fake.lock().fail_line("pg_restore --create", "pg_restore: error: could not write to file: No space left on device");
    let aside = aside_name("shop");

    let error = restore_from(&context(&fake), "shop", 5, reader("PGDMP")).expect_err("the restore fails").to_string();
    assert!(error.contains("No space left"), "err = {error}");

    let commands = commands(&fake);
    assert!(
        position(&commands, "dropdb --if-exists --force shop") >= position(&commands, "pg_restore --create")
            && !commands.contains(&format!("--force {aside}")),
        "what the failed restore left goes, the copy of before stays:\n{commands}"
    );

    let scripts = scripts(&fake);
    assert!(
        scripts.contains(&format!("ALTER DATABASE \"{aside}\" RENAME TO \"shop\";\nALTER DATABASE \"shop\" ALLOW_CONNECTIONS true;")),
        "the database of before takes its name back, open again:\n{scripts}"
    );
}

#[test]
fn a_database_left_aside_by_an_interrupted_restore_is_never_overwritten() {
    let fake = FakeSys::new();
    fake.lock().answer(&format!("datname = '{}'", aside_name("shop")), "1\n");

    let error = restore_from(&context(&fake), "shop", 5, reader("PGDMP")).expect_err("refused").to_string();
    assert!(error.contains(&aside_name("shop")), "err = {error}");

    let commands = commands(&fake);
    assert!(!commands.contains("pg_restore") && !commands.contains("dropdb"), "nothing is touched:\n{commands}");
}

#[test]
fn a_fresh_server_restores_without_setting_anything_aside() {
    let fake = FakeSys::new();

    restore_from(&context(&fake), "shop", 5, reader("PGDMP")).unwrap();

    assert!(!scripts(&fake).contains("RENAME") && !commands(&fake).contains("dropdb"), "nothing to set aside:\n{}", commands(&fake));
}

#[test]
fn a_restore_the_disk_cannot_hold_touches_nothing() {
    let fake = FakeSys::new();
    fake.lock().answer("datname = 'shop'", "1\n");
    fake.lock().answer(
        "df -P -B1 /var/lib/postgresql",
        "Filesystem 1-blocks Used Available Capacity Mounted on\n/dev/sda1 42949672960 0 1073741824 97% /\n",
    );

    let error = restore_from(&context(&fake), "shop", 2 << 30, reader("PGDMP")).expect_err("refused").to_string();
    assert!(error.contains("/var/lib/postgresql"), "err = {error}");
    assert!(
        !scripts(&fake).contains("RENAME") && !commands(&fake).contains("pg_restore"),
        "a restore that cannot fit leaves the cluster as it is"
    );
}
