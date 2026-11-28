use contract::{StepEvent, StepStatus};
use modtest::FakeSys;
use modules::{Context, Module as _};

use super::super::links::{LINKS_PATH, LINKS_SYSCTL, protect_links};
use super::super::{Module, Options, harden};
use super::{context, hardened_machine, mutations, text};

const HARDLINKS_KNOB: &str = "/proc/sys/fs/protected_hardlinks";
const SYMLINKS_KNOB: &str = "/proc/sys/fs/protected_symlinks";

fn links_applied() -> String {
    format!("sysctl -q -p {LINKS_PATH}")
}

fn kernel_holding(hardlinks: &str, symlinks: &str) -> FakeSys {
    let fake = FakeSys::new();
    let mut state = fake.lock();
    state.files.insert(HARDLINKS_KNOB.into(), format!("{hardlinks}\n").into_bytes());
    state.files.insert(SYMLINKS_KNOB.into(), format!("{symlinks}\n").into_bytes());
    drop(state);

    fake
}

fn link_event(ctx: &Context) -> StepEvent {
    let events = ctx.events();

    events.iter().find(|event| event.step == "protect-links").cloned().unwrap_or_else(|| panic!("no protect-links step in {events:?}"))
}

fn calls(fake: &FakeSys) -> usize {
    fake.lock().calls.len()
}

#[test]
fn protect_links_writes_the_drop_in_and_applies_it_on_a_fresh_machine() {
    let fake = kernel_holding("0", "0");
    let ctx = context(&fake, Options::default());

    protect_links(&ctx).unwrap();

    assert_eq!(text(&fake, LINKS_PATH).as_deref(), Some("fs.protected_hardlinks = 1\nfs.protected_symlinks = 1\n"));
    assert_eq!(fake.lock().modes.get(LINKS_PATH), Some(&0o644), "drop-in mode");
    assert!(fake.lock().commands().contains(&links_applied()), "the running kernel must take the values: {:?}", fake.lock().commands());
    assert!(
        text(&fake, HARDLINKS_KNOB).as_deref() == Some("1\n") && text(&fake, SYMLINKS_KNOB).as_deref() == Some("1\n"),
        "kernel holds {:?} and {:?}",
        text(&fake, HARDLINKS_KNOB),
        text(&fake, SYMLINKS_KNOB)
    );

    let event = link_event(&ctx);
    assert!(event.status == StepStatus::Ok && event.message.is_empty(), "event = {event:?}");
}

#[test]
fn protect_links_replayed_changes_nothing() {
    let fake = kernel_holding("0", "0");
    protect_links(&context(&fake, Options::default())).unwrap();

    let (calls_before, mutations_before) = (calls(&fake), mutations(&fake));
    let ctx = context(&fake, Options::default());

    protect_links(&ctx).unwrap();

    assert_eq!(link_event(&ctx).status, StepStatus::Skip, "a replay must skip");
    assert!(
        calls(&fake) == calls_before && mutations(&fake) == mutations_before,
        "a replay runs and writes nothing: {:?}",
        &fake.lock().commands()[calls_before..]
    );
}

#[test]
fn protect_links_skips_when_the_drop_in_is_there_and_the_kernel_holds_both() {
    let fake = kernel_holding("1", "1");
    fake.lock().files.insert(LINKS_PATH.into(), LINKS_SYSCTL.as_bytes().to_vec());
    let ctx = context(&fake, Options::default());

    protect_links(&ctx).unwrap();

    assert_eq!(link_event(&ctx).status, StepStatus::Skip);
    assert!(calls(&fake) == 0 && mutations(&fake) == 0, "nothing to do: {:?} {:?}", fake.lock().commands(), fake.lock().mutations);
}

#[test]
fn protect_links_applies_again_when_the_kernel_lost_a_value() {
    let fake = kernel_holding("1", "0");
    fake.lock().files.insert(LINKS_PATH.into(), LINKS_SYSCTL.as_bytes().to_vec());
    let ctx = context(&fake, Options::default());

    protect_links(&ctx).unwrap();

    assert!(
        fake.lock().commands().contains(&links_applied()) && link_event(&ctx).status == StepStatus::Ok,
        "the kernel must be set again: {:?}",
        fake.lock().commands()
    );
}

/// A container's /proc/sys is read-only; the drop-in still applies at the next boot.
#[test]
fn protect_links_warns_without_failing_when_the_kernel_is_read_only() {
    let fake = kernel_holding("0", "0");
    fake.lock().fail_program("sysctl", r#"sysctl: setting key "fs.protected_hardlinks": Read-only file system"#);
    let ctx = context(&fake, Options::default());

    protect_links(&ctx).unwrap();

    assert_eq!(text(&fake, LINKS_PATH).as_deref(), Some(LINKS_SYSCTL), "the drop-in must still be written");

    let event = link_event(&ctx);
    assert!(event.status == StepStatus::Ok && event.message.contains(LINKS_PATH), "the step must carry the warning: {event:?}");
}

#[test]
fn protect_links_fails_when_the_kernel_refuses_for_another_reason() {
    let fake = kernel_holding("0", "0");
    fake.lock().fail_program("sysctl", r#"sysctl: permission denied on key "fs.protected_hardlinks""#);
    let ctx = context(&fake, Options::default());

    assert!(protect_links(&ctx).is_err(), "a refusal that is not a read-only /proc/sys must be reported");

    let event = link_event(&ctx);
    assert!(event.status == StepStatus::Fail && !event.replay.is_empty(), "event = {event:?}");
}

#[test]
fn harden_protects_links_even_when_root_stays_open() {
    let fake = kernel_holding("0", "0");
    let ctx = context(&fake, Options::default());

    let result = harden(&ctx);
    assert!(!result.root_closed, "no key opens dev on a bare machine: {result:?}");
    assert!(
        text(&fake, LINKS_PATH).as_deref() == Some(LINKS_SYSCTL) && link_event(&ctx).status == StepStatus::Ok,
        "harden must protect links first: {:?}",
        text(&fake, LINKS_PATH)
    );
}

#[test]
fn configure_protects_links_once() {
    let fake = hardened_machine();
    harden(&context(&fake, Options::default()));
    fake.lock().files.remove(LINKS_PATH);

    let ctx = context(&fake, Options { ssh_443: true, ..Options::default() });
    Module.configure(&ctx).unwrap();

    let seen = ctx.events().iter().filter(|event| event.step == "protect-links").count();
    assert!(
        seen == 1 && text(&fake, LINKS_PATH).as_deref() == Some(LINKS_SYSCTL),
        "configure and the harden it runs protect links once: {seen} step(s), {:?}",
        text(&fake, LINKS_PATH)
    );
}

#[test]
fn uninstall_removes_the_drop_in() {
    let fake = kernel_holding("1", "1");
    fake.lock().files.insert(LINKS_PATH.into(), LINKS_SYSCTL.as_bytes().to_vec());

    Module.uninstall(&context(&fake, Options::default())).unwrap();

    assert!(text(&fake, LINKS_PATH).is_none(), "uninstall removes what the module wrote");
}
