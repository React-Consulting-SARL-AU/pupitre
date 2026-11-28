use keys::{Error, Target, Trust};
use sys::fake::{FakeSys, SysContext};

use crate::support::{ISSUED, approved, fixtures};

#[test]
fn a_public_key_is_read_with_its_comment_dropped() {
    let loaded = fixtures();

    let key = keys::parse_public(&format!("  {} jordan@new-laptop\n", loaded.signer("ecdsa"))).unwrap();
    assert!(key.bare() == loaded.signer("ecdsa") && key.comment.is_empty(), "{key:?}");

    for line in [
        format!("no-pty {}", loaded.signer("ed25519")),
        format!("{}\n{}", loaded.signer("ed25519"), loaded.signer("other")),
        "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQC7 old".to_string(),
        "ssh-ed25519".to_string(),
        String::new(),
    ] {
        assert_eq!(keys::parse_public(&line), Err(Error::KeyRefused), "{line:?}");
    }
}

#[test]
fn reset_leaves_one_key_in_the_block_and_in_the_trust() {
    let loaded = fixtures();
    let fake = FakeSys::new();
    let ctx = SysContext::new(&fake);

    fake.lock().files.insert(
        keys::DEFAULT_PATH.into(),
        b"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFYbYqYFCzS+wnaB9G7NkFuFRPlBRbxJqcVJ0m8OvXKp own\n".to_vec(),
    );
    keys::sync(
        &ctx,
        &Target { path: keys::DEFAULT_PATH.into(), owner: String::new() },
        &[approved(loaded.signer("ed25519")), approved(loaded.signer("other"))],
    )
    .unwrap();

    let mut trust = Trust::default();
    trust.add(&approved(loaded.signer("ed25519")), keys::VIA_ONBOARDING, ISSUED);
    trust.drop(&approved(loaded.signer("ed25519")).fingerprint(), ISSUED);
    trust.save(&ctx, keys::DEFAULT_SIGNERS_PATH, ISSUED).unwrap();

    let fresh = approved(loaded.signer("ecdsa"));
    keys::reset(&ctx, &Target { path: keys::DEFAULT_PATH.into(), owner: "dev".into() }, keys::DEFAULT_SIGNERS_PATH, &fresh, ISSUED)
        .unwrap();

    let listed = keys::listed(&ctx, keys::DEFAULT_PATH);
    assert!(listed.len() == 1 && listed[0].bare() == fresh.bare(), "block = {listed:?}");

    {
        let state = fake.lock();
        let written = String::from_utf8_lossy(&state.files[keys::DEFAULT_PATH]).into_owned();
        assert!(written.contains(" own\n"), "a line outside the block moved:\n{written}");
        assert_eq!(state.owners.get(keys::DEFAULT_PATH).map(String::as_str), Some("dev:dev"));
        assert_eq!(state.modes.get(keys::DEFAULT_PATH), Some(&0o600));
    }

    let after = keys::load_trust(&fake, keys::DEFAULT_SIGNERS_PATH).unwrap();
    assert!(after.signers.len() == 1 && after.signers[0].via == keys::VIA_RESET, "trust = {after:?}");
    assert!(after.removed.is_empty() && after.trusts(&fresh.fingerprint()), "trust = {after:?}");
}
