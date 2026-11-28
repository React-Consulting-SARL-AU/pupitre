use contract::{ErrorCode, SudoState};
use modtest::FakeSys;
use modules::Error;

use super::super::sudo::{SHADOW_PATH, SudoResult, set_sudo_password, sudo_password_hash};
use super::super::{FRAGMENT_PATH, Options, harden};
use super::{Case, context, hardened_machine, mutations, mutations_since, status_name, text};

const PASSWORD_HASH: &str =
    "$6$rounds=100000$Wq3vX8zYk1pL0sQe$PrJH1rPtYcXhyW28FJS0rQ7sq5jLB9mY/GZ8GL1MQMXesQF1UBBe.X8g.Z1cutPJzEeignRlhLB1GHAcUHivm.";
const LOCKED_SHADOW: &str = "root:*:20000:0:99999:7:::\ndev:!:20000:0:99999:7:::\n";

fn secured_machine() -> FakeSys {
    let fake = hardened_machine();
    let result = harden(&context(&fake, Options::default()));
    assert!(result.root_closed, "harden: {result:?}");

    let mut state = fake.lock();
    state.files.insert(sudo::BINARY.into(), b"pupitred".to_vec());
    state.modes.insert(sudo::BINARY.into(), 0o755);
    state.files.insert(sudo::PATH.into(), sudo::OPEN.as_bytes().to_vec());
    state.modes.insert(sudo::PATH.into(), 0o440);
    state.files.insert(SHADOW_PATH.into(), LOCKED_SHADOW.as_bytes().to_vec());
    drop(state);

    fake
}

fn set_password(fake: &FakeSys, hash: &str) -> (Result<SudoResult, Error>, Vec<String>) {
    let ctx = context(fake, Options::default());
    let result = set_sudo_password(&ctx, "dev", hash);

    let steps = ctx.events().into_iter().map(|event| format!("{}={}", event.step, status_name(event.status))).collect();

    assert!(!ctx.output().join("\n").contains(hash), "the hash reached the journal");

    (result, steps)
}

fn refusal(result: Result<SudoResult, Error>) -> protocol::Error {
    let err = result.expect_err("expected a refusal");

    match err.downcast::<protocol::Error>() {
        Ok(refused) => *refused,
        Err(other) => panic!("err = {other}"),
    }
}

fn sudoers(fake: &FakeSys) -> String {
    text(fake, sudo::PATH).unwrap_or_default()
}

#[test]
fn sudo_password_is_set_before_the_rule_is_restricted() {
    let fake = secured_machine();

    let (result, steps) = set_password(&fake, PASSWORD_HASH);
    let result = result.unwrap();

    contract::validate_value("HardenSudoResult", &result).unwrap();
    assert_eq!(result.sudo, SudoState::Password);
    assert_eq!(steps.join(" "), "check-sshd-passwords=ok check-agent-binary=ok set-password=ok restrict-sudo=ok");
    assert!(sudoers(&fake) == sudo::RESTRICTED && fake.lock().modes.get(sudo::PATH) == Some(&0o440), "sudoers = {:?}", sudoers(&fake));

    let state = fake.lock();
    let chpasswd = state.calls.iter().position(|cmd| cmd.argv[0] == "chpasswd");
    let visudo = state.calls.iter().position(|cmd| cmd.argv[0] == "visudo");
    let (Some(chpasswd), Some(visudo)) = (chpasswd, visudo) else {
        panic!("chpasswd at {chpasswd:?}, visudo at {visudo:?}:\n{}", state.commands().join("\n"));
    };
    assert!(visudo > chpasswd, "chpasswd at {chpasswd}, visudo at {visudo}");

    let call = &state.calls[chpasswd];
    assert!(
        call.argv.join(" ") == "chpasswd -e" && call.stdin == format!("dev:{PASSWORD_HASH}\n").into_bytes(),
        "chpasswd = {:?} with {:?}",
        call.argv,
        String::from_utf8_lossy(&call.stdin)
    );

    assert_eq!(state.calls[visudo].argv.join(" "), format!("visudo -c -f {}", sudo::CANDIDATE_PATH));
    assert!(!state.files.contains_key(sudo::CANDIDATE_PATH), "the candidate rule stayed in sudoers.d");
}

#[test]
fn sudo_password_replayed_changes_nothing() {
    let fake = secured_machine();
    set_password(&fake, PASSWORD_HASH).0.unwrap();

    fake.lock()
        .files
        .insert(SHADOW_PATH.into(), format!("root:*:20000:0:99999:7:::\ndev:{PASSWORD_HASH}:20000:0:99999:7:::\n").into_bytes());

    let before = mutations(&fake);
    let (result, steps) = set_password(&fake, PASSWORD_HASH);
    result.unwrap();

    assert_eq!(steps.join(" "), "check-sshd-passwords=ok check-agent-binary=ok set-password=skip restrict-sudo=skip");
    assert!(mutations_since(&fake, before).is_empty(), "replay wrote: {:?}", mutations_since(&fake, before));
}

