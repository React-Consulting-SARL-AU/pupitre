use std::thread;
use std::time::Duration;

use tempfile::TempDir;

use super::*;

fn inside(folder: &TempDir, name: &str) -> String {
    folder.path().join(name).to_string_lossy().into_owned()
}

#[test]
fn one_holder_at_a_time() {
    let folder = TempDir::new().unwrap();
    let path = inside(&folder, "install.lock");

    let held = acquire(&path).unwrap().expect("the first caller holds the lock");
    assert!(acquire(&path).unwrap().is_none(), "two holders of the same lock at once");

    held.release();

    let again = acquire(&path).unwrap();
    assert!(again.is_some(), "the lock is free once released");
}

#[test]
fn no_path_is_no_lock() {
    assert!(acquire("").unwrap().is_some());
}

#[test]
fn hold_waits_for_the_holder_then_gives_up() {
    let folder = TempDir::new().unwrap();
    let path = inside(&folder, "projects.lock");

    let held = acquire(&path).unwrap().expect("the first caller holds the lock");

    let refusal = hold(&path, Duration::from_millis(50)).err().expect("hold must give up on a lock nobody releases");
    assert!(is_held(&refusal), "{refusal}");
    assert_eq!(refusal.to_string(), HELD);

    let releaser = thread::spawn(move || {
        thread::sleep(Duration::from_millis(30));
        held.release();
    });

    hold(&path, Duration::from_secs(1)).expect("hold after the release").release();
    releaser.join().unwrap();

    hold("", Duration::from_secs(1)).expect("no path is no lock").release();
}
