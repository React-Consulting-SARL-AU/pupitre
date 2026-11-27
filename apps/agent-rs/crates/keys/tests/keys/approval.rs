use contract::KeyApproval;
use keys::{Error, Key, Verifier};
use time::Duration;

use crate::support::{Fixtures, ISSUED, approved, fixtures};

const OTHER_SERVER: &str = "cz9y8x7w6v5u4t3s2r1q0p9o8";

fn verifier<'a>(loaded: &Fixtures, signers: &[&str]) -> Verifier<'a> {
    Verifier {
        server_id: loaded.approval("ed25519").server_id.clone(),
        trusted: signers.iter().map(|name| approved(loaded.signer(name))).collect(),
        removed: None,
        now: ISSUED + Duration::minutes(1),
    }
}

#[test]
fn an_approval_signed_by_a_trusted_device_admits_its_key() {
    let loaded = fixtures();

    for (name, signer) in [("ed25519", "ed25519"), ("ed25519_sha256", "ed25519"), ("ecdsa", "ecdsa")] {
        let approval = loaded.approval(name);

        assert_eq!(verifier(&loaded, &[signer]).admits(&approved(&approval.public_key), &approval.user_id, approval), Ok(()), "{name}");
    }
}

#[test]
fn every_rule_of_an_approval_refuses_on_its_own() {
    let loaded = fixtures();
    let approval = loaded.approval("ed25519").clone();
    let key = approved(&approval.public_key);
    let other = approved(loaded.signer("other"));
    let removed_when_issued = |_: &str| Some(ISSUED);

    type Change<'a> = Box<dyn Fn(&mut Verifier<'a>, &mut Key, &mut String, &mut KeyApproval) + 'a>;

    let cases: Vec<(&str, Error, Change)> = vec![
        ("another server", Error::ApprovalServer, Box::new(|v, _, _, _| v.server_id = OTHER_SERVER.into())),
        ("no server id stored yet", Error::ApprovalServer, Box::new(|v, _, _, _| v.server_id.clear())),
        (
            "a stored id outside the pattern",
            Error::ApprovalShape,
            Box::new(|v, _, _, a| {
                v.server_id = "srv_42".into();
                a.server_id = "srv_42".into();
            }),
        ),
        ("another key", Error::ApprovalKey, Box::new(|_, k, _, _| *k = other.clone())),
        ("another user", Error::ApprovalUser, Box::new(|_, _, u, _| *u = "someone-else".into())),
        (
            "a week and a second old",
            Error::ApprovalExpired,
            Box::new(|v, _, _, _| v.now = ISSUED + Duration::days(7) + Duration::seconds(1)),
        ),
        ("dated past the skew", Error::ApprovalEarly, Box::new(|v, _, _, _| v.now = ISSUED - Duration::seconds(301))),
        ("signed by a key this server does not trust", Error::ApprovalSigner, Box::new(|v, _, _, _| v.trusted = vec![other.clone()])),
        (
            "naming a trusted signer the signature is not from",
            Error::ApprovalSignerKey,
            Box::new(|v, _, _, a| {
                v.trusted = vec![other.clone()];
                a.signer = other.fingerprint();
            }),
        ),
        (
            "a field changed after signing",
            Error::SignatureInvalid,
            Box::new(|_, _, u, a| {
                a.user_id = "Xq3v9LmN2pR7tY5wZ8aB1cD5".into();
                *u = a.user_id.clone();
            }),
        ),
        ("a date changed after signing", Error::SignatureInvalid, Box::new(|_, _, _, a| a.issued_at = "2026-09-25T10:00:01Z".into())),
        (
            "another namespace",
            Error::SignatureNamespace,
            Box::new(|_, _, _, a| a.signature = loaded.approval("wrong_namespace").signature.clone()),
        ),
        ("an issued_at spelled otherwise", Error::ApprovalShape, Box::new(|_, _, _, a| a.issued_at = "2026-09-25T10:00:00+00:00".into())),
        ("a key with its comment", Error::ApprovalShape, Box::new(|_, _, _, a| a.public_key.push_str(" jordan@laptop"))),
        ("removed the second it was issued", Error::ApprovalAfterwards, Box::new(|v, _, _, _| v.removed = Some(&removed_when_issued))),
    ];

    for (name, want, change) in cases {
        let (mut v, mut k, mut u, mut a) = (verifier(&loaded, &["ed25519"]), key.clone(), approval.user_id.clone(), approval.clone());
        change(&mut v, &mut k, &mut u, &mut a);

        assert_eq!(v.admits(&k, &u, &a), Err(want), "{name}");
    }
}

#[test]
fn the_window_includes_its_bounds() {
    let loaded = fixtures();
    let approval = loaded.approval("ed25519");
    let key = approved(&approval.public_key);

    for now in [ISSUED + Duration::days(7), ISSUED - Duration::seconds(300)] {
        let v = Verifier { now, ..verifier(&loaded, &["ed25519"]) };

        assert_eq!(v.admits(&key, &approval.user_id, approval), Ok(()), "at {now}");
    }
}

#[test]
fn an_approval_issued_after_the_removal_still_counts() {
    let loaded = fixtures();
    let approval = loaded.approval("ed25519");
    let fingerprint = approved(&approval.public_key).fingerprint();
    let removed = |candidate: &str| (candidate == fingerprint).then_some(ISSUED - Duration::seconds(1));

    let v = Verifier { removed: Some(&removed), ..verifier(&loaded, &["ed25519"]) };

    assert_eq!(v.admits(&approved(&approval.public_key), &approval.user_id, approval), Ok(()));
}

#[test]
fn only_a_bare_admitted_key_is_read() {
    let loaded = fixtures();
    let ecdsa_body = &loaded.signer("ecdsa")["ecdsa-sha2-nistp256 ".len()..];
    let ed25519 = loaded.signer("ed25519");

    for line in [
        format!("{ed25519} comment"),
        format!(r#"command="true" {ed25519}"#),
        "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQC7".to_string(),
        "sk-ssh-ed25519@openssh.com AAAAGnNrLXNzaC1lZDI1NTE5QG9wZW5zc2guY29tAAAAIBq".to_string(),
        format!("ssh-ed25519 {ecdsa_body}"),
        format!("ecdsa-sha2-nistp384 {ecdsa_body}"),
        format!("{ed25519}\n"),
        format!("{ed25519}\x00"),
        format!("ssh-ed25519  {}", &ed25519["ssh-ed25519 ".len()..]),
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIA==".to_string(),
        String::new(),
    ] {
        assert_eq!(keys::parse_approved(&line), Err(Error::KeyRefused), "{line:?}");
    }

    for name in ["ed25519", "ecdsa", "other"] {
        let key = approved(loaded.signer(name));
        assert!(key.bare() == loaded.signer(name) && key.options.is_empty() && key.comment.is_empty(), "{name}: {key:?}");
    }
}

#[test]
fn the_server_id_follows_the_contract() {
    assert!(keys::valid_server_id("cm0k2x9q80000a1b2c3d4e5f6"));
    assert!(!keys::valid_server_id("srv_42") && !keys::valid_server_id(""));
}

#[test]
fn a_verifier_dates_in_utc_whatever_the_offset_of_now() {
    let loaded = fixtures();
    let approval = loaded.approval("ed25519");
    let now = (ISSUED + Duration::minutes(1)).to_offset(time::macros::offset!(+2));

    let v = Verifier { now, ..verifier(&loaded, &["ed25519"]) };

    assert_eq!(v.admits(&approved(&approval.public_key), &approval.user_id, approval), Ok(()));
}
