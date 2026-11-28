use contract::{ServiceState, StepStatus};
use modtest::{FakeSys, UnitState};
use modules::Module as _;
use sys::ufw;

use super::super::module::{JAIL_PATH, JAIL_UNIT, jail};
use super::super::{FRAGMENT_PATH, ID, Module, Options, PACKAGES, PREPARED_PATH, fragment, harden};
use super::{commands, context, hardened_machine, machine, mutations, mutations_since, restarts, rules, run, statuses, text};

fn ssh_active() -> FakeSys {
    let fake = FakeSys::new();
    fake.lock().units.insert("ssh".into(), UnitState::Active);

    fake
}

#[test]
fn install_on_a_bare_machine() {
    let fake = FakeSys::new();
    let ctx = context(&fake, Options::default());

    run(&ctx);

    for pkg in PACKAGES {
        assert!(fake.lock().packages.get(pkg).is_some_and(|version| !version.is_empty()), "{pkg} not installed");
    }

    let firewall = fake.lock().firewall.clone();
    assert!(
        firewall.active && firewall.incoming == "deny" && firewall.outgoing == "allow" && firewall.rules.join(",") == "22/tcp",
        "firewall = {firewall:?}"
    );

    let jailed = text(&fake, JAIL_PATH).unwrap_or_default();
    assert!(
        jailed == jail(&[22]) && jailed.contains("port = 22\n") && fake.lock().units.get(JAIL_UNIT) == Some(&UnitState::Active),
        "jail = {jailed:?}"
    );

    assert!(
        text(&fake, PREPARED_PATH) == Some(fragment(Options::default())) && fake.lock().modes.get(PREPARED_PATH) == Some(&0o600),
        "prepared fragment = {:?}",
        text(&fake, PREPARED_PATH)
    );
    assert!(text(&fake, FRAGMENT_PATH).is_none(), "install must never touch sshd: that is harden's job");

    for line in fragment(Options::default()).split('\n') {
        assert!(!line.starts_with("Port"), "no Port line without ssh_443: {line:?}");
    }

    let status = Module.status(&ctx).unwrap();
    assert!(
        status.installed && status.configured && status.state == ServiceState::Running && status.unit == JAIL_UNIT,
        "status = {status:?}"
    );

    contract::validate_value("ServiceStatusResult", &status.service(&super::super::manifest::manifest())).unwrap();
}

#[test]
fn replay_on_an_installed_machine_changes_nothing() {
    let fake = FakeSys::new();
    run(&context(&fake, Options::default()));

    let before = mutations(&fake);
    let ctx = context(&fake, Options::default());
    run(&ctx);

    for (step, status) in statuses(&ctx) {
        assert_eq!(status, StepStatus::Skip, "replay: {step}");
    }

    assert!(
        mutations_since(&fake, before).is_empty() && restarts(&fake, JAIL_UNIT) == 0,
        "replay touched the machine: {:?}",
        mutations_since(&fake, before)
    );
}

#[test]
fn ssh_443_opens_the_port_and_toggling_back_closes_it() {
    let fake = FakeSys::new();
    run(&context(&fake, Options { ssh_443: true, ..Options::default() }));

    assert_eq!(rules(&fake), "22/tcp,443/tcp");

    let jailed = text(&fake, JAIL_PATH).unwrap_or_default();
    let prepared = text(&fake, PREPARED_PATH).unwrap_or_default();
    assert!(jailed.contains("port = 22,443\n") && prepared.ends_with("Port 22\nPort 443\n"), "jail = {jailed:?}, fragment = {prepared:?}");

    let ctx = context(&fake, Options::default());
    run(&ctx);

    assert!(
        rules(&fake) == "22/tcp" && restarts(&fake, JAIL_UNIT) == 1,
        "443 must be closed again and the jail reloaded: {}, {} reload(s)",
        rules(&fake),
        restarts(&fake, JAIL_UNIT)
    );
    assert!(
        statuses(&ctx)["enable-fail2ban"] == StepStatus::Ok && !text(&fake, PREPARED_PATH).unwrap_or_default().contains("443"),
        "events = {:?}",
        statuses(&ctx)
    );
}

