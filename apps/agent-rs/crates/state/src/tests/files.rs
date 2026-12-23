use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use contract::{FILE_KIND_SPECIAL, validate_value};
use sha2::{Digest, Sha256};
use sys::fake::MODE_NAMED_PIPE;

use super::*;
use crate::files::{FILE_COUNT_LIMIT, FILE_IMAGE_MAX_BYTES, FILE_LIST_LIMIT, FILE_TEXT_MAX_BYTES, FILE_WRITE_MAX_BYTES, MEDIA_TYPE_TEXT};

fn files_fixture() -> (FakeSys, Reader) {
    let (fake, reader) = fixture();

    {
        let mut state = fake.lock();
        state.dirs.insert("/home/dev".into());
        state.dirs.insert("/home/dev/notes".into());
        state.files.insert("/home/dev/notes/readme.md".into(), b"# flyleaf\n".to_vec());
        state.files.insert("/home/dev/notes/logo.png".into(), b"\x89PNG\r\n".to_vec());
        state.modes.insert("/home/dev/notes/readme.md".into(), 0o644);
        state.modes.insert("/home/dev/notes".into(), 0o755);
    }

    (fake, reader)
}

fn digest(content: &[u8]) -> String {
    Sha256::digest(content).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn file(fake: &FakeSys, path: &str) -> Option<Vec<u8>> {
    fake.lock().files.get(path).cloned()
}

#[test]
fn listing_describes_every_entry_of_one_folder() {
    let (_, reader) = files_fixture();

    let listed = reader.list_files("notes").unwrap();
    let entries = listed.entries.clone().unwrap();

    assert!(listed.path == "notes" && !listed.truncated && entries.len() == 2, "unexpected listing {listed:?}");
    assert!(entries[0].name == "logo.png" && entries[0].kind == "file" && entries[0].mode == "0644", "{:?}", entries[0]);
    assert!(entries[1].name == "readme.md" && entries[1].size_bytes == 10, "{:?}", entries[1]);
    assert_eq!(entries[1].modified_at, "2026-09-04T12:00:00Z");
}

#[test]
fn listing_the_root_is_the_empty_path() {
    let (_, reader) = files_fixture();

    let listed = reader.list_files("").unwrap();

    assert_eq!(listed.path, "");
    assert!(listed.entries.unwrap().iter().any(|entry| entry.name == "notes" && entry.kind == "dir"));
}

#[test]
fn listing_stops_at_the_cap_and_says_so() {
    let (fake, reader) = files_fixture();

    {
        let mut state = fake.lock();
        for index in 0..FILE_LIST_LIMIT + 10 {
            state.files.insert(format!("/home/dev/many/file-{index}"), b"x".to_vec());
        }
    }

    let listed = reader.list_files("many").unwrap();

    assert_eq!(listed.entries.unwrap().len(), FILE_LIST_LIMIT);
    assert!(listed.truncated);
}

#[test]
fn listing_a_folder_that_is_not_there_is_refused() {
    let (_, reader) = files_fixture();

    assert!(reader.list_files("nowhere").is_err(), "a missing folder must be refused, not answered with an empty list");
    assert!(reader.list_files("notes/readme.md").is_err(), "a file is not a folder to list");
}

#[test]
fn every_path_out_of_the_work_folder_is_refused() {
    let (fake, reader) = files_fixture();

    {
        let mut state = fake.lock();
        state.files.insert("/etc/shadow".into(), b"root:x\n".to_vec());
        state.links.insert("/home/dev/notes/shadow".into(), "/etc/shadow".into());
    }

    for wanted in ["/etc/shadow", "../../etc/shadow", "notes/../../etc/shadow", "notes/shadow"] {
        assert!(reader.read_file(wanted).is_err(), "{wanted:?} was read");
    }
}

#[test]
fn a_read_comes_back_in_chunks_that_glue_back_together() {
    let (fake, reader) = files_fixture();
    let body = "ligne de journal\n".repeat(8000);
    fake.lock().files.insert("/home/dev/notes/journal.txt".into(), body.clone().into_bytes());

    let content = reader.read_file("notes/journal.txt").unwrap();

    assert!(content.media_type == MEDIA_TYPE_TEXT && content.digest == digest(body.as_bytes()), "unexpected read {content:?}");

    let chunks = chunk_file(&content.bytes);
    assert!(chunks.len() >= 2, "a body of {} bytes must be cut, got {} chunk", body.len(), chunks.len());

    let glued: Vec<u8> = chunks.iter().flat_map(|chunk| STANDARD.decode(chunk).expect("chunk does not decode alone")).collect();

    assert!(glued == body.as_bytes() && digest(&glued) == content.digest, "the chunks do not glue back into the file");
}

#[test]
fn a_read_names_the_type_by_extension_then_by_content() {
    let (fake, reader) = files_fixture();
    fake.lock().files.insert("/home/dev/notes/LICENSE".into(), b"MIT\n".to_vec());

    assert_eq!(reader.read_file("notes/logo.png").unwrap().media_type, "image/png");
    assert_eq!(reader.read_file("notes/LICENSE").unwrap().media_type, MEDIA_TYPE_TEXT, "valid UTF-8 without an extension is text");
}

#[test]
fn a_file_beyond_the_cap_is_refused_before_it_is_read() {
    let (fake, reader) = files_fixture();

    {
        let mut state = fake.lock();
        state.files.insert("/home/dev/notes/dump.sql".into(), vec![0; FILE_TEXT_MAX_BYTES as usize + 1]);
        state.files.insert("/home/dev/notes/huge.png".into(), vec![0; FILE_IMAGE_MAX_BYTES as usize + 1]);
    }

    assert!(reader.read_file("notes/dump.sql").is_err(), "a text beyond its cap was read");
    assert!(reader.read_file("notes/huge.png").is_err(), "an image beyond its cap was read");
}

#[test]
fn a_kind_the_channel_does_not_carry_is_refused() {
    let (fake, reader) = files_fixture();
    fake.lock().files.insert("/home/dev/notes/contrat.pdf".into(), b"%PDF-1.7\n\x00\x01binaire".to_vec());

    let error = reader.read_file("notes/contrat.pdf").expect_err("a pdf was read");

    assert!(error.to_string().contains("pdf"), "the refusal must name the file: {error}");
}

#[test]
fn a_write_replaces_the_file_and_keeps_its_mode() {
    let (fake, reader) = files_fixture();
    let before = file(&fake, "/home/dev/notes/readme.md").unwrap();

    let written = reader.write_file("notes/readme.md", &STANDARD.encode("# flyleaf\n\nDeux lignes.\n"), &digest(&before)).unwrap();

    let stored = file(&fake, "/home/dev/notes/readme.md").unwrap();
    assert_eq!(stored, b"# flyleaf\n\nDeux lignes.\n");
    assert!(written.size_bytes == stored.len() as i64 && written.sha256 == digest(&stored), "unexpected answer {written:?}");
    assert_eq!(fake.lock().modes.get("/home/dev/notes/readme.md"), Some(&0o644));
}

#[test]
fn a_new_file_belongs_to_the_projects_user() {
    let (fake, reader) = files_fixture();

    reader.write_file("notes/todo.md", &STANDARD.encode("- rien\n"), "").unwrap();

    assert_eq!(fake.lock().owners.get("/home/dev/notes/todo.md").map(String::as_str), Some("dev:dev"));
}

#[test]
fn a_write_on_a_file_that_moved_on_is_refused() {
    let (fake, reader) = files_fixture();
    let stale = digest(b"# flyleaf\n");
    let moved = "# flyleaf\n\nun agent est passé\n".as_bytes().to_vec();
    fake.lock().files.insert("/home/dev/notes/readme.md".into(), moved.clone());

    assert!(reader.write_file("notes/readme.md", &STANDARD.encode("écrasé\n"), &stale).is_err());
    assert_eq!(file(&fake, "/home/dev/notes/readme.md"), Some(moved), "the file was touched by a refused write");
}

#[test]
fn a_write_without_a_digest_never_overwrites() {
    let (fake, reader) = files_fixture();

    assert!(reader.write_file("notes/readme.md", &STANDARD.encode("écrasé\n"), "").is_err());
    assert_eq!(file(&fake, "/home/dev/notes/readme.md"), Some(b"# flyleaf\n".to_vec()));
}

#[test]
fn a_write_beyond_the_cap_is_refused() {
    let (_, reader) = files_fixture();

    let heavy = STANDARD.encode(vec![0; FILE_WRITE_MAX_BYTES + 1]);

    assert!(reader.write_file("notes/heavy.bin", &heavy, "").is_err());
}

#[test]
fn a_folder_is_created_once_and_the_second_time_changes_nothing() {
    let (fake, reader) = files_fixture();

    assert_eq!(reader.make_folder("notes/drafts").unwrap().path, "notes/drafts");
    assert!(fake.lock().dirs.contains("/home/dev/notes/drafts"));
    assert_eq!(fake.lock().owners.get("/home/dev/notes/drafts").map(String::as_str), Some("dev:dev"));

    reader.make_folder("notes/drafts").expect("a folder already there is not an error");
    assert!(reader.make_folder("notes/readme.md").is_err(), "a file already carries that name");
}

#[test]
fn a_rename_never_overwrites_what_is_already_there() {
    let (fake, reader) = files_fixture();

    assert_eq!(reader.move_file("notes/readme.md", "notes/README.md").unwrap().path, "notes/README.md");
    assert_eq!(file(&fake, "/home/dev/notes/readme.md"), None);
    assert_eq!(file(&fake, "/home/dev/notes/README.md"), Some(b"# flyleaf\n".to_vec()));

    assert!(reader.move_file("notes/README.md", "notes/logo.png").is_err(), "the move overwrote an existing entry");
    assert!(reader.move_file("notes/README.md", "../escape.md").is_err(), "the move left the work folder");
}

#[test]
fn a_folder_that_holds_something_is_not_deleted_by_accident() {
    let (fake, reader) = files_fixture();
    fake.lock().files.insert("/home/dev/notes/drafts/one.md".into(), b"un\n".to_vec());

    let error = reader.remove_file("notes", false).expect_err("a folder that is not empty was deleted");
    assert!(error.to_string().contains('4'), "the refusal must say how many entries it holds: {error}");

    assert_eq!(reader.remove_file("notes", true).unwrap().removed, 5);
    assert_eq!(file(&fake, "/home/dev/notes/readme.md"), None);
}

#[test]
fn a_refusal_stops_counting_a_large_folder() {
    let (fake, reader) = files_fixture();

    for index in 0..FILE_COUNT_LIMIT + 50 {
        fake.lock().files.insert(format!("/home/dev/notes/deps/{index}"), Vec::new());
    }

    let error = reader.remove_file("notes", false).expect_err("a folder that is not empty was deleted");
    assert!(error.to_string().contains("more than 1000"), "the refusal must stop its count: {error}");
}

#[test]
fn one_file_is_deleted_on_its_own() {
    let (fake, reader) = files_fixture();

    assert_eq!(reader.remove_file("notes/readme.md", false).unwrap().removed, 1);
    assert_eq!(file(&fake, "/home/dev/notes/readme.md"), None);
    assert!(reader.remove_file("notes/readme.md", false).is_err(), "deleting what is not there must be refused");
}

#[test]
fn a_stat_carries_the_digest_only_when_it_is_asked() {
    let (_, reader) = files_fixture();

    let plain = reader.stat_file("notes/readme.md", false).unwrap();
    assert!(plain.sha256.is_empty() && plain.media_type == MEDIA_TYPE_TEXT && plain.mode == "0644", "unexpected stat {plain:?}");

    assert_eq!(reader.stat_file("notes/readme.md", true).unwrap().sha256, digest(b"# flyleaf\n"));

    let folder = reader.stat_file("notes", true).unwrap();
    assert!(folder.kind == "dir" && folder.media_type.is_empty(), "a folder has no content to hash: {folder:?}");
}

fn piped() -> (FakeSys, Reader) {
    let (fake, reader) = files_fixture();

    {
        let mut state = fake.lock();
        state.files.insert("/home/dev/notes/fifo".into(), Vec::new());
        state.modes.insert("/home/dev/notes/fifo".into(), MODE_NAMED_PIPE | 0o644);
    }

    (fake, reader)
}

#[test]
fn a_pipe_in_the_work_folder_is_refused_not_read() {
    let (_, reader) = piped();

    let error = reader.read_file("notes/fifo").expect_err("a pipe was read");
    assert!(error.to_string().contains("notes/fifo"), "got {error}, want a refusal naming the path");

    assert!(reader.stat_file("notes/fifo", true).is_err(), "a digest asked of a pipe must be refused, never read");
}

#[test]
fn a_pipe_is_listed_and_stated_as_special() {
    let (_, reader) = piped();

    let stat = reader.stat_file("notes/fifo", false).unwrap();
    assert_eq!(stat.kind, FILE_KIND_SPECIAL);
    validate_value("FsStatResult", &stat).unwrap();

    let listing = reader.list_files("notes").unwrap();
    validate_value("FsListResult", &listing).unwrap();

    for entry in listing.entries.unwrap() {
        assert!(entry.name != "fifo" || entry.kind == FILE_KIND_SPECIAL, "fifo listed as {:?}", entry.kind);
    }
}
