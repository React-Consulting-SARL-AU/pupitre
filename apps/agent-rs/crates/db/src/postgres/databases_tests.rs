use modtest::{FakeSys, Options, new_context};
use modules::Context;

use super::databases::{DROPPER, list};
use super::manifest::manifest;
use crate::databases::Database;

fn machine() -> (FakeSys, Context) {
    let fake = FakeSys::new();
    fake.lock().packages.insert("postgresql-17".into(), "17.2".into());

    let ctx = new_context(&fake, Options { manifest: manifest(), ..Options::default() });

    (fake, ctx)
}

fn fed(fake: &FakeSys, fragment: &str) -> Option<Vec<u8>> {
    fake.lock().calls.iter().find(|call| call.argv.join(" ").contains(fragment)).map(|call| call.stdin.clone())
}

#[test]
fn sizes_come_from_one_query_and_tables_from_one_visit_of_each_database() {
    let (fake, ctx) = machine();

    {
        let mut state = fake.lock();
        state.answer("ORDER BY datname", "shop\nit's \"x\"\n");
        state.answer("pg_database_size", "8192|shop\n4096|it's \"x\"\n7000|postgres\n");
        state.answer("--quiet -tA", "pupitre-tables 0 4\npupitre-tables 1 0\n");
    }

    assert_eq!(
        list(&ctx).unwrap(),
        [
            Database { name: "it's \"x\"".into(), size_bytes: Some(4096), tables: Some(0) },
            Database { name: "shop".into(), size_bytes: Some(8192), tables: Some(4) },
        ]
    );

    let script = String::from_utf8(fed(&fake, "--quiet -tA").unwrap_or_default()).unwrap();
    assert!(script.contains(r#"\connect "dbname='shop'""#), "{script}");
    assert!(script.contains(r#"\connect "dbname='it\'s ""x""'""#), "{script}");
}

#[test]
fn a_server_without_a_database_is_visited_by_no_one() {
    let (fake, ctx) = machine();

    assert!(list(&ctx).unwrap().is_empty());
    assert!(fed(&fake, "--quiet -tA").is_none());
}

#[test]
fn a_drop_forces_the_sessions_out_and_quotes_the_name() {
    let (fake, ctx) = machine();

    (DROPPER.drop)(&ctx, "my \"shop\"").unwrap();

    assert_eq!(fed(&fake, "ON_ERROR_STOP=1").unwrap_or_default(), b"DROP DATABASE \"my \"\"shop\"\"\" WITH (FORCE);\n");
}
