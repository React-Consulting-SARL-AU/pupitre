#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::PathBuf;

use pupitre_data::files::{
    FileModes, JsonObject, StoreMigration, VersionedFile, VersionedRead, expected_revision,
    forget_copies, keep_copy, migrate,
};
use serde_json::{Value, json};

fn rename_tz(mut document: JsonObject) -> JsonObject {
    let tz = document.remove("tz").unwrap_or(Value::Null);
    document.insert("timezone".to_owned(), tz);

    document
}

fn theme_default(mut document: JsonObject) -> JsonObject {
    document.entry("theme").or_insert_with(|| json!("system"));

    document
}

const RENAME: StoreMigration = StoreMigration {
    id: 1,
    slug: "rename-tz",
    apply: rename_tz,
};

const ADD: StoreMigration = StoreMigration {
    id: 2,
    slug: "theme-default",
    apply: theme_default,
};

static BOTH: [StoreMigration; 2] = [ADD, RENAME];

static ONLY_ADD: [StoreMigration; 1] = [ADD];

fn object(value: Value) -> JsonObject {
    value.as_object().cloned().unwrap()
}

fn store(dir: &tempfile::TempDir) -> (PathBuf, VersionedFile) {
    let path = dir.path().join("store.json");

    (path.clone(), VersionedFile::new(path, &ONLY_ADD, 1))
}

#[test]
fn replays_everything_the_file_is_owed_in_order() {
    let migrated = migrate(object(json!({ "tz": "UTC" })), &BOTH);

    assert_eq!(migrated.applied, vec![1, 2]);
    assert_eq!(
        Value::Object(migrated.document),
        json!({ "theme": "system", "timezone": "UTC", "version": 2 })
    );
}

#[test]
fn does_not_replay_what_the_file_already_carries() {
    let migrated = migrate(object(json!({ "timezone": "UTC", "version": 1 })), &BOTH);

    assert_eq!(migrated.applied, vec![2]);
    assert_eq!(migrated.revision, 2);
}

#[test]
fn does_not_touch_a_file_written_by_a_newer_version() {
    let held = object(json!({ "timezone": "UTC", "unknown": 42, "version": 9 }));
    let migrated = migrate(held.clone(), &BOTH);

    assert!(migrated.applied.is_empty());
    assert_eq!(migrated.document, held);
    assert_eq!(migrated.revision, 9);
}

#[test]
fn keeps_what_todays_code_no_longer_names() {
    let migrated = migrate(
        object(json!({ "legacy": "gardé", "tz": "UTC" })),
        std::slice::from_ref(&RENAME),
    );

    assert_eq!(migrated.document["legacy"], json!("gardé"));
}

#[test]
fn states_the_revision_this_code_reads() {
    assert_eq!(expected_revision(&BOTH), 2);
    assert_eq!(expected_revision(&[]), 0);
    assert_eq!(expected_revision(std::slice::from_ref(&ADD)), 2);
}

#[test]
fn keeps_the_file_under_the_revision_it_carried() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("servers.json");
    fs::write(&path, r#"{"version":2}"#).unwrap();

    let copy = keep_copy(&path, 2, FileModes::default()).unwrap();

    assert_eq!(copy, Some(dir.path().join("servers.json.r2")));
    assert_eq!(
        fs::read_to_string(dir.path().join("servers.json.r2")).unwrap(),
        r#"{"version":2}"#
    );
}

#[test]
fn does_not_overwrite_a_copy_already_taken_of_this_revision() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("servers.json");

    fs::write(&path, r#"{"version":2}"#).unwrap();
    keep_copy(&path, 2, FileModes::default()).unwrap();

    fs::write(&path, r#"{"version":2,"réparé":true}"#).unwrap();
    keep_copy(&path, 2, FileModes::default()).unwrap();

    assert_eq!(
        fs::read_to_string(dir.path().join("servers.json.r2")).unwrap(),
        r#"{"version":2}"#
    );
}

#[test]
fn the_copy_goes_away_with_the_file_it_duplicates() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("account.json");
    fs::write(&path, "{}").unwrap();
    keep_copy(&path, 0, FileModes::default()).unwrap();

    forget_copies(&path).unwrap();

    assert!(!dir.path().join("account.json.r0").exists());
}

