use modtest::{FakeSys, Options, new_context};
use modules::Context;
use serde_json::{Value, json};

use super::databases::{DROPPER, list};
use super::manifest::manifest;
use super::module::{MARIADB_PACKAGE, MYSQL_PACKAGE};
use crate::databases::Database;

fn machine(package: &str) -> FakeSys {
    let fake = FakeSys::new();
    fake.lock().packages.insert(package.to_string(), "8.0.36".to_string());

    fake
}

fn context(fake: &FakeSys, values: Value) -> Context {
    new_context(fake, Options { manifest: manifest(), values: modtest::values(values), ..Options::default() })
}

fn database(name: &str, size: i64, tables: i64) -> Database {
    Database { name: name.into(), size_bytes: Some(size), tables: Some(tables) }
}

#[test]
fn each_database_says_its_size_and_its_tables_whatever_its_name() {
    let fake = machine(MYSQL_PACKAGE);

    {
        let mut state = fake.lock();
        state.answer("SHOW DATABASES", "information_schema\nmysql\nshop\nempty\nmy shop\ncafé.fr\n");
        state.answer("GROUP BY table_schema", "2048\t3\tshop\n16384\t1\tmy shop\n4096\t2\tcafé.fr\n99\t9\tmysql\n");
    }

    assert_eq!(
        list(&context(&fake, json!({}))).unwrap(),
        [database("café.fr", 4096, 2), database("empty", 0, 0), database("my shop", 16384, 1), database("shop", 2048, 3)]
    );
    assert!(fake.lock().commands().join("\n").contains("information_schema_stats_expiry = 0"), "MySQL's sizes may be a day old");
}

#[test]
fn mariadb_is_not_handed_a_variable_it_does_not_know() {
    let fake = machine(MARIADB_PACKAGE);
    fake.lock().answer("SHOW DATABASES", "shop\n");

    list(&context(&fake, json!({}))).unwrap();

    assert!(!fake.lock().commands().join("\n").contains("stats_expiry"));
}

#[test]
fn figures_that_do_not_come_leave_the_names_alone() {
    let fake = machine(MYSQL_PACKAGE);

    {
        let mut state = fake.lock();
        state.answer("SHOW DATABASES", "shop\n");
        state.fail_line("GROUP BY table_schema", "killed after 10s");
    }

    assert_eq!(list(&context(&fake, json!({}))).unwrap(), [Database { name: "shop".into(), ..Database::default() }]);
}

#[test]
fn a_drop_closes_the_sessions_on_the_database_and_quotes_its_name() {
    let fake = machine(MYSQL_PACKAGE);
    fake.lock().answer("information_schema.processlist WHERE db = 'it\\'s `x`'", "12\n40; DROP\n41\n");

    (DROPPER.drop)(&context(&fake, json!({})), "it's `x`").unwrap();

    let commands = fake.lock().commands().join("\n");
    assert!(commands.contains("--force -e KILL 12; KILL 41;"), "{commands}");
    assert!(commands.contains("DROP DATABASE `it's ``x```;"), "{commands}");
}

#[test]
fn a_transaction_that_holds_the_database_is_named_as_the_reason() {
    let fake = machine(MYSQL_PACKAGE);
    fake.lock().fail_line("DROP DATABASE", "ERROR 1205 (HY000) at line 1: Lock wait timeout exceeded");

    let error = (DROPPER.drop)(&context(&fake, json!({})), "shop").expect_err("held").to_string();

    assert!(error.contains("shop") && !error.contains("1205"), "{error}");
}