#[test]
fn keep_root_prepares_a_fragment_that_lets_root_back_in_by_key() {
    let fake = FakeSys::new();
    run(&context(&fake, Options { keep_root: true, ..Options::default() }));

    let prepared = text(&fake, PREPARED_PATH).unwrap_or_default();
    assert!(
        prepared.contains("PermitRootLogin prohibit-password\n") && prepared.contains("AllowUsers dev root\n"),
        "prepared fragment = {prepared:?}"
    );
    assert!(!prepared.contains("PasswordAuthentication yes"), "keeping root never reopens passwords: {prepared:?}");

    run(&context(&fake, Options::default()));

    let prepared = text(&fake, PREPARED_PATH).unwrap_or_default();
    assert!(prepared.contains("PermitRootLogin no\n"), "turning the option off must close root again: {prepared:?}");
}

#[test]
fn failed_package_reports_replay() {
    let fake = FakeSys::new();
    fake.lock().fail_package("fail2ban", "E: Unable to locate package fail2ban");
    let ctx = context(&fake, Options::default());

    Module.install(&ctx).unwrap_err();

    let last = ctx.events().pop().unwrap();
    assert!(last.status == StepStatus::Fail && last.replay == format!("sudo pupitred install --only={ID}"), "unexpected event: {last:?}");
}

#[test]
fn uninstall_reverts_what_the_module_did() {
    let fake = ssh_active();
    run(&context(&fake, Options::default()));
    fake.lock().files.insert(FRAGMENT_PATH.into(), fragment(Options::default()).into_bytes());

    Module.uninstall(&context(&fake, Options::default())).unwrap();

    for path in [FRAGMENT_PATH, PREPARED_PATH, JAIL_PATH] {
        assert!(text(&fake, path).is_none(), "{path} still present");
    }

    let state = fake.lock();
    assert!(
        !state.firewall.active
            && state.restarts.get("ssh") == Some(&1)
            && state.packages.get("ufw").is_some_and(|version| !version.is_empty()),
        "firewall {:?}, ssh reloads {:?}, ufw package {:?}",
        state.firewall,
        state.restarts.get("ssh"),
        state.packages.get("ufw")
    );
}

#[test]
fn uninstall_validates_sshd_before_reloading() {
    let fake = ssh_active();
    run(&context(&fake, Options::default()));
    fake.lock().files.insert(FRAGMENT_PATH.into(), fragment(Options::default()).into_bytes());
    fake.lock().fail_program("sshd", "/etc/ssh/sshd_config: line 12: Bad configuration option: Foo");

    let refused = Module.uninstall(&context(&fake, Options::default())).unwrap_err();

    assert!(refused.to_string().contains("reopen-sshd"), "uninstall = {refused}, want reopen-sshd to fail on sshd -t");
    assert_eq!(restarts(&fake, "ssh"), 0, "ssh reloaded on a configuration sshd refused");
    assert_eq!(text(&fake, FRAGMENT_PATH), Some(fragment(Options::default())), "the fragment sshd still runs on must be put back");
}

#[test]
fn uninstall_puts_the_fragment_back_when_the_reload_fails() {
    let fake = ssh_active();
    run(&context(&fake, Options::default()));
    fake.lock().files.insert(FRAGMENT_PATH.into(), fragment(Options::default()).into_bytes());
    fake.lock().fail_line("systemctl daemon-reload", "Failed to reload daemon: Access denied");

    assert!(Module.uninstall(&context(&fake, Options::default())).is_err(), "a reload that fails must fail the step");
    assert_eq!(text(&fake, FRAGMENT_PATH), Some(fragment(Options::default())), "the fragment must be put back");
}

#[test]
fn every_firewall_call_is_bounded() {
    let fake = ssh_active();
    run(&context(&fake, Options::default()));

    Module.uninstall(&context(&fake, Options::default())).unwrap();

    for call in &fake.lock().calls {
        assert!(call.argv[0] != "ufw" || call.timeout == Some(ufw::TIMEOUT), "ufw call without the timeout: {:?}", call.argv);
    }
}

