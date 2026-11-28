use std::ffi::CString;
use std::sync::mpsc;
use std::time::Duration;

use sys::{Real, Sentinel, Sys};

use super::support::TempDir;

#[test]
fn real_read_file_in_refuses_a_pipe_without_waiting_on_it() {
    let root = TempDir::new();
    let pipe = CString::new(root.join("pipe")).unwrap();
    assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o644) }, 0);

    let (sender, read) = mpsc::channel();
    let path = root.path().to_string();
    std::thread::spawn(move || {
        let _ = sender.send(Real.read_file_in(&path, "pipe"));
    });

    let error = read.recv_timeout(Duration::from_secs(5)).expect("the read waits on a pipe nobody writes into").unwrap_err();

    assert!(error.is(Sentinel::NotRegular), "got {error}, want a refusal of what is not a file");
    assert_eq!(error.to_string(), "read pipe: not a regular file");
}

#[test]
fn real_read_file_in_still_reads_a_file() {
    let root = TempDir::new();
    std::fs::write(root.join("notes.md"), "# notes\n").unwrap();

    assert_eq!(Real.read_file_in(root.path(), "notes.md").unwrap(), b"# notes\n");
}
