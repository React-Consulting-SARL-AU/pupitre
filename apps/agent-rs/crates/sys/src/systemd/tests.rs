use super::*;
use crate::fake::{FakeSys, SysContext, UnitState};

fn last_argv(fake: &FakeSys) -> Vec<String> {
    fake.lock().calls.last().map(|call| call.argv.clone()).unwrap_or_default()
}

#[test]
fn enable_restart_and_state() {
    let fake = FakeSys::new();
    fake.lock().units.insert("redis-server".into(), UnitState::Inactive);
    let ctx = SysContext::new(&fake);

    assert!(!active(&ctx, "redis-server"), "inactive unit reported active");
    assert_eq!(state(&ctx, "redis-server"), ServiceState::Stopped);

    enable(&ctx, "redis-server").unwrap();
    assert_eq!(last_argv(&fake), ["systemctl", "enable", "--now", "redis-server"]);
    assert_eq!(fake.lock().calls.last().and_then(|call| call.timeout), Some(START_TIMEOUT));

    assert!(active(&ctx, "redis-server") && state(&ctx, "redis-server") == ServiceState::Running, "enabled unit must be active");

    restart(&ctx, "redis-server").unwrap();
    assert_eq!(fake.lock().restarts["redis-server"], 1);

    assert!(restart(&ctx, "ghost").is_err(), "restarting an unknown unit must fail");

    fake.lock().units.insert("redis-server".into(), UnitState::Failed);
    assert_eq!(state(&ctx, "redis-server"), ServiceState::Failed);

    disable(&ctx, "redis-server").unwrap();
    assert_eq!(fake.lock().units["redis-server"], UnitState::Inactive);
}

#[test]
fn write_unit_reloads_the_daemon() {
    let fake = FakeSys::new();
    let ctx = SysContext::new(&fake);

    write_unit(&ctx, "pupitre-gallery", b"[Unit]\n").unwrap();

    {
        let state = fake.lock();
        assert_eq!(state.files["/etc/systemd/system/pupitre-gallery.service"], b"[Unit]\n");
        assert_eq!(state.modes["/etc/systemd/system/pupitre-gallery.service"], 0o644);
    }

    assert_eq!(last_argv(&fake), ["systemctl", "daemon-reload"]);
}

#[test]
fn recent_reads_the_current_run_of_the_unit_alone() {
    let fake = FakeSys::new();
    {
        let mut state = fake.lock();
        state.units.insert("cloudflared".into(), UnitState::Active);
        state.answer("journalctl", "INF Registered tunnel connection\n");
    }
    let ctx = SysContext::new(&fake);

    assert_eq!(recent(&ctx, "cloudflared", 5), "INF Registered tunnel connection");
    assert_eq!(
        last_argv(&fake),
        ["journalctl", "-n", "5", "--no-pager", "-o", "cat", "_SYSTEMD_INVOCATION_ID=run-cloudflared"],
        "a unit that ran is read by its current invocation"
    );

    recent(&ctx, "ghost", 5);
    assert_eq!(last_argv(&fake), ["journalctl", "-n", "5", "--no-pager", "-o", "cat", "-u", "ghost"]);
}

#[test]
fn journal_and_follow_read_every_run() {
    let fake = FakeSys::new();
    fake.lock().answer("journalctl", "one\n\ntwo\n");
    let ctx = SysContext::new(&fake);

    assert_eq!(journal(&ctx, "caddy", 50).unwrap(), ["one", "two"]);
    assert_eq!(last_argv(&fake), ["journalctl", "-u", "caddy", "-n", "50", "--no-pager", "-o", "cat"]);

    let mut followed = Vec::new();
    follow(&ctx, &Channel::background(), "caddy", 10, Duration::from_secs(5), &mut |line| followed.push(line.to_string())).unwrap();

    assert_eq!(followed, ["one", "two"]);
    assert_eq!(last_argv(&fake).last().map(String::as_str), Some("-f"));
}
