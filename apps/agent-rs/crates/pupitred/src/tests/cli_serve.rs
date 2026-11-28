use super::{HELLO, Setup, decode_response, error_code, serve_lines};
use crate::serve_mode;

fn arguments(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| arg.to_string()).collect()
}

#[test]
fn serve_is_limited_unless_privileged_is_asked() {
    assert_eq!(serve_mode(&arguments(&[])), Some(true), "the line sudo runs without a password");
    assert_eq!(serve_mode(&arguments(&["--privileged"])), Some(false), "the line the password opens");
}

#[test]
fn serve_refuses_any_other_argument() {
    for args in [&["--root"][..], &["--privileged", "--privileged"], &["privileged"], &["--privileged=true"]] {
        let setup = Setup::new();

        let ran = setup.run_with(&[&["serve"], args].concat(), format!("{HELLO}\n").as_bytes());
        assert!(ran.code == 2 && ran.stdout.is_empty(), "serve {args:?}: exit {}, stdout {}", ran.code, ran.stdout);
    }
}

#[test]
fn the_limited_session_refuses_to_trust_a_key() {
    let setup = Setup::new();
    let cli = setup.cli();

    let lines = serve_lines(
        &cli.new_server(&cli.new_engine(), true),
        &[
            HELLO,
            r#"{"id":2,"cmd":"keys.trust","params":{"public_key":"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl"}}"#,
            r#"{"id":3,"cmd":"snapshot"}"#,
        ],
    );

    assert_eq!(error_code(&lines[1]), "privilege_required", "keys.trust = {}", lines[1]);
    assert_eq!(decode_response(&lines[2])["ok"], true, "snapshot = {}", lines[2]);

    for path in setup.fake.lock().files.keys() {
        assert!(!path.contains("signers"), "a signer was written: {path}");
    }
}
