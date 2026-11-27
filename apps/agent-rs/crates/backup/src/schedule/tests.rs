use time::macros::{datetime, offset};

use super::*;

/// Paris keeps +02:00 all through these September dates, so a fixed offset is the zone Go's test loads.
fn paris(_: OffsetDateTime) -> UtcOffset {
    offset!(+2)
}

#[test]
fn the_next_backup_follows_the_last_attempt_and_lands_on_the_hour() {
    let cases = [
        ("never ran, the hour is still ahead today", 24, None, datetime!(2026-09-24 01:00 +2), datetime!(2026-09-24 03:00 +2)),
        ("never ran, the hour is past: caught up now", 24, None, datetime!(2026-09-24 14:00 +2), datetime!(2026-09-24 03:00 +2)),
        (
            "a day after the last, on the hour",
            24,
            Some(datetime!(2026-09-24 03:00 +2)),
            datetime!(2026-09-24 14:00 +2),
            datetime!(2026-09-25 03:00 +2),
        ),
        (
            "a manual backup at night moves the next one to the next night",
            24,
            Some(datetime!(2026-09-24 02:59 +2)),
            datetime!(2026-09-24 03:00 +2),
            datetime!(2026-09-25 03:00 +2),
        ),
        ("two days", 48, Some(datetime!(2026-09-24 03:10 +2)), datetime!(2026-09-24 14:00 +2), datetime!(2026-09-26 03:00 +2)),
        ("under a day, no hour", 6, Some(datetime!(2026-09-24 03:10 +2)), datetime!(2026-09-24 04:00 +2), datetime!(2026-09-24 09:10 +2)),
        (
            "a restart after a long stop: due at once",
            24,
            Some(datetime!(2026-09-10 03:00 +2)),
            datetime!(2026-09-24 14:00 +2),
            datetime!(2026-09-11 03:00 +2),
        ),
    ];

    for (name, interval, last, now, want) in cases {
        let settings = Settings { interval_hours: interval, hour: 3, ..Settings::default() };

        assert_eq!(next(&settings, last.unwrap_or(gocompat::time::ZERO), now, &paris), want, "{name}");
    }
}

#[test]
fn a_zone_that_changes_its_offset_on_the_day_lands_on_its_own_hour() {
    let zone = |at: OffsetDateTime| if at < datetime!(2026-10-25 01:00 UTC) { offset!(+2) } else { offset!(+1) };
    let settings = Settings { interval_hours: 24, hour: 3, ..Settings::default() };

    let landed = next(&settings, datetime!(2026-10-24 03:00 +2), datetime!(2026-10-24 12:00 +2), &zone);

    assert_eq!(landed, datetime!(2026-10-25 03:00 +1));
}

#[test]
fn a_long_error_is_cut_for_the_heartbeat() {
    assert_eq!(cut("court", 500), "court");
    assert_eq!(cut(&"é".repeat(600), 500).chars().count(), 500);
    assert!(cut(&"x".repeat(600), 500).ends_with('…'));
}
