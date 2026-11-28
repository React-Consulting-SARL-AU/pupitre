use sys::fake::FakeSys;

use crate::support::*;

const ENTITLEMENT: &str = "/var/lib/pupitre/entitlement.json";
const CACHED_READ: &str =
    "{\"state\":\"valid\",\"valid_until\":\"2026-09-12T10:00:00Z\",\"checked_at\":\"2026-09-11T10:00:00Z\",\"legacy\":1}\n";

fn at_revision_seven(fake: &FakeSys) {
    configured(fake);
    put(fake, LEDGER, r#"{"revision":7,"applied":[]}"#);
}

#[test]
fn license_cache_moves_the_last_read_of_the_platform_under_its_new_name() {
    let fake = new_sys();
    at_revision_seven(&fake);
    put(&fake, ENTITLEMENT, CACHED_READ);

    let migration = only(8);
    assert_eq!((migration.slug.as_str(), migration.since.as_str(), migration.touches.len()), ("license-cache", "2.0.0", 2));

    let outcome = runner(&fake, migrate::all()).run().unwrap();
    assert!(outcome.failure.is_none() && outcome.applied.len() == 3 && outcome.applied[0].id == 8, "{outcome:?}");

    assert_eq!(
        file(&fake, license::DEFAULT_CACHE_PATH).as_deref(),
        Some(CACHED_READ),
        "byte for byte, fields the code no longer names included"
    );
    assert_eq!(file(&fake, ENTITLEMENT), None);
    assert_eq!(fake.lock().modes.get(license::DEFAULT_CACHE_PATH), Some(&0o600));

    let before = file(&fake, license::DEFAULT_CACHE_PATH);
    assert!(runner(&fake, migrate::all()).run().unwrap().applied.is_empty());
    assert_eq!(file(&fake, license::DEFAULT_CACHE_PATH), before, "a second pass must change nothing");
}

#[test]
fn license_cache_keeps_what_an_interrupted_run_already_wrote() {
    let fake = new_sys();
    at_revision_seven(&fake);
    put(&fake, ENTITLEMENT, r#"{"state":"suspended"}"#);
    put(&fake, license::DEFAULT_CACHE_PATH, CACHED_READ);

    runner(&fake, migrate::all()).run().unwrap();

    assert_eq!(file(&fake, license::DEFAULT_CACHE_PATH).as_deref(), Some(CACHED_READ), "the one already written");
    assert_eq!(file(&fake, ENTITLEMENT), None);
}

#[test]
fn license_cache_leaves_a_server_that_never_read_the_platform_alone() {
    let fake = new_sys();
    at_revision_seven(&fake);

    let outcome = runner(&fake, migrate::all()).run().unwrap();

    assert_eq!(outcome.applied.len(), 3);
    assert_eq!(file(&fake, license::DEFAULT_CACHE_PATH), None, "no cache, nothing to carry");
}
