use selfupdate::DEFAULT_BINARY_PATH;

use super::{Setup, error_code};

const PUSHED_HELLO: &str = "{\"id\":1,\"ok\":true,\"result\":{\"agent_version\":\"1.1.0\",\"protocol\":3,\"license\":\"restricted\",\"capabilities\":[\"hello\"]}}\n";
const OLD_AGENT: &[u8] = b"\x7fELF ancien agent";

fn with_an_agent() -> Setup {
    let setup = Setup::new();
    setup.put(DEFAULT_BINARY_PATH, OLD_AGENT);
    setup.fake.lock().replies.insert(format!("{DEFAULT_BINARY_PATH} serve"), PUSHED_HELLO.to_string());

    setup
}

fn pushed_with(header: &str, binary: &[u8]) -> Vec<u8> {
    [format!("{header}\n").as_bytes(), binary].concat()
}

fn placed(setup: &Setup) -> Vec<u8> {
    setup.fake.lock().files.get(DEFAULT_BINARY_PATH).cloned().unwrap_or_default()
}

#[test]
fn binary_install_places_the_pushed_agent_and_prints_its_digest() {
    let setup = with_an_agent();
    let pushed = b"\x7fELF nouvel agent";

    let ran = setup.run_with(&["binary", "install", "--privileged"], &pushed_with(r#"{"version":"1.1.0"}"#, pushed));
    assert_eq!(ran.code, 0, "{}", ran.stderr);

    assert_eq!(ran.stdout, format!("{}  {DEFAULT_BINARY_PATH}\n", selfupdate::fingerprint(pushed)));
    assert_eq!(placed(&setup), pushed);
}

/// Exit 2 means a wrong command line, which the app reads as an agent too old to know the command.
#[test]
fn binary_install_says_what_it_needs_before_reading_anything() {
    for args in [
        &["binary"][..],
        &["binary", "install", "--version=1.1.0"],
        &["binary", "install", "--signature=AAAA"],
        &["binary", "install", "--force"],
        &["binary", "install", "--allow-downgrade", "--allow-downgrade"],
        &["binary", "remove"],
    ] {
        let ran = Setup::new().run_with(args, &pushed_with(r#"{"version":"1.1.0"}"#, b"\x7fELF"));

        assert!(ran.code == 2 && ran.stdout.is_empty(), "{args:?}: exit {}, stdout {}", ran.code, ran.stdout);
    }
}

/// A test binary carries no release key, like a build of the repository.
#[test]
fn an_unsigned_binary_is_placed_only_on_the_privileged_path() {
    for args in [&["binary", "install"][..], &["binary", "install", "--privileged"]] {
        let setup = with_an_agent();
        let pushed = "\x7fELF agent du dépôt".as_bytes();

        let ran = setup.run_with(args, &pushed_with(r#"{"version":"1.1.0"}"#, pushed));

        if args.len() == 3 {
            assert!(ran.code == 0 && placed(&setup) == pushed, "{args:?}: exit {}, stderr {}", ran.code, ran.stderr);
        } else {
            assert!(
                ran.code == 1 && ran.stderr.contains("--privileged") && placed(&setup) == OLD_AGENT,
                "{args:?} placed an unsigned binary without the password: exit {}, stderr {}",
                ran.code,
                ran.stderr
            );
        }
    }
}

#[test]
fn binary_install_reads_what_the_signature_covers_on_its_first_line() {
    for (name, header) in [
        ("no header line", ""),
        ("no version", r#"{"signature":"AAAA"}"#),
        ("an unknown field", r#"{"version":"1.1.0","allow_downgrade":true}"#),
        ("not json", "version=1.1.0"),
        ("a version with space", r#"{"version":"1.1.0 --allow-downgrade"}"#),
    ] {
        let setup = with_an_agent();

        let input = if header.is_empty() { b"\x7fELF nouvel agent".to_vec() } else { pushed_with(header, b"\x7fELF nouvel agent") };

        let ran = setup.run_with(&["binary", "install"], &input);
        assert!(
            ran.code == 1 && ran.stdout.is_empty() && !ran.stderr.is_empty(),
            "{name}: exit {}, stdout {}, stderr {}",
            ran.code,
            ran.stdout,
            ran.stderr
        );

        assert_eq!(placed(&setup), OLD_AGENT, "{name}: the agent was replaced");
    }
}

#[test]
fn an_unknown_header_field_is_named_as_go_names_it() {
    let ran = with_an_agent().run_with(&["binary", "install"], &pushed_with(r#"{"Version":"1.1.0","force":1}"#, b"\x7fELF"));

    assert!(ran.stderr.contains(r#"json: unknown field "force""#), "stderr = {}", ran.stderr);
}

#[test]
fn harden_sudo_takes_its_hash_on_the_secret_line() {
    let setup = Setup::new();

    let lines = setup.serve_on(&[
        r#"{"id":1,"cmd":"hello","params":{"app_version":"0.2.0","protocol":3}}"#,
        r#"{"id":2,"cmd":"harden.sudo","params":{"user":"dev","secrets_stdin":true}}"#,
        r#"{"password_hash":"k7mp-q2xw-9hdt-3vzc-u8fa-6rne"}"#,
    ]);

    assert_eq!(error_code(lines.last().unwrap()), "bad_request", "harden.sudo: {}", lines.last().unwrap());

    let journal = std::fs::read_to_string(setup.path("pupitre.log")).unwrap_or_default();
    assert!(!lines.join("\n").contains("k7mp") && !journal.contains("k7mp"), "the refused value was repeated");

    assert!(setup.fake.lock().calls.iter().all(|call| call.argv[0] != "chpasswd"), "chpasswd ran on a refused line");
}

#[test]
fn binary_install_refusal_is_not_a_usage_error() {
    let setup = with_an_agent();

    let ran = setup.run_with(&["binary", "install"], b"{\"version\":\"1.1.0\"}\n");
    assert!(
        ran.code == 1 && ran.stdout.is_empty() && !ran.stderr.is_empty(),
        "exit {}, stdout {}, stderr {}",
        ran.code,
        ran.stdout,
        ran.stderr
    );

    assert_eq!(placed(&setup), OLD_AGENT, "an empty push replaced the agent");
}
