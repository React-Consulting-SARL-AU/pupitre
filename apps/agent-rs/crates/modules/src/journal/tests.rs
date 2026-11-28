use std::sync::Arc;

use time::OffsetDateTime;

use super::*;

fn clock() -> Clock {
    Arc::new(OffsetDateTime::now_utc)
}

#[test]
fn a_journal_held_for_a_daemons_life_keeps_only_its_last_lines_in_memory() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pupitre.log");
    let journal = Journal::open(path.to_str().unwrap(), clock());

    for i in 0..3 * MEMORY_LINES {
        journal.log("pupitred", &format!("line {i}"));
    }

    let kept = journal.lines();
    assert!(kept.len() <= MEMORY_LINES && kept.last().unwrap().ends_with(&format!("line {}", 3 * MEMORY_LINES - 1)), "kept {}", kept.len());

    let written = std::fs::read_to_string(&path).unwrap();
    assert_eq!(written.matches('\n').count(), 3 * MEMORY_LINES, "the file keeps every line");
}

#[test]
fn a_secret_hidden_twice_is_kept_once() {
    let journal = Journal::open("", clock());

    for _ in 0..100 {
        journal.hide("s3cret");
    }

    journal.log("pupitred", "token s3cret");

    assert_eq!(journal.lock().secrets.len(), 1);
    assert!(!journal.lines()[0].contains("s3cret"), "{}", journal.lines()[0]);
}
