use modtest::{FakeSys, Options, new_context, secrets};
use modules::Context;

use super::databases::{DROPPER, list};
use super::manifest::manifest;
use super::module::PKG;
use crate::databases::Database;

fn machine(answer: &str) -> (FakeSys, Context) {
    let fake = FakeSys::new();

    {
        let mut state = fake.lock();
        state.packages.insert(PKG.into(), "8.0.4".into());
        state.answer("mongosh", answer);
    }

    let ctx = new_context(&fake, Options { manifest: manifest(), secrets: secrets(&[("app_password", "s3cret")]), ..Options::default() });

    (fake, ctx)
}

#[test]
fn a_database_says_its_size_and_its_collections_unless_they_were_refused() {
    let (_, ctx) = machine("pupitre-db 40960 0 admin\npupitre-db 24576 2 shop\npupitre-db 8192 -1 closed\npupitre-script-done\n");

    assert_eq!(
        list(&ctx).unwrap(),
        [
            Database { name: "closed".into(), size_bytes: Some(8192), tables: None },
            Database { name: "shop".into(), size_bytes: Some(24576), tables: Some(2) },
        ]
    );
}

#[test]
fn a_drop_is_done_when_mongodb_says_so() {
    let (fake, ctx) = machine("pupitre-dropped\npupitre-script-done\n");

    (DROPPER.drop)(&ctx, "shop").unwrap();

    let script = String::from_utf8(fake.lock().calls[0].stdin.clone()).unwrap();
    assert!(script.contains(r#"admin.getSiblingDB("shop").dropDatabase()"#), "{script}");
}

#[test]
fn a_drop_mongodb_refused_repeats_its_reason() {
    let (_, ctx) = machine("MongoServerError[Unauthorized]: not authorized on shop\npupitre-script-done\n");

    let error = (DROPPER.drop)(&ctx, "shop").expect_err("refused").to_string();

    assert!(error.contains("not authorized on shop"), "{error}");
}
