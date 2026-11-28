use std::io::{self, Cursor};

use modtest::{FakeSys, Options, new_context};
use modules::Context;
use serde_json::{Value, json};

use super::backup::{databases, dump_to, dump_users, restore_from, restore_users};
use super::manifest::manifest;
use crate::stream::Captured;

const GIB: i64 = 1 << 30;

fn context(fake: &FakeSys, values: Value) -> Context {
    new_context(fake, Options { manifest: manifest(), values: modtest::values(values), ..Options::default() })
}

fn reader(text: String) -> Box<Cursor<Vec<u8>>> {
    Box::new(Cursor::new(text.into_bytes()))
}

fn commands(fake: &FakeSys) -> Vec<String> {
    fake.lock().commands()
}

fn df_answer(available: i64) -> String {
    format!("Filesystem 1-blocks Used Available Capacity Mounted on\n/dev/sda1 42949672960 0 {available} 90% /\n")
}

#[test]
fn the_system_databases_are_never_listed() {
    let fake = FakeSys::new();
    fake.lock().answer("SHOW DATABASES", "information_schema\nintranet\nmysql\nperformance_schema\nsys\n");

    assert_eq!(databases(&context(&fake, json!({}))).unwrap(), ["intranet"]);
}

#[test]
fn the_hand_made_accounts_are_carried_with_their_digests_and_their_grants() {
    let fake = FakeSys::new();

    {
        let mut state = fake.lock();
        state.answer("SELECT CONCAT(QUOTE(User)", "'reporting'@'%'\n'shop'@'localhost'\n");
        state.answer(
            "SHOW CREATE USER 'reporting'@'%'",
            "CREATE USER `reporting`@`%` IDENTIFIED WITH 'caching_sha2_password' AS 0x24410030\nGRANT USAGE ON *.* TO `reporting`@`%`\nGRANT `readers`@`%` TO `reporting`@`%`\n",
        );
        state.answer(
            "SHOW CREATE USER 'shop'@'localhost'",
            "CREATE USER `shop`@`localhost` IDENTIFIED WITH 'caching_sha2_password' AS 0x2441\nGRANT ALL PRIVILEGES ON `shop`.* TO `shop`@`localhost`\n",
        );
    }

    let ctx = context(&fake, json!({"engine": "mysql", "app_user": "app", "remote_user": "dev"}));
    let out = Captured::default();

    dump_users(&ctx, Box::new(out.clone())).unwrap();

    let want = format!(
        "{};\n",
        [
            "DROP USER IF EXISTS 'reporting'@'%'",
            "CREATE USER `reporting`@`%` IDENTIFIED WITH 'caching_sha2_password' AS 0x24410030",
            "DROP USER IF EXISTS 'shop'@'localhost'",
            "CREATE USER `shop`@`localhost` IDENTIFIED WITH 'caching_sha2_password' AS 0x2441",
            "GRANT USAGE ON *.* TO `reporting`@`%`",
            "GRANT `readers`@`%` TO `reporting`@`%`",
            "GRANT ALL PRIVILEGES ON `shop`.* TO `shop`@`localhost`",
            "FLUSH PRIVILEGES",
        ]
        .join(";\n")
    );
    assert_eq!(out.text(), want, "every account is made before any grant names it");

    let listed = commands(&fake);
    for kept in ["'root'", "'mysql.sys'", "'debian-sys-maint'", "'app'", "'dev'"] {
        assert!(listed[0].contains(kept), "{kept} is the server's or the module's, never carried: {}", listed[0]);
    }

    assert!(listed[1].contains("print_identified_with_as_hex = ON"), "a MySQL digest travels in hex: {}", listed[1]);

    restore_users(&ctx, reader(out.text())).unwrap();

    assert_eq!(
        fake.lock().fed_to("mysql --protocol=socket --default-character-set=utf8mb4").unwrap_or_default(),
        want.as_bytes(),
        "the restore replays the script as written"
    );
}

#[test]
fn mariadb_digests_are_text_already() {
    let fake = FakeSys::new();
    fake.lock().answer("SELECT CONCAT(QUOTE(User)", "'shop'@'localhost'\n");
    fake.lock()
        .answer("SHOW CREATE USER", "CREATE USER `shop`@`localhost` IDENTIFIED BY PASSWORD '*6BB4837EB74329105EE4568DDA7DC67ED2CA2AD9'\n");

    dump_users(&context(&fake, json!({"engine": "mariadb"})), Box::new(io::sink())).unwrap();

    let second = &commands(&fake)[1];
    assert!(
        !second.contains("print_identified_with_as_hex"),
        "MariaDB has no such variable, and would refuse the whole statement: {second}"
    );
}

#[test]
fn a_server_without_hand_made_accounts_writes_an_empty_script() {
    let fake = FakeSys::new();
    fake.lock().answer("SELECT CONCAT(QUOTE(User)", "");
    let out = Captured::default();

    dump_users(&context(&fake, json!({})), Box::new(out.clone())).unwrap();

    assert_eq!(out.text(), "FLUSH PRIVILEGES;\n");
}

#[test]
fn a_dump_carries_what_makes_the_database_again() {
    let fake = FakeSys::new();
    fake.lock().answer("mysqldump", "CREATE DATABASE intranet;");
    let ctx = context(&fake, json!({}));
    let out = Captured::default();

    dump_to(&ctx, "intranet", Box::new(out.clone())).unwrap();

    let line = fake.lock().calls[0].argv.join(" ");
    assert!(
        out.text() == "CREATE DATABASE intranet;" && line.contains("--single-transaction") && line.ends_with("--databases intranet"),
        "out {:?}, line {line}",
        out.text()
    );

    restore_from(&ctx, "intranet", 25, reader("CREATE DATABASE intranet;".into())).unwrap();

    assert!(commands(&fake).join("\n").contains("DROP DATABASE IF EXISTS `intranet`"));
    assert!(fake.lock().fed_to("--default-character-set=utf8mb4").is_some_and(|fed| !fed.is_empty()));
}

#[test]
fn a_database_the_disk_cannot_hold_again_is_never_dropped() {
    let fake = FakeSys::new();
    fake.lock().answer("information_schema.tables WHERE table_schema = 'intranet'", &format!("{GIB}\n"));
    fake.lock().answer("df -P -B1 /var/lib/mysql", &df_answer(GIB));

    let error = restore_from(&context(&fake, json!({})), "intranet", 3 * GIB, reader("CREATE DATABASE intranet;".into()))
        .expect_err("refused")
        .to_string();
    assert!(error.contains("/var/lib/mysql"), "err = {error}");

    let commands = commands(&fake).join("\n");
    assert!(
        !commands.contains("DROP DATABASE") && fake.lock().fed_to("--default-character-set").is_none(),
        "a restore that cannot fit leaves the database as it is:\n{commands}"
    );
}

#[test]
fn what_the_drop_gives_back_counts_towards_the_room() {
    let fake = FakeSys::new();
    fake.lock().answer("information_schema.tables WHERE table_schema = 'intranet'", &format!("{}\n", 3 * GIB));
    fake.lock().answer("df -P -B1 /var/lib/mysql", &df_answer(GIB));

    restore_from(&context(&fake, json!({})), "intranet", 3 * GIB, reader("CREATE DATABASE intranet;".into())).unwrap();

    assert!(commands(&fake).join("\n").contains("DROP DATABASE IF EXISTS `intranet`"));
}
