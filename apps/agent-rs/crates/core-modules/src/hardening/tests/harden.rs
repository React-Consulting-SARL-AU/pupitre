use modtest::{FakeSys, UnitState};

use super::super::{FRAGMENT_PATH, Options, PREPARED_PATH, fragment, harden};
use super::{
    AUTHORIZED_KEYS_PATH, Case, DEV_KEY, commands, context, events, hardened_machine, machine, mutations, mutations_since, restarts, run,
    text,
};

const CLOSED_STEPS: &str =
    "protect-links=skip check-authorized-keys=ok write-sshd-fragment=ok validate-sshd-config=ok reload-sshd=ok confirm-sshd-config=ok";

#[test]
fn harden_without_key_keeps_root_and_changes_nothing() {
    let fake = hardened_machine();
    fake.lock().files.remove(AUTHORIZED_KEYS_PATH);
    let before = mutations(&fake);

    let (result, steps) = events(&fake, Options::default());

    assert!(
        !result.root_closed && result.next_user == "root" && result.reason.contains("no key in /home/dev/.ssh/authorized_keys"),
        "result = {result:?}"
    );
    assert_eq!(steps.join(" "), "protect-links=skip check-authorized-keys=ok");
    assert!(mutations_since(&fake, before).is_empty(), "mutations = {:?}", mutations_since(&fake, before));
    assert!(text(&fake, FRAGMENT_PATH).is_none(), "fragment written without a key");
}

#[test]
fn harden_with_malformed_key_keeps_root() {
    let fake = hardened_machine();
    fake.lock()
        .files
        .insert(AUTHORIZED_KEYS_PATH.into(), b"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILykUfO8a7 truncated\nnot a key\n".to_vec());
    let before = mutations(&fake);

    let (result, _) = events(&fake, Options::default());

    assert!(
        !result.root_closed && result.reason.contains("no well-formed key") && result.reason.contains("2 unreadable line(s)"),
        "result = {result:?}"
    );
    assert!(mutations_since(&fake, before).is_empty(), "mutations = {:?}", mutations_since(&fake, before));
}

#[test]
fn harden_without_user_keeps_root() {
    let fake = hardened_machine();
    fake.lock().users.remove("dev");

    let (result, _) = events(&fake, Options::default());

    assert!(!result.root_closed && result.reason.contains("the user dev does not exist"), "result = {result:?}");
}

#[test]
fn harden_closes_root_then_replays_without_writing() {
    let fake = hardened_machine();

    let (result, steps) = events(&fake, Options::default());

    assert!(result.root_closed && !result.root_kept && result.next_user == "dev" && result.reason.is_empty(), "result = {result:?}");
    assert_eq!(steps.join(" "), CLOSED_STEPS);
    assert_eq!(text(&fake, FRAGMENT_PATH), Some(fragment(Options::default())));
    assert_eq!(fake.lock().modes.get(FRAGMENT_PATH), Some(&0o644));

    let commands = commands(&fake);
    for want in ["sshd -t", "systemctl daemon-reload", "systemctl reload ssh"] {
        assert!(commands.contains(want), "command {want:?} not run:\n{commands}");
    }

    assert_eq!(restarts(&fake, "ssh"), 1, "ssh reloads");

    let before = mutations(&fake);
    let (result, steps) = events(&fake, Options::default());

    assert!(result.root_closed, "replay: result {result:?}");
    assert_eq!(steps.join(" "), "protect-links=skip check-authorized-keys=ok write-sshd-fragment=skip");
    assert!(
        mutations_since(&fake, before).is_empty() && restarts(&fake, "ssh") == 1,
        "replay mutations {:?}",
        mutations_since(&fake, before)
    );
}