#[test]
fn migrates_on_read_keeps_the_previous_shape_and_is_written_stamped() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut file) = store(&dir);
    fs::write(&path, r#"{"tz":"UTC","version":1}"#).unwrap();

    let held = file.read().unwrap();

    assert_eq!(
        held,
        VersionedRead::Read {
            document: object(json!({ "tz": "UTC", "version": 2, "theme": "system" })),
            revision: 2,
            migrated: true,
        }
    );
    assert!(
        fs::read_to_string(dir.path().join("store.json.r1"))
            .unwrap()
            .contains(r#""tz":"UTC""#)
    );
    assert!(
        file.write(&object(json!({ "theme": "dark", "version": 0 })))
            .unwrap()
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "{\n  \"version\": 2,\n  \"theme\": \"dark\"\n}\n"
    );
}

#[test]
fn never_rewrites_a_file_from_a_newer_version() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut file) = store(&dir);
    let newer = r#"{"later":true,"version":9}"#;
    fs::write(&path, newer).unwrap();

    assert!(matches!(
        file.read().unwrap(),
        VersionedRead::Read { revision: 9, .. }
    ));
    assert!(file.frozen());
    assert!(!file.write(&object(json!({ "theme": "dark" }))).unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), newer);
}

#[test]
fn knows_it_is_frozen_even_when_written_without_having_been_read() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut file) = store(&dir);
    fs::write(&path, r#"{"version":9}"#).unwrap();

    assert!(!file.write(&object(json!({ "theme": "dark" }))).unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), r#"{"version":9}"#);
}

#[test]
fn sets_an_unreadable_file_aside_before_anything_overwrites_it() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut file) = store(&dir);
    fs::write(&path, "{ pas du json").unwrap();

    assert_eq!(
        file.read().unwrap(),
        VersionedRead::Corrupt {
            copy: dir.path().join("store.json.corrupt")
        }
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("store.json.corrupt")).unwrap(),
        "{ pas du json"
    );
}

#[test]
fn an_array_or_an_invalid_document_counts_as_corrupt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.json");
    fs::write(&path, "[]").unwrap();

    let mut plain = VersionedFile::new(&path, &ONLY_ADD, 1);
    assert!(matches!(
        plain.read().unwrap(),
        VersionedRead::Corrupt { .. }
    ));

    fs::write(&path, r#"{"version":2}"#).unwrap();
    let mut checked = VersionedFile::new(&path, &ONLY_ADD, 1)
        .with_valid(|document| document.contains_key("servers"));
    assert!(matches!(
        checked.read().unwrap(),
        VersionedRead::Corrupt { .. }
    ));
}

#[test]
fn writes_alongside_then_renames_leaving_no_temporary_file() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut file) = store(&dir);

    file.write(&object(json!({ "theme": "light" }))).unwrap();

    let names: Vec<String> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["store.json"]);

    let written: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(written["theme"], json!("light"));
}

#[test]
fn reports_nothing_when_the_file_does_not_exist() {
    let dir = tempfile::tempdir().unwrap();
    let (_, mut file) = store(&dir);

    assert_eq!(file.read().unwrap(), VersionedRead::Absent);
}

#[test]
fn the_baseline_holds_the_version_when_no_migration_reaches_it() {
    let dir = tempfile::tempdir().unwrap();

    assert_eq!(
        VersionedFile::new(dir.path().join("a.json"), &[], 3).version(),
        3
    );
    assert_eq!(
        VersionedFile::new(dir.path().join("b.json"), &ONLY_ADD, 1).version(),
        2
    );
}
