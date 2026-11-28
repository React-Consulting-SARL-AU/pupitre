use super::Setup;

pub(crate) const RECOVERY_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIIIpnKVP1oHEgOAeBppA7YR+8vwKg5ylIyTLxWKT7IaS";
pub(crate) const LOST_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIENlOFb5hxF0oFkVQCgkbg4qecOj0Pcmp6swLrfuSE31";
pub(crate) const CLIENT_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFYbYqYFCzS+wnaB9G7NkFuFRPlBRbxJqcVJ0m8OvXKp own";

fn setup_keys(uid: u32) -> Setup {
    let setup = Setup::new();
    setup.set_euid(uid);

    setup.put(
        keys::DEFAULT_PATH,
        format!("{CLIENT_KEY}\n# >>> pupitre keys >>>\n{LOST_KEY} jordan@lost\n# <<< pupitre keys <<<\n").as_bytes(),
    );
    setup.put(
        keys::DEFAULT_SIGNERS_PATH,
        format!(
            r#"{{"signers":[{{"public_key":"{LOST_KEY}","via":"onboarding","since":"2026-09-20T10:00:00Z"}}],"removed":[{{"fingerprint":"SHA256:x","at":"2026-09-24T10:00:00Z"}}]}}"#
        )
        .as_bytes(),
    );

    setup
}

fn authorized(setup: &Setup) -> String {
    setup.file(keys::DEFAULT_PATH).unwrap_or_default()
}

#[test]
fn keys_reset_leaves_the_one_key_it_is_given() {
    let setup = setup_keys(0);

    let ran = setup.run(&["keys", "reset", "--key", &format!("{RECOVERY_KEY} jordan@new-laptop")]);
    assert_eq!(ran.code, 0, "stderr = {}", ran.stderr);

    let written = authorized(&setup);
    assert!(
        written.contains(&format!("{RECOVERY_KEY}\n"))
            && !written.contains(LOST_KEY)
            && !written.contains("new-laptop")
            && written.starts_with(&format!("{CLIENT_KEY}\n")),
        "authorized_keys:\n{written}"
    );

    {
        let state = setup.fake.lock();
        assert_eq!(state.owners.get(keys::DEFAULT_PATH).map(String::as_str), Some("dev:dev"));
        assert_eq!(state.modes.get(keys::DEFAULT_PATH), Some(&0o600));
    }

    let trust = keys::load_trust(&setup.fake, keys::DEFAULT_SIGNERS_PATH).unwrap();
    let recovered = keys::parse_approved(RECOVERY_KEY).unwrap();
    assert!(
        trust.signers.len() == 1
            && trust.signers[0].via == keys::VIA_RESET
            && trust.removed.is_empty()
            && trust.trusts(&recovered.fingerprint()),
        "trust = {trust:?}"
    );

    assert!(ran.stdout.contains(&recovered.fingerprint()) && ran.stdout.contains("onboarding"), "stdout = {}", ran.stdout);

    let lines = setup.serve_on(&[
        r#"{"id":1,"cmd":"hello","params":{"app_version":"0.2.0","protocol":3}}"#,
        r#"{"id":2,"cmd":"keys.list","params":{}}"#,
    ]);
    let listed = lines.last().unwrap();
    assert!(listed.contains(r#""signer":true"#) && listed.contains(&recovered.fingerprint()), "keys.list = {listed}");
}

#[test]
fn keys_reset_reads_a_pub_file() {
    let setup = setup_keys(0);
    setup.put("/root/new-laptop.pub", format!("{RECOVERY_KEY} jordan@new-laptop\n").as_bytes());

    let ran = setup.run(&["keys", "reset", "--key=/root/new-laptop.pub"]);
    assert_eq!(ran.code, 0, "stderr = {}", ran.stderr);

    assert!(authorized(&setup).contains(&format!("{RECOVERY_KEY}\n")), "authorized_keys:\n{}", authorized(&setup));
}

#[test]
fn keys_reset_refuses_without_root() {
    let setup = setup_keys(1000);
    let before = authorized(&setup);

    let ran = setup.run(&["keys", "reset", "--key", RECOVERY_KEY]);
    assert!(ran.code == 1 && ran.stderr.contains("sudo pupitred keys reset"), "code = {}, stderr = {}", ran.code, ran.stderr);

    assert_eq!(authorized(&setup), before, "a refused reset wrote the block");
}

#[test]
fn keys_reset_refuses_what_cannot_open_the_server() {
    let setup = setup_keys(0);
    let before = authorized(&setup);

    for offered in ["ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQC7 old", &format!(r#"command="/bin/sh" {RECOVERY_KEY}"#), "/root/absent.pub"] {
        let ran = setup.run(&["keys", "reset", "--key", offered]);
        assert!(ran.code == 1 && !ran.stderr.is_empty(), "{offered}: code = {}, stderr = {}", ran.code, ran.stderr);
    }

    assert_eq!(authorized(&setup), before, "a refused key reached the block");
}

#[test]
fn keys_reset_says_how_it_is_used() {
    let setup = setup_keys(0);

    for args in [
        &["keys"][..],
        &["keys", "list"],
        &["keys", "reset"],
        &["keys", "reset", "--key"],
        &["keys", "reset", "--force", "--key", RECOVERY_KEY],
    ] {
        let ran = setup.run(args);
        assert!(
            ran.code == 2 && ran.stderr.contains("usage: sudo pupitred keys reset"),
            "{args:?}: code = {}, stderr = {}",
            ran.code,
            ran.stderr
        );
    }
}
