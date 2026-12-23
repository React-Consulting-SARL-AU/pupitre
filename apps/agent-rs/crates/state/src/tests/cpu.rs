use std::sync::Mutex;

use super::*;
use crate::cpu::Meter;

/// Two cores, so a second is two hundred ticks.
fn stat(fake: &FakeSys, totals: &str) {
    fake.lock().files.insert("/proc/stat".into(), format!("cpu  {totals}\ncpu0 1 1\ncpu1 1 1\nintr 9\n").into_bytes());
}

fn next(meter: &Meter, fake: &FakeSys) -> Option<f64> {
    meter.read(&modules::Context::new(ContextOptions::new(Arc::new(fake.clone()), contract::Manifest::default())), &quick())
}

fn started(totals: &str) -> (Meter, FakeSys) {
    let fake = FakeSys::new();
    let meter = Meter::default();

    stat(&fake, totals);
    next(&meter, &fake);

    (meter, fake)
}

#[test]
fn the_share_counts_iowait_as_idle_and_steal_as_work() {
    let (meter, fake) = started("1000 0 500 8000 100 0 0 0 300 0");

    stat(&fake, "1100 0 550 8300 200 0 0 50 390 0");

    assert_eq!(next(&meter, &fake), Some(33.3), "200 of 600 ticks, guest time left out");
}

#[test]
fn a_machine_without_the_counters_says_nothing_and_does_not_wait() {
    let slept = Arc::new(Mutex::new(0));
    let counted = slept.clone();
    let fake = FakeSys::new();
    machine(&fake);

    let reader = Reader::new(Options {
        sys: Some(Arc::new(fake)),
        sleep: Some(Arc::new(move |_| *counted.lock().unwrap() += 1)),
        ..Options::default()
    });
    let snapshot = reader.snapshot();

    assert_eq!(snapshot.machine.cpu_percent, None);
    assert_eq!(*slept.lock().unwrap(), 0);
}

#[test]
fn the_first_snapshot_of_a_session_answers_from_one_short_sample() {
    let fake = FakeSys::new();
    machine(&fake);
    stat(&fake, "100 0 0 900 0 0 0 0");

    let waited = Arc::new(Mutex::new(Vec::new()));
    let (seen, moving) = (waited.clone(), fake.clone());
    let reader = Reader::new(Options {
        sys: Some(Arc::new(fake)),
        sleep: Some(Arc::new(move |delay| {
            seen.lock().unwrap().push(delay);
            stat(&moving, "110 0 0 930 0 0 0 0");
        })),
        ..Options::default()
    });

    let first = reader.snapshot();
    reader.snapshot();

    contract::validate_value("SnapshotResult", &first).expect("snapshot violates the contract");
    assert_eq!(first.machine.cpu_percent, Some(25.0));
    assert_eq!(*waited.lock().unwrap(), [Duration::milliseconds(200)], "only the first one waits");
}

#[test]
fn a_reader_right_behind_another_moves_nothing() {
    let (meter, fake) = started("0 0 0 1000 0 0 0 0");

    stat(&fake, "300 0 0 1300 0 0 0 0");
    assert_eq!(next(&meter, &fake), Some(50.0));

    stat(&fake, "310 0 0 1300 0 0 0 0");
    assert_eq!(next(&meter, &fake), Some(50.0), "ten ticks are noise: the last answer stands");

    stat(&fake, "450 0 0 1750 0 0 0 0");
    assert_eq!(next(&meter, &fake), Some(25.0), "the whole window since the last full one");
}

#[test]
fn counters_going_backwards_start_again_without_an_absurd_share() {
    let (meter, fake) = started("9000 0 0 90000 500 0 0 0");

    stat(&fake, "9100 0 0 90300 400 0 0 0");
    assert_eq!(next(&meter, &fake), Some(25.0), "iowait alone steps back on a live kernel");

    stat(&fake, "10 0 0 20 0 0 0 0");
    assert_eq!(next(&meter, &fake), None, "every counter restarted: nothing to compare");

    stat(&fake, "110 0 0 320 0 0 0 0");
    assert_eq!(next(&meter, &fake), Some(25.0));
}
