use std::sync::Arc;

use contract::ErrorCode;
use modtest::{FakeSys, SysContext};
use time::macros::datetime;

use super::{Options, Store, ensure};
use crate::{ACCESS_PATH, Access};

struct Bench {
    fake: FakeSys,
    store: Store,
    _dir: tempfile::TempDir,
}

fn bench() -> Bench {
    let fake = FakeSys::new();
    let dir = tempfile::tempdir().unwrap();

    let store = Store::new(Options {
        ctx: Arc::new(SysContext::new(&fake)),
        lock: dir.path().join("access.lock").to_string_lossy().into_owned(),
        now: Some(Arc::new(|| datetime!(2026-09-27 10:00 UTC))),
    });

    Bench { fake, store, _dir: dir }
}

fn raw(fake: &FakeSys) -> String {
    String::from_utf8_lossy(&fake.lock().files[ACCESS_PATH]).into_owned()
}

fn stored(fake: &FakeSys) -> Access {
    serde_json::from_str(&raw(fake)).unwrap_or_else(|error| panic!("access.json: {error}"))
}

fn refused_code(error: &modules::Error) -> Option<ErrorCode> {
    error.downcast_ref::<protocol::Error>().map(|refusal| refusal.code)
}

#[test]
fn a_key_is_stored_as_its_hash_beside_a_drawn_secret() {
    let bench = bench();

    let created = bench.store.create("abcdef012345", "Ce Mac", &"a".repeat(64), None).unwrap();
    assert!(created.created_at == "2026-09-27T10:00:00Z" && created.projects.is_none(), "created {created:?}");

    let access = stored(&bench.fake);
    assert!(access.secret.len() == 64 && access.keys.len() == 1 && access.keys[0].hash == "a".repeat(64), "stored {access:?}");

    assert!(
        raw(&bench.fake).contains(r#""projects": null"#),
        "a server-wide key must be written as null, which the gate reads as every project"
    );
}

#[test]
fn the_secret_survives_every_change() {
    let bench = bench();

    bench.store.create("abcdef012345", "One", &"a".repeat(64), None).unwrap();
    let secret = stored(&bench.fake).secret;

    bench.store.revoke("abcdef012345").unwrap();

    assert_eq!(stored(&bench.fake).secret, secret, "a new secret would sign every browser out");
}

#[test]
fn a_taken_id_is_refused() {
    let bench = bench();

    bench.store.create("abcdef012345", "One", &"a".repeat(64), None).unwrap();
    let error = bench.store.create("abcdef012345", "Two", &"b".repeat(64), None).unwrap_err();

    assert_eq!(refused_code(&error), Some(ErrorCode::BadRequest), "err = {error}");
}

#[test]
fn an_update_changes_only_what_it_names() {
    let bench = bench();

    bench.store.create("abcdef012345", "One", &"a".repeat(64), Some(vec!["shop".into()])).unwrap();

    let updated = bench.store.update("abcdef012345", Some("Renamed".into()), None).unwrap();
    assert!(updated.name == "Renamed" && updated.projects.as_ref().is_some_and(|projects| projects.len() == 1), "updated {updated:?}");

    let widened = bench.store.update("abcdef012345", None, Some(None)).unwrap();
    assert!(widened.projects.is_none() && widened.name == "Renamed", "widened {widened:?}");

    assert!(bench.store.update("zzzzzzzzzzzz", Some("Renamed".into()), None).is_err(), "an unknown key must be refused");
}

#[test]
fn revoking_twice_is_not_a_failure() {
    let bench = bench();

    bench.store.revoke("abcdef012345").unwrap();
}

#[test]
fn an_unreadable_file_is_never_overwritten() {
    let bench = bench();
    bench.fake.lock().files.insert(ACCESS_PATH.into(), b"{not json".to_vec());

    assert!(
        bench.store.create("abcdef012345", "One", &"a".repeat(64), None).is_err(),
        "a write over an unreadable file would drop every key it held"
    );

    assert_eq!(raw(&bench.fake), "{not json", "the file must be left as it was");
}

#[test]
fn the_list_never_carries_a_hash() {
    let bench = bench();

    bench.store.create("abcdef012345", "One", &"a".repeat(64), None).unwrap();
    let keys = bench.store.list().unwrap();

    let encoded = gocompat::json::marshal_string(&keys);
    assert!(!encoded.contains(&"a".repeat(64)), "the list must not carry the hash: {encoded}");
}

#[test]
fn ensure_draws_the_secret_once() {
    let fake = FakeSys::new();
    let ctx = SysContext::new(&fake);

    assert!(ensure(&ctx).unwrap(), "first");
    let secret = stored(&fake).secret;

    assert!(!ensure(&ctx).unwrap(), "second");
    assert_eq!(stored(&fake).secret, secret);
}