#[test]
fn firewall_leaves_caddys_rule_on_443_alone() {
    let fake = FakeSys::new();
    run(&context(&fake, Options::default()));
    fake.lock().firewall.rules.push("443/tcp".into());
    fake.lock().firewall.comments.insert("443/tcp".into(), "caddy".into());
    let before = mutations(&fake);

    let ctx = context(&fake, Options::default());
    run(&ctx);

    assert_eq!(rules(&fake), "22/tcp,443/tcp", "the hardening closed a port it does not own");
    assert!(
        statuses(&ctx)["configure-firewall"] == StepStatus::Skip && mutations_since(&fake, before).is_empty(),
        "configure-firewall = {:?}, mutations {:?}",
        statuses(&ctx)["configure-firewall"],
        mutations_since(&fake, before)
    );
}

#[test]
fn configure_on_a_hardened_machine_applies_the_changed_fragment() {
    let fake = hardened_machine();
    harden(&context(&fake, Options::default()));

    let keep = Options { keep_root: true, ..Options::default() };
    let ctx = context(&fake, keep);
    run(&ctx);

    assert_eq!(text(&fake, FRAGMENT_PATH), Some(fragment(keep)), "the live fragment must follow the form");
    assert!(
        commands(&fake).contains("sshd -t") && restarts(&fake, "ssh") == 2,
        "sshd must be validated and reloaded on the new fragment: {} reload(s)",
        restarts(&fake, "ssh")
    );
    assert_eq!(statuses(&ctx)["reload-sshd"], StepStatus::Ok);

    let before = mutations(&fake);
    let again = context(&fake, keep);
    run(&again);

    for (step, status) in statuses(&again) {
        assert_eq!(status, StepStatus::Skip, "replay: {step}");
    }

    assert!(mutations_since(&fake, before).is_empty(), "replay touched the machine: {:?}", mutations_since(&fake, before));
}

#[test]
fn configure_on_a_hardened_machine_reverts_a_fragment_sshd_refuses() {
    let fake = hardened_machine();
    harden(&context(&fake, Options::default()));
    fake.lock().fail_line("sshd -t", "Port: bad port number");

    let refused = Module.configure(&context(&fake, Options { ssh_443: true, ..Options::default() })).unwrap_err();

    assert!(refused.to_string().contains("bad port number"), "configure = {refused}, want the sshd refusal");
    assert!(
        text(&fake, FRAGMENT_PATH) == Some(fragment(Options::default())) && restarts(&fake, "ssh") == 1,
        "the previous fragment must be back and sshd untouched: {} reload(s)",
        restarts(&fake, "ssh")
    );
}

#[test]
fn configure_before_harden_never_touches_sshd() {
    let fake = ssh_active();
    fake.lock().users.insert("dev".into(), "/home/dev".into());

    run(&context(&fake, Options { keep_root: true, ..Options::default() }));

    assert!(
        text(&fake, FRAGMENT_PATH).is_none() && restarts(&fake, "ssh") == 0,
        "configure must leave sshd to harden until the machine is hardened"
    );
}

#[test]
fn configure_never_closes_root_itself() {
    let keep = Options { keep_root: true, ..Options::default() };
    let fake = machine(keep);
    harden(&context(&fake, keep));
    let reloads = restarts(&fake, "ssh");

    let ctx = context(&fake, Options::default());
    run(&ctx);

    assert_eq!(text(&fake, FRAGMENT_PATH), Some(fragment(keep)), "configure closed root, which only harden may do");
    assert_eq!(restarts(&fake, "ssh"), reloads, "sshd reloaded by a configure that had nothing to apply");

    let message = ctx
        .events()
        .into_iter()
        .filter(|event| event.step == "keep-sshd-fragment")
        .map(|event| event.message)
        .next_back()
        .unwrap_or_default();
    assert!(message.contains("harden"), "the step must say harden closes root: {message:?}");
}