#[test]
fn harden_uses_the_prepared_fragment_and_restarts_the_socket_for_443() {
    let fake = FakeSys::new();
    let mut state = fake.lock();
    state.users.insert("dev".into(), "/home/dev".into());
    state.units.insert("ssh.socket".into(), UnitState::Active);
    state.units.insert("ssh.service".into(), UnitState::Active);
    state.files.insert(AUTHORIZED_KEYS_PATH.into(), format!("{DEV_KEY}\n").into_bytes());
    drop(state);

    let ssh_443 = Options { ssh_443: true, ..Options::default() };
    run(&context(&fake, ssh_443));

    let (result, _) = events(&fake, ssh_443);

    let live = text(&fake, FRAGMENT_PATH).unwrap_or_default();
    assert!(result.root_closed && live.ends_with("Port 22\nPort 443\n"), "result {result:?}, fragment {live:?}");

    let commands = commands(&fake);
    assert!(
        commands.contains("systemctl restart ssh.socket ssh.service") && !commands.contains("systemctl reload ssh"),
        "socket-activated sshd must restart socket and service:\n{commands}"
    );
}

#[test]
fn invalid_sshd_config_is_reverted_and_root_stays() {
    let fake = hardened_machine();
    fake.lock().fail_program("sshd", "/etc/ssh/sshd_config.d/10-pupitre.conf: line 5: Bad configuration option: AllowUsers");
    let before = mutations(&fake);

    let (result, steps) = events(&fake, Options::default());

    assert!(
        !result.root_closed
            && result.next_user == "root"
            && result.reason.contains("the sshd configuration is invalid, the fragment was removed")
            && result.reason.contains("Bad configuration option"),
        "result = {result:?}"
    );
    assert_eq!(
        steps.join(" "),
        "protect-links=skip check-authorized-keys=ok write-sshd-fragment=ok validate-sshd-config=fail revert-sshd-fragment=ok"
    );
    assert!(text(&fake, FRAGMENT_PATH).is_none() && restarts(&fake, "ssh") == 0, "fragment must be gone and sshd untouched");
    assert_eq!(mutations_since(&fake, before).join(" / "), format!("write {FRAGMENT_PATH} / remove {FRAGMENT_PATH}"));
}

#[test]
fn invalid_config_restores_the_previous_fragment() {
    let fake = hardened_machine();
    harden(&context(&fake, Options::default()));
    fake.lock().files.insert(PREPARED_PATH.into(), fragment(Options { ssh_443: true, ..Options::default() }).into_bytes());
    fake.lock().fail_program("sshd", "Port: bad port number");

    let (result, steps) = events(&fake, Options { ssh_443: true, ..Options::default() });

    assert!(!result.root_closed && text(&fake, FRAGMENT_PATH) == Some(fragment(Options::default())), "result {result:?}");
    assert_eq!(steps.last().map(String::as_str), Some("revert-sshd-fragment=ok"), "steps = {steps:?}");
}

#[test]
fn reload_failure_is_reverted_and_root_stays() {
    let fake = hardened_machine();
    fake.lock().units.remove("ssh");

    let (result, steps) = events(&fake, Options::default());

    assert!(
        !result.root_closed && result.reason.contains("reloading sshd failed") && result.reason.contains("could not be reloaded either"),
        "result = {result:?}"
    );
    assert_eq!(steps[steps.len() - 3..].join(" "), "reload-sshd=fail revert-sshd-fragment=ok restore-sshd=ok");
    assert!(text(&fake, FRAGMENT_PATH).is_none(), "fragment must be removed when sshd cannot reload");
}

#[test]
fn reload_failure_reloads_sshd_on_the_previous_fragment() {
    let fake = hardened_machine();
    fake.lock().fail_once("systemctl", "Job for ssh.service failed because the control process exited with error code.");

    let (result, steps) = events(&fake, Options::default());

    assert!(
        !result.root_closed && result.reason.contains("sshd reloaded on the previous configuration") && !result.reason.contains("either"),
        "result = {result:?}"
    );
    assert_eq!(steps[steps.len() - 3..].join(" "), "reload-sshd=fail revert-sshd-fragment=ok restore-sshd=ok");
    assert!(
        text(&fake, FRAGMENT_PATH).is_none() && restarts(&fake, "ssh") == 1,
        "sshd must be reloaded once the fragment is reverted: {} reload(s)",
        restarts(&fake, "ssh")
    );
}

