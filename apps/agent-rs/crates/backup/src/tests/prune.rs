use contract::{BACKUP_MANIFEST_KEY, BACKUP_TRIGGER_MANUAL, BACKUP_TRIGGER_SCHEDULE};

use super::*;

fn seed(bucket: &Fake, id: &str, trigger: &str, at: OffsetDateTime) {
    let prefix = format!("pupitre/{SERVER_ID}/{id}/");
    bucket.put_object(&format!("{prefix}setup.pupitre"), b"sealed", at);

    if !trigger.is_empty() {
        let manifest = format!(r#"{{"format":1,"id":"{id}","trigger":"{trigger}"}}"#);
        bucket.put_object(&format!("{prefix}{BACKUP_MANIFEST_KEY}"), manifest.as_bytes(), at);
    }
}

#[test]
fn pruning_keeps_the_scheduled_backups_asked_for_and_every_manual_one() {
    for tick in [time::Duration::ZERO, time::Duration::milliseconds(1)] {
        prunes_on_a_clock(tick);
    }
}

fn prunes_on_a_clock(tick: time::Duration) {
    let bucket = fresh_bucket();
    let b = Bench::new(&bucket).configured().ticking(tick);
    let long = NOW - time::Duration::days(30);

    seed(&bucket, "20260801T030000Z-aaaaaa", BACKUP_TRIGGER_MANUAL, long);
    seed(&bucket, "20260901T030000Z-bbbbbb", BACKUP_TRIGGER_SCHEDULE, long);
    seed(&bucket, "20260902T030000Z-cccccc", BACKUP_TRIGGER_SCHEDULE, long);
    seed(&bucket, "20260903T030000Z-dddddd", BACKUP_TRIGGER_SCHEDULE, long);
    seed(&bucket, "20260920T030000Z-eeeeee", "", long);
    seed(&bucket, "20260924T025000Z-ffffff", "", NOW);
    bucket.begin(&format!("pupitre/{SERVER_ID}/20260922T030000Z-999999/project-x.pupitre"), NOW - time::Duration::hours(48));

    let result = b.run(BACKUP_TRIGGER_SCHEDULE);

    for (id, kept) in [
        ("20260801T030000Z-aaaaaa", true),
        ("20260901T030000Z-bbbbbb", false),
        ("20260902T030000Z-cccccc", false),
        ("20260903T030000Z-dddddd", true),
        ("20260920T030000Z-eeeeee", false),
        ("20260924T025000Z-ffffff", true),
        (result.id.as_str(), true),
    ] {
        assert_eq!(holds(&bucket, id), kept, "{id}");
    }

    assert_eq!(bucket.open_uploads(), 0, "an upload abandoned for a day must be aborted");

    let mut forgotten = b.platform.forgotten();
    forgotten.sort();
    assert_eq!(forgotten, ["20260901T030000Z-bbbbbb", "20260902T030000Z-cccccc"]);
}

#[test]
fn deleting_a_backup_empties_its_prefix_and_tells_the_platform() {
    let bucket = fresh_bucket();
    let b = Bench::new(&bucket).configured();
    let result = b.run(BACKUP_TRIGGER_MANUAL);

    let deleted = b.service.delete(&result.id).unwrap();
    assert!(deleted.deleted);

    assert!(
        !holds(&bucket, &result.id) && b.platform.forgotten().contains(&result.id),
        "the backup must leave the bucket, then the platform"
    );

    let last = b.service.status().unwrap().last.unwrap();
    assert!(last.id.is_empty(), "a deleted backup is no longer the one to copy from: {last:?}");
}

#[test]
fn a_platform_that_cannot_be_told_keeps_the_forget_for_later() {
    let bucket = fresh_bucket();
    let b = Bench::new(&bucket).configured();
    let result = b.run(BACKUP_TRIGGER_MANUAL);

    b.platform.set_down(true);
    b.service.delete(&result.id).unwrap();

    let written = String::from_utf8(b.file(STATE_PATH).unwrap()).unwrap();
    assert!(written.contains(&format!("\"pending_forgets\": [\n    \"{}\"\n  ]", result.id)), "{written}");

    b.platform.set_down(false);
    b.service.tend();

    assert!(b.platform.forgotten().contains(&result.id));
    assert!(!String::from_utf8(b.file(STATE_PATH).unwrap()).unwrap().contains("pending_forgets"), "a forget goes out once");
}
