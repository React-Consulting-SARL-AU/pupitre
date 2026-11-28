#![cfg(not(feature = "dev"))]

use std::sync::{Arc, Mutex};

use contract::License;
use license::{Cache, DEFAULT_CACHE_PATH, DEFAULT_TOLERANCE, Options, Resolver};
use sys::fake::FakeSys;
use time::macros::datetime;
use time::{Duration, OffsetDateTime};

const ENROLLED_AT: OffsetDateTime = datetime!(2026-09-04 12:00 UTC);

fn day(n: i64) -> OffsetDateTime {
    ENROLLED_AT + Duration::days(n)
}

fn enrolled_machine() -> FakeSys {
    let fake = FakeSys::new();
    fake.lock().files.insert(platform::DEFAULT_TOKEN_PATH.into(), b"jeton-de-serveur\n".to_vec());

    fake
}

/// A resolver whose clock the test moves.
fn resolver(fake: &FakeSys) -> (Resolver, Arc<Mutex<OffsetDateTime>>) {
    let now = Arc::new(Mutex::new(ENROLLED_AT));
    let clock = now.clone();

    let resolver = Resolver::new(Options {
        sys: Some(Arc::new(fake.clone())),
        now: Some(Arc::new(move || *clock.lock().unwrap())),
        ..Options::default()
    });

    (resolver, now)
}

fn valid_until(at: OffsetDateTime) -> platform::State {
    platform::State { license: "valid".into(), valid_until: at + Duration::hours(24), ..platform::State::default() }
}

#[test]
fn cache_resolves_the_twenty_four_hours_then_the_tolerance() {
    let cache = Cache { state: "valid".into(), valid_until: ENROLLED_AT + Duration::hours(24), checked_at: ENROLLED_AT };

    for (at, want) in [
        (ENROLLED_AT, License::Valid),
        (ENROLLED_AT + Duration::hours(23), License::Valid),
        (ENROLLED_AT + Duration::hours(25), License::Grace),
        (day(6), License::Grace),
        (day(8), License::Restricted),
    ] {
        assert_eq!(cache.resolve(at, DEFAULT_TOLERANCE), want, "at {at}");
    }
}

#[test]
fn cache_follows_the_state_the_platform_gave() {
    let suspended = Cache { state: "suspended".into(), valid_until: ENROLLED_AT + Duration::hours(24), checked_at: ENROLLED_AT };
    assert_eq!(suspended.resolve(ENROLLED_AT, DEFAULT_TOLERANCE), License::Restricted);

    let grace = Cache { state: "grace".into(), ..suspended };
    assert_eq!(grace.resolve(ENROLLED_AT, DEFAULT_TOLERANCE), License::Grace);
}

#[test]
fn seven_days_without_the_platform_close_the_agent() {
    let fake = enrolled_machine();
    let (resolved, now) = resolver(&fake);

    resolved.remember(&valid_until(ENROLLED_AT)).unwrap();

    *now.lock().unwrap() = day(6);
    let state = resolved.state();
    assert_ne!(state.license, License::Restricted, "on the sixth day");
    assert!(state.allows("install") && state.allows("project.up"), "on the sixth day, install and project.up should answer");

    *now.lock().unwrap() = day(8);
    let state = resolved.state();
    assert_eq!(state.license, License::Restricted, "on the eighth day");
    assert!(!state.allows("install"), "on the eighth day, install should refuse");

    for cmd in license::RESTRICTED_COMMANDS.iter() {
        assert!(state.allows(cmd), "{cmd} should answer in restricted mode");
    }
}

#[test]
fn a_successful_read_pushes_the_deadline() {
    let fake = enrolled_machine();
    let (resolved, now) = resolver(&fake);

    resolved.remember(&valid_until(ENROLLED_AT)).unwrap();

    *now.lock().unwrap() = day(5);
    resolved.remember(&valid_until(day(5))).unwrap();

    *now.lock().unwrap() = day(11);
    assert_eq!(resolved.current(), License::Grace, "eleventh day");

    *now.lock().unwrap() = day(13);
    assert_eq!(resolved.current(), License::Restricted, "thirteenth day");
}

#[test]
fn an_enrolled_server_without_a_cache_stays_restricted() {
    let (resolved, _) = resolver(&enrolled_machine());

    assert_eq!(resolved.state(), license::State { license: License::Restricted, enrolled: true });
}

#[test]
fn a_binary_without_a_token_answers_three_commands() {
    let (resolved, _) = resolver(&FakeSys::new());
    let state = resolved.state();

    assert_eq!(state, license::State { license: License::Restricted, enrolled: false });

    for cmd in ["hello", "ping", "diag"] {
        assert!(state.allows(cmd), "{cmd} should answer");
    }

    for cmd in ["snapshot", "status", "agent.upgrade", "install", "probe", "keys.sync", "project.up"] {
        assert!(!state.allows(cmd), "{cmd} should refuse without a token");
    }
}

#[test]
fn a_resolver_without_a_machine_is_restricted_and_writes_nothing() {
    let resolved = Resolver::new(Options::default());

    assert_eq!(resolved.state(), license::State { license: License::Restricted, enrolled: false });
    assert_eq!(resolved.remember(&valid_until(ENROLLED_AT)).unwrap_err().to_string(), "no machine to write to");
    assert_eq!(resolved.synced_at(), gocompat::time::ZERO);
}

#[test]
fn remember_writes_for_root_alone() {
    let fake = enrolled_machine();
    let (resolved, _) = resolver(&fake);

    resolved.remember(&valid_until(ENROLLED_AT)).unwrap();

    assert_eq!(fake.lock().modes.get(DEFAULT_CACHE_PATH), Some(&0o600));
    assert_eq!(
        String::from_utf8_lossy(&fake.lock().files[DEFAULT_CACHE_PATH]),
        "{\"state\":\"valid\",\"valid_until\":\"2026-09-05T12:00:00Z\",\"checked_at\":\"2026-09-04T12:00:00Z\"}\n"
    );
    assert_eq!(resolved.synced_at(), ENROLLED_AT);
}

#[test]
fn suspend_keeps_the_read_date_and_restricts() {
    let fake = enrolled_machine();
    let (resolved, _) = resolver(&fake);

    resolved.suspend().unwrap();

    assert_eq!(
        String::from_utf8_lossy(&fake.lock().files[DEFAULT_CACHE_PATH]),
        "{\"state\":\"suspended\",\"valid_until\":\"0001-01-01T00:00:00Z\",\"checked_at\":\"2026-09-04T12:00:00Z\"}\n"
    );
    assert_eq!(resolved.current(), License::Restricted);
}

#[test]
fn an_unreadable_cache_restricts_rather_than_opens() {
    let fake = enrolled_machine();
    fake.lock().files.insert(DEFAULT_CACHE_PATH.into(), b"{ not json".to_vec());

    assert_eq!(resolver(&fake).0.current(), License::Restricted);
}

#[test]
fn a_cache_without_a_read_date_is_unreadable() {
    let fake = enrolled_machine();
    fake.lock()
        .files
        .insert(DEFAULT_CACHE_PATH.into(), br#"{"state":"valid","valid_until":"2026-09-05T12:00:00Z","checked_at":null}"#.to_vec());

    assert_eq!(license::read_cache(&fake, DEFAULT_CACHE_PATH).unwrap_err().to_string(), "license cache without a read date");
    assert_eq!(resolver(&fake).0.current(), License::Restricted);
}