#[test]
fn keep_root_applies_the_fragment_and_leaves_root_a_way_in() {
    let keep = Options { keep_root: true, ..Options::default() };
    let fake = machine(keep);

    let (result, steps) = events(&fake, keep);

    assert!(!result.root_closed && result.root_kept && result.next_user == "dev" && result.reason.is_empty(), "result = {result:?}");
    assert_eq!(steps.join(" "), CLOSED_STEPS);

    let live = text(&fake, FRAGMENT_PATH).unwrap_or_default();
    for want in ["PermitRootLogin prohibit-password\n", "AllowUsers dev root\n", "PasswordAuthentication no\n"] {
        assert!(live.contains(want), "fragment = {live:?}, misses {want:?}");
    }

    let (result, steps) = events(&fake, keep);

    assert!(!result.root_closed && result.root_kept, "replay: result {result:?}");
    assert_eq!(steps.join(" "), "protect-links=skip check-authorized-keys=ok write-sshd-fragment=skip");
}

#[test]
fn keep_root_still_needs_a_key_on_dev() {
    let keep = Options { keep_root: true, ..Options::default() };
    let fake = machine(keep);
    fake.lock().files.remove(AUTHORIZED_KEYS_PATH);

    let (result, _) = events(&fake, keep);

    assert!(
        !result.root_closed
            && !result.root_kept
            && result.next_user == "root"
            && result.reason.contains("no key in /home/dev/.ssh/authorized_keys"),
        "result = {result:?}"
    );
}

#[test]
fn harden_confirms_the_effective_configuration_after_reload() {
    let fake = hardened_machine();

    let (_, steps) = events(&fake, Options::default());

    assert_eq!(steps.join(" "), CLOSED_STEPS);
    assert!(commands(&fake).contains("sshd -T -C user=dev"), "the effective configuration must be read back:\n{}", commands(&fake));
}

#[test]
fn harden_reverts_when_sshd_ignores_the_fragment() {
    let fake = hardened_machine();
    fake.lock().files.insert("/etc/ssh/sshd_config".into(), b"PermitRootLogin yes\n".to_vec());

    let (result, steps) = events(&fake, Options::default());

    assert!(
        !result.root_closed && result.next_user == "root" && result.reason.contains("Include /etc/ssh/sshd_config.d/*.conf"),
        "result = {result:?}"
    );
    assert_eq!(steps[steps.len() - 3..].join(" "), "confirm-sshd-config=fail revert-sshd-fragment=ok restore-sshd=ok");
    assert!(text(&fake, FRAGMENT_PATH).is_none(), "a fragment sshd does not read must not stay, or the next harden would call root closed");
}

#[test]
fn harden_refuses_a_key_directory_sshd_would_not_trust() {
    let cases: [Case; 3] = [
        ("owned by another user", |fake| {
            fake.lock().owners.insert("/home/dev/.ssh".into(), "www-data:www-data".into());
        }),
        ("group writable", |fake| {
            fake.lock().modes.insert("/home/dev/.ssh".into(), 0o770);
        }),
        ("keys owned by another", |fake| {
            fake.lock().owners.insert(AUTHORIZED_KEYS_PATH.into(), "www-data:www-data".into());
        }),
    ];

    for (name, prepare) in cases {
        let fake = hardened_machine();
        prepare(&fake);
        let before = mutations(&fake);

        let (result, _) = events(&fake, Options::default());

        assert!(!result.root_closed && result.next_user == "root" && result.reason.contains("StrictModes"), "{name}: result = {result:?}");
        assert!(mutations_since(&fake, before).is_empty(), "{name}: mutations = {:?}", mutations_since(&fake, before));
    }
}