#[test]
fn sudo_password_can_be_replaced() {
    let fake = secured_machine();
    fake.lock().files.insert(sudo::PATH.into(), sudo::RESTRICTED.as_bytes().to_vec());
    fake.lock().files.insert(SHADOW_PATH.into(), format!("dev:$6$old${}:20000:0:99999:7:::\n", "a".repeat(86)).into_bytes());

    let (result, steps) = set_password(&fake, PASSWORD_HASH);
    result.unwrap();

    assert_eq!(steps.join(" "), "check-sshd-passwords=ok check-agent-binary=ok set-password=ok restrict-sudo=skip");
}

#[test]
fn sudo_password_refused_while_ssh_takes_passwords() {
    let fake = secured_machine();
    fake.lock().files.remove(FRAGMENT_PATH);
    let before = mutations(&fake);

    let refused = refusal(set_password(&fake, PASSWORD_HASH).0);

    assert!(refused.code == ErrorCode::BadRequest && refused.message.contains("password"), "err = {refused:?}");
    assert!(
        mutations_since(&fake, before).is_empty() && sudoers(&fake) == sudo::OPEN,
        "a refusal touched the machine: {:?}",
        mutations_since(&fake, before)
    );
}

#[test]
fn sudo_password_refused_when_dev_could_replace_the_agent() {
    let cases: [Case; 7] = [
        ("binary owned by dev", |fake| {
            fake.lock().owners.insert(sudo::BINARY.into(), "dev:dev".into());
        }),
        ("binary writable", |fake| {
            fake.lock().modes.insert(sudo::BINARY.into(), 0o777);
        }),
        ("folder writable", |fake| {
            fake.lock().modes.insert("/usr/local/bin".into(), 0o777);
        }),
        ("folder owned by dev", |fake| {
            fake.lock().owners.insert("/usr/local".into(), "dev:dev".into());
        }),
        ("binary is a link", |fake| {
            fake.lock().links.insert(sudo::BINARY.into(), "/home/dev/pupitred".into());
        }),
        ("binary missing", |fake| {
            fake.lock().files.remove(sudo::BINARY);
        }),
        ("group may write in it", |fake| {
            fake.lock().modes.insert(sudo::BINARY.into(), 0o775);
        }),
    ];

    for (name, spoil) in cases {
        let fake = secured_machine();
        spoil(&fake);
        let before = mutations(&fake);

        let refused = refusal(set_password(&fake, PASSWORD_HASH).0);

        assert_eq!(refused.code, ErrorCode::Internal, "{name}: err = {refused:?}");
        assert!(mutations_since(&fake, before).is_empty(), "{name}: a refusal touched the machine: {:?}", mutations_since(&fake, before));
    }
}

#[test]
fn sudo_rule_refused_by_visudo_stays_out() {
    let fake = secured_machine();
    fake.lock().failures.insert("visudo".into(), "parse error in /etc/sudoers.d/.90-dev.pupitre near line 1".into());

    let (result, steps) = set_password(&fake, PASSWORD_HASH);

    assert!(result.is_err(), "a rule visudo refuses was installed");
    assert_eq!(sudoers(&fake), sudo::OPEN);
    assert!(text(&fake, sudo::CANDIDATE_PATH).is_none(), "the refused candidate stayed in sudoers.d");
    assert!(steps.iter().any(|step| step == "restrict-sudo=fail"), "steps = {steps:?}");
}

#[test]
fn the_secret_line_carries_a_crypt_hash_and_nothing_else() {
    let line = format!(r#"{{"password_hash":"{PASSWORD_HASH}"}}"#);
    assert_eq!(sudo_password_hash(&line).unwrap(), PASSWORD_HASH);

    for line in [
        r#"{"password_hash":"k7mp-q2xw-9hdt-3vzc-u8fa-6rne"}"#.to_string(),
        format!(r#"{{"password_hash":"{PASSWORD_HASH}\nroot:$6$x${}"}}"#, "a".repeat(86)),
        format!(r#"{{"password_hash":"{PASSWORD_HASH}:0:0"}}"#),
        format!(r#"{{"password_hash":"{PASSWORD_HASH}","user":"root"}}"#),
        "{}".to_string(),
        "not json".to_string(),
    ] {
        let Err(refused) = sudo_password_hash(&line) else {
            panic!("{line}: accepted");
        };

        assert_eq!(refused.code, ErrorCode::BadRequest, "{line}: refusal = {refused:?}");

        let said = format!("{}{}", refused.message, refused.fix);
        assert!(!said.contains("k7mp") && !said.contains("PrJH1"), "the refusal repeats the value: {}", refused.message);
    }
}

#[test]
fn a_failed_password_leaves_the_rule_open() {
    let fake = secured_machine();
    fake.lock().failures.insert("chpasswd".into(), "chpasswd: (user dev) pam_chauthtok() failed".into());

    let (result, _) = set_password(&fake, PASSWORD_HASH);

    assert!(result.is_err(), "chpasswd failed and the command went on");
    assert_eq!(sudoers(&fake), sudo::OPEN, "the rule was restricted without a password");
}
