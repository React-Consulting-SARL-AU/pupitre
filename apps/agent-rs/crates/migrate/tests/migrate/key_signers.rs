use gocompat::json::Value;
use migrate::Target;
use sys::fake::FakeSys;

use crate::support::*;

const SIGNERS: &str = "/etc/pupitre/signers.json";
const LAPTOP_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIIIpnKVP1oHEgOAeBppA7YR+8vwKg5ylIyTLxWKT7IaS";
const ECDSA_KEY: &str = "ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBNH5F8J50Xgsj+WzK4rJlQktX5PrBNTPY3qWAXqzpfdCVu0jyBMPMYXiiNXEKaKpAhcqV3CKKAS1HTNag6sqX9s=";
const OPTIONED: &str =
    r#"command="/usr/bin/true" ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIENlOFb5hxF0oFkVQCgkbg4qecOj0Pcmp6swLrfuSE31 held-back"#;
const RSA_KEY: &str = "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQC7 old-laptop";
const OUTSIDE_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFYbYqYFCzS+wnaB9G7NkFuFRPlBRbxJqcVJ0m8OvXKp own";

fn with_block(fake: &FakeSys, lines: &[&str]) {
    let block: String = lines.iter().map(|line| format!("{line}\n")).collect();

    put(fake, keys::DEFAULT_PATH, &format!("{OUTSIDE_KEY}\n# >>> pupitre keys >>>\n{block}# <<< pupitre keys <<<\n"));
}

#[test]
fn key_signers_seeds_the_keys_of_the_block_that_can_sign() {
    let fake = new_sys();
    configured(&fake);
    with_block(&fake, &[&format!("{LAPTOP_KEY} jordan@laptop"), ECDSA_KEY, OPTIONED, RSA_KEY, &format!("{LAPTOP_KEY} twice")]);

    assert!(
        sys::file::block_of(file(&fake, keys::DEFAULT_PATH).unwrap().as_bytes(), keys::BLOCK).is_some(),
        "the fixture has a managed block"
    );

    let migration = only(6);
    assert_eq!(
        (migration.slug.as_str(), migration.since.as_str(), migration.touches.as_slice()),
        ("key-signers", "0.10.0", [Target::SIGNERS].as_slice())
    );

    let outcome = runner(&fake, vec![migration.clone()]).run().unwrap();
    assert!(outcome.failure.is_none() && outcome.applied.len() == 1, "{outcome:?}");

    let stored: Value = serde_json::from_str(&file(&fake, SIGNERS).unwrap()).unwrap();
    let signers = stored["signers"].as_array().unwrap();

    assert_eq!(signers.iter().map(|signer| signer["public_key"].clone()).collect::<Vec<_>>(), [LAPTOP_KEY, ECDSA_KEY]);
    assert_eq!(stored["removed"], serde_json::json!([]));
    assert_eq!((&signers[0]["via"], &signers[0]["since"]), (&Value::from("migration"), &Value::from("2026-09-11T10:00:00Z")));
    assert_eq!(fake.lock().modes.get(SIGNERS), Some(&0o600));

    let trust = keys::load_trust(&fake, SIGNERS).unwrap();
    assert_eq!(trust.keys().len(), 2, "the store the migration writes is the one the agent reads");

    let before = file(&fake, SIGNERS);
    runner(&fake, vec![migration]).run().unwrap();
    assert_eq!(file(&fake, SIGNERS), before, "a second pass changed the store");
}

#[test]
fn key_signers_leaves_an_existing_store_alone() {
    let fake = new_sys();
    configured(&fake);
    with_block(&fake, &[LAPTOP_KEY]);
    let kept = "{\"signers\":[],\"removed\":[],\"kept\":true}\n";
    put(&fake, SIGNERS, kept);

    runner(&fake, vec![only(6)]).run().unwrap();

    assert_eq!(file(&fake, SIGNERS).as_deref(), Some(kept));
}

type Prepare = fn(&FakeSys);

#[test]
fn key_signers_writes_nothing_without_a_key_to_seed() {
    let cases: [(&str, Prepare); 5] = [
        ("no authorized_keys", |_| {}),
        ("no managed block", |fake| put(fake, keys::DEFAULT_PATH, &format!("{OUTSIDE_KEY}\n"))),
        ("an empty block", |fake| with_block(fake, &[])),
        ("only keys that cannot sign", |fake| with_block(fake, &[RSA_KEY, OPTIONED])),
        ("a link out of .ssh", |fake| {
            put(fake, "/root/.ssh/authorized_keys", &format!("# >>> pupitre keys >>>\n{LAPTOP_KEY}\n# <<< pupitre keys <<<\n"));
            fake.lock().links.insert(keys::DEFAULT_PATH.into(), "/root/.ssh/authorized_keys".into());
        }),
    ];

    for (name, prepare) in cases {
        let fake = new_sys();
        configured(&fake);
        prepare(&fake);

        let outcome = runner(&fake, vec![only(6)]).run().unwrap();

        assert!(outcome.failure.is_none(), "{name}: {outcome:?}");
        assert_eq!(file(&fake, SIGNERS), None, "{name}: store written");
    }
}
