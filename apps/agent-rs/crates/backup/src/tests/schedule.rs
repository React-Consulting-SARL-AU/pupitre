use contract::{BACKUP_TRIGGER_MANUAL, BACKUP_TRIGGER_SCHEDULE, ErrorCode, validate_value};

use super::*;

/// A frozen clock hides a second reading where Go reads once; each scheduled test also runs on one that moves at every reading.
const CLOCKS: [time::Duration; 2] = [time::Duration::ZERO, time::Duration::milliseconds(1)];

#[test]
fn a_due_backup_runs_on_the_daemons_turn_as_a_scheduled_one() {
    for tick in CLOCKS {
        let b = Bench::new(&fresh_bucket()).configured().ticking(tick);

        b.service.tend();

        let declared = b.platform.declarations();
        assert!(
            declared.len() == 1 && declared[0].trigger == BACKUP_TRIGGER_SCHEDULE,
            "{tick}: a backup the daemon starts is a scheduled one"
        );

        let status = b.service.status().unwrap();
        let last = status.last.clone().unwrap();
        assert!(status.configured && !status.running && last.ok && status.next_run_at == "2026-09-25T03:00:00Z", "{tick}: {status:?}");
        validate_value("BackupStatusResult", &status).unwrap();

        let beat = b.service.beat().unwrap();
        assert!(beat.interval_hours == 24 && !beat.last_ok_at.is_empty() && beat.last_error.is_empty(), "{tick}: {beat:?}");
    }
}

/// The VPS found it: with no backup yet, an interval under a day is due at now, so now must be read once.
#[test]
fn a_first_backup_under_a_daily_interval_runs_on_the_daemons_turn() {
    for tick in CLOCKS {
        let b = Bench::new(&fresh_bucket()).configured().ticking(tick);
        b.setting("interval_hours", json!(1));

        let status = b.service.status().unwrap();
        assert_eq!(status.next_run_at, "2026-09-24T03:00:00Z", "{tick}: a backup never made is due now");

        b.service.tend();
        assert_eq!(b.platform.declarations().len(), 1, "{tick}: the first scheduled backup must run");

        b.service.tend();
        assert_eq!(b.platform.declarations().len(), 1, "{tick}: the next one waits its hour");

        b.advance(time::Duration::hours(1));
        b.service.tend();
        assert_eq!(b.platform.declarations().len(), 2, "{tick}: an hour later it is due again");
    }
}

#[test]
fn a_manual_backup_moves_the_next_scheduled_one() {
    for tick in CLOCKS {
        let b = Bench::new(&fresh_bucket()).configured().ticking(tick);
        b.setting("interval_hours", json!(6));

        b.run(BACKUP_TRIGGER_MANUAL);
        b.service.tend();

        assert_eq!(b.platform.declarations().len(), 1, "{tick}: a backup just made is not due again");
        assert_eq!(b.service.status().unwrap().next_run_at, "2026-09-24T09:00:00Z", "{tick}");
    }
}

fn hold_the_lock(b: &Bench) -> std::fs::File {
    let held = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&b.engine.lock_path).unwrap();

    // SAFETY: flock only takes the descriptor it is handed.
    assert_eq!(unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&held), libc::LOCK_EX | libc::LOCK_NB) }, 0);

    held
}

#[test]
fn a_turn_waits_while_an_install_holds_the_lock() {
    let b = Bench::new(&fresh_bucket()).configured();
    let _held = hold_the_lock(&b);

    let error = b.service.run(None, BACKUP_TRIGGER_SCHEDULE, &Overrides::default()).unwrap_err();
    assert_eq!(refusal_code(&error), Some(ErrorCode::Busy), "{error}");

    assert!(b.service.status().unwrap().last.is_none(), "a backup that waited for the lock is not an attempt");
}

#[test]
fn a_backup_left_running_by_a_process_that_died_is_not_under_way() {
    let b = Bench::new(&fresh_bucket()).configured();
    let _held = hold_the_lock(&b);

    let mut gone = std::process::Command::new("true").spawn().unwrap();
    let dead = gone.id();
    gone.wait().unwrap();

    let record =
        |pid: u32| format!(r#"{{"running_since":"2026-09-24T02:00:00Z","running_pid":{pid},"pending_declarations":[]}}"#).into_bytes();

    b.fake.lock().files.insert(STATE_PATH.into(), record(dead));
    assert!(!b.service.status().unwrap().running, "an install holding the lock is not a backup, and a dead process runs nothing");

    b.fake.lock().files.insert(STATE_PATH.into(), record(std::process::id()));
    assert!(b.service.status().unwrap().running, "a backup whose process runs is under way");
}

#[test]
fn a_backup_that_cannot_start_waits_an_interval_before_the_next_try() {
    for tick in CLOCKS {
        let b = Bench::new(&fresh_bucket()).configured().ticking(tick);
        b.fake.lock().files.remove(SERVER_ID_PATH);

        b.service.tend();

        let status = b.service.status().unwrap();
        let last = status.last.clone().unwrap();
        assert!(!last.ok && !last.error.is_empty(), "{tick}: an attempt that could not start is one: {status:?}");
        assert_eq!(status.next_run_at, "2026-09-25T03:00:00Z", "{tick}: the next try is an interval away, not the daemon's next turn");
    }
}

#[test]
fn a_server_without_the_module_says_nothing_to_the_heartbeat() {
    let b = Bench::new(&fresh_bucket());

    assert!(b.service.beat().is_none());

    let status = b.service.status().unwrap();
    assert!(!status.configured && status.next_run_at.is_empty(), "{status:?}");
}

#[test]
fn a_turn_runs_apart_and_one_at_a_time() {
    for tick in CLOCKS {
        let b = Bench::new(&fresh_bucket()).configured().ticking(tick);

        b.service.turn();
        b.service.turn();

        for _ in 0..200 {
            if !b.platform.declarations().is_empty() && !b.service.0.turning.load(Ordering::SeqCst) {
                break;
            }

            std::thread::sleep(std::time::Duration::from_millis(25));
        }

        assert_eq!(b.platform.declarations().len(), 1, "{tick}: two turns asked at once make one backup");
    }
}
