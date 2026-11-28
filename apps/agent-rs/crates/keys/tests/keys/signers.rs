use gocompat::json::Value;
use keys::{Removal, Trust};
use sys::fake::{FakeSys, SysContext};
use time::Duration;

use crate::support::{ISSUED, approved, fixtures};

#[test]
fn an_absent_store_trusts_nobody() {
    let trust = keys::load_trust(&FakeSys::new(), keys::DEFAULT_SIGNERS_PATH).unwrap();

    assert!(trust.keys().is_empty() && trust.fingerprints().is_empty(), "trust = {trust:?}");
}

#[test]
fn an_unreadable_store_is_an_error_not_an_empty_set() {
    let fake = FakeSys::new();
    fake.lock().files.insert(keys::DEFAULT_SIGNERS_PATH.into(), b"{not json".to_vec());

    assert!(keys::load_trust(&fake, keys::DEFAULT_SIGNERS_PATH).is_err(), "a corrupt store read as an empty one");
}

#[test]
fn the_store_is_written_for_root_alone_and_read_back() {
    let loaded = fixtures();
    let fake = FakeSys::new();
    let ctx = SysContext::new(&fake);

    let mut trust = Trust::default();
    assert!(trust.add(&approved(loaded.signer("ed25519")), keys::VIA_ONBOARDING, ISSUED), "a new key is not added");
    assert!(
        !trust.add(&approved(loaded.signer("ed25519")), keys::VIA_APPROVAL, ISSUED + Duration::hours(1)),
        "a trusted key is added twice"
    );

    trust.save(&ctx, keys::DEFAULT_SIGNERS_PATH, ISSUED).unwrap();

    let stored = fake.lock().files[keys::DEFAULT_SIGNERS_PATH].clone();
    assert_eq!(fake.lock().modes.get(keys::DEFAULT_SIGNERS_PATH), Some(&0o600));
    assert_eq!(
        String::from_utf8_lossy(&stored),
        format!(
            "{{\n  \"signers\": [\n    {{\n      \"public_key\": \"{}\",\n      \"via\": \"onboarding\",\n      \"since\": \"2026-09-25T10:00:00Z\"\n    }}\n  ],\n  \"removed\": []\n}}\n",
            loaded.signer("ed25519")
        )
    );

    let raw: Value = gocompat::json::unmarshal(&stored).unwrap();
    assert_eq!(raw["removed"], Value::Array(Vec::new()), "removed must be an empty list");

    let back = keys::load_trust(&fake, keys::DEFAULT_SIGNERS_PATH).unwrap();
    assert!(back.trusts(&approved(loaded.signer("ed25519")).fingerprint()), "back = {back:?}");
}

#[test]
fn a_dropped_key_leaves_a_tombstone_that_a_later_ssh_gesture_clears() {
    let loaded = fixtures();
    let key = approved(loaded.signer("ecdsa"));

    let mut trust = Trust::default();
    trust.add(&key, keys::VIA_MIGRATION, ISSUED);

    assert!(trust.drop(&key.fingerprint(), ISSUED + Duration::hours(1)) && !trust.trusts(&key.fingerprint()), "trust = {trust:?}");
    assert_eq!(trust.removed_at(&key.fingerprint()), Some(ISSUED + Duration::hours(1)));
    assert!(!trust.drop(&key.fingerprint(), ISSUED + Duration::hours(2)), "a key already gone is dropped twice");
    assert!(trust.forgive(&key.fingerprint()), "the tombstone is not cleared");
    assert_eq!(trust.removed_at(&key.fingerprint()), None, "the tombstone outlives the gesture");
}

#[test]
fn tombstones_older_than_any_approval_are_pruned_on_write() {
    let fake = FakeSys::new();

    let trust = Trust {
        signers: Vec::new(),
        removed: vec![
            Removal { fingerprint: "SHA256:old".into(), at: "2026-09-01T00:00:00Z".into() },
            Removal { fingerprint: "SHA256:recent".into(), at: "2026-09-24T00:00:00Z".into() },
            Removal { fingerprint: "SHA256:unreadable".into(), at: "yesterday".into() },
        ],
    };

    trust.save(&SysContext::new(&fake), keys::DEFAULT_SIGNERS_PATH, ISSUED).unwrap();

    let stored = String::from_utf8_lossy(&fake.lock().files[keys::DEFAULT_SIGNERS_PATH]).into_owned();
    assert!(!stored.contains("SHA256:old") && !stored.contains("unreadable") && stored.contains("SHA256:recent"), "stored = {stored}");
    assert!(stored.contains("\"signers\": [],"), "stored = {stored}");
}

#[test]
fn a_stored_key_that_is_not_an_admitted_one_is_not_trusted() {
    let loaded = fixtures();
    let fake = FakeSys::new();
    let store = format!(
        r#"{{"signers":[
		{{"public_key":"ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQC7","via":"migration","since":"2026-09-25T10:00:00Z"}},
		{{"public_key":"{} comment","via":"migration","since":"2026-09-25T10:00:00Z"}},
		{{"public_key":"{}","via":"migration","since":"2026-09-25T10:00:00Z"}}
	],"removed":[]}}"#,
        loaded.signer("other"),
        loaded.signer("ed25519")
    );
    fake.lock().files.insert(keys::DEFAULT_SIGNERS_PATH.into(), store.into_bytes());

    let trust = keys::load_trust(&fake, keys::DEFAULT_SIGNERS_PATH).unwrap();
    assert!(trust.signers.len() == 1 && trust.keys().len() == 1, "trust = {trust:?}");
}

#[test]
fn a_store_with_null_lists_reads_as_empty_ones() {
    let fake = FakeSys::new();
    fake.lock().files.insert(keys::DEFAULT_SIGNERS_PATH.into(), br#"{"signers":null,"removed":null}"#.to_vec());

    assert_eq!(keys::load_trust(&fake, keys::DEFAULT_SIGNERS_PATH).unwrap(), Trust::default());
}
