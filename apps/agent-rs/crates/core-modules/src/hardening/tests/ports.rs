use contract::StepStatus;
use modtest::{FakeSys, UnitState};
use modules::Module as _;

use super::super::module::JAIL_PATH;
use super::super::{FRAGMENT_PATH, ID, Module, Options, harden};
use super::{context, machine, mutations, mutations_since, rules, run, statuses, text};

const SOCKET_LISTEN: &str = "systemctl show ssh.socket --property=Listen --value";

fn allowed_before_enabled(fake: &FakeSys, rule: &str) {
    let state = fake.lock();
    let allowed = state.mutations.iter().position(|mutation| *mutation == format!("ufw allow {rule}"));
    let enabled = state.mutations.iter().position(|mutation| mutation == "ufw enable");

    assert!(
        matches!((allowed, enabled), (Some(allowed), Some(enabled)) if enabled >= allowed),
        "{rule} must be allowed before the firewall comes up: {:?}",
        state.mutations
    );
}

fn with_sshd_config(content: &str) -> FakeSys {
    let fake = FakeSys::new();
    fake.lock().files.insert("/etc/ssh/sshd_config".into(), content.as_bytes().to_vec());

    fake
}

fn jail(fake: &FakeSys) -> String {
    text(fake, JAIL_PATH).unwrap_or_default()
}

#[test]
fn a_custom_ssh_port_is_allowed_before_the_firewall_comes_up() {
    let fake = with_sshd_config("Include /etc/ssh/sshd_config.d/*.conf\nPort 2222\n");

    run(&context(&fake, Options::default()));

    assert_eq!(rules(&fake), "2222/tcp");
    allowed_before_enabled(&fake, "2222/tcp");
    assert!(jail(&fake).contains("port = 2222\n"), "the jail must watch the port sshd listens on: {:?}", jail(&fake));
}

#[test]
fn a_listen_address_with_its_own_port_is_allowed() {
    let fake = with_sshd_config("Include /etc/ssh/sshd_config.d/*.conf\nListenAddress 0.0.0.0:2022\nListenAddress [::]:2022\n");

    run(&context(&fake, Options::default()));

    assert_eq!(rules(&fake), "22/tcp,2022/tcp");
}

#[test]
fn a_socket_activated_ssh_has_its_listened_ports_allowed() {
    let fake = FakeSys::new();
    fake.lock().units.insert("ssh.socket".into(), UnitState::Active);
    fake.lock().replies.insert(SOCKET_LISTEN.into(), "[::]:2200 (Stream)\n0.0.0.0:2200 (Stream)\n".into());

    run(&context(&fake, Options { ssh_443: true, ..Options::default() }));

    assert_eq!(rules(&fake), "22/tcp,443/tcp,2200/tcp");
    allowed_before_enabled(&fake, "2200/tcp");
    assert!(jail(&fake).contains("port = 22,443,2200\n"), "jail = {:?}", jail(&fake));
}

#[test]
fn an_unreadable_sshd_leaves_the_firewall_alone() {
    let fake = FakeSys::new();
    fake.lock().fail_line("sshd -T", "/etc/ssh/sshd_config line 3: Bad configuration option: Foo");
    let ctx = context(&fake, Options::default());

    Module.install(&ctx).unwrap();
    assert!(Module.configure(&ctx).is_err(), "configure must stop when it cannot tell which port SSH listens on");

    let firewall = fake.lock().firewall.clone();
    assert!(!firewall.active && firewall.rules.is_empty(), "the firewall must stay as it was: {firewall:?}");

    let last = ctx.events().pop().unwrap();
    assert!(
        last.step == "configure-firewall" && last.status == StepStatus::Fail && last.replay == format!("sudo pupitred install --only={ID}"),
        "unexpected event: {last:?}"
    );
}

#[test]
fn an_unreadable_socket_leaves_the_firewall_alone() {
    let fake = FakeSys::new();
    fake.lock().units.insert("ssh.socket".into(), UnitState::Active);
    fake.lock().fail_line(SOCKET_LISTEN, "Failed to connect to bus");

    let ctx = context(&fake, Options::default());
    Module.install(&ctx).unwrap();

    let configured = Module.configure(&ctx);
    assert!(configured.is_err() && !fake.lock().firewall.active, "configure = {configured:?}, firewall {:?}", fake.lock().firewall);
}

#[test]
fn turning_ssh_443_off_on_a_hardened_machine_closes_it_in_one_pass() {
    let ssh_443 = Options { ssh_443: true, ..Options::default() };
    let fake = machine(ssh_443);
    harden(&context(&fake, ssh_443));

    assert_eq!(rules(&fake), "22/tcp,443/tcp");

    run(&context(&fake, Options::default()));

    assert!(rules(&fake) == "22/tcp" && jail(&fake).contains("port = 22\n"), "rules = {}, jail = {:?}", rules(&fake), jail(&fake));
    assert!(!text(&fake, FRAGMENT_PATH).unwrap_or_default().contains("443"), "the live fragment must drop 443");

    let before = mutations(&fake);
    let again = context(&fake, Options::default());
    run(&again);

    for (step, status) in statuses(&again) {
        assert_eq!(status, StepStatus::Skip, "replay: {step}");
    }

    assert!(mutations_since(&fake, before).is_empty(), "replay touched the machine: {:?}", mutations_since(&fake, before));
}

#[test]
fn the_owners_own_port_443_stays_open_with_the_option_off() {
    let fake = with_sshd_config("Include /etc/ssh/sshd_config.d/*.conf\nPort 443\n");

    run(&context(&fake, Options::default()));

    assert_eq!(rules(&fake), "443/tcp");
}
