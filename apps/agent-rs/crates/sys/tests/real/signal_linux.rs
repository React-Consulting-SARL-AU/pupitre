use sys::{Real, Sys};

use super::support::plantable;

#[test]
fn real_signal_spares_a_process_that_no_longer_runs_as_the_owner() {
    let Some(me) = plantable() else {
        return;
    };

    let mut process = std::process::Command::new("sleep").arg("30").spawn().unwrap();
    let pid = process.id() as i32;

    let spared = Real.signal(pid, "root", libc::SIGKILL).unwrap_err();
    assert_eq!(spared.errno(), Some(libc::EPERM), "a process that is not root's must be spared, got {spared}");

    assert!(Real.signal(pid, &me, 0).is_ok(), "the process must still run as its owner");
    Real.signal(pid, &me, libc::SIGTERM).unwrap();

    process.wait().unwrap();

    assert!(Real.signal(pid, &me, 0).is_err(), "a reaped process must not answer");
}
