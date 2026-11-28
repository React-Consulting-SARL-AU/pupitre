#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;

use pupitre_data::keys::{
    KeyError, copy_id_command, generate_key, import_key, key_paths, read_public_key, remove_key,
};

#[test]
fn refuses_a_server_id_that_would_leave_the_folder() {
    for id in ["", "../x", "-dash", "a b", &"a".repeat(65)] {
        assert!(matches!(
            key_paths(Path::new("/k"), id),
            Err(KeyError::Name { .. })
        ));
    }

    assert_eq!(
        key_paths(Path::new("/k"), "srv-1").unwrap().public_key_path,
        Path::new("/k/srv-1.pub")
    );
}

#[test]
fn generates_an_ed25519_pair_with_private_modes() {
    let dir = tempfile::tempdir().unwrap();
    let keys = dir.path().join("keys");

    let pair = generate_key(&keys, "srv-1").unwrap();

    assert!(pair.public_key.starts_with("ssh-ed25519 "));
    assert!(pair.public_key.ends_with(" pupitre srv-1"));
    assert_eq!(
        read_public_key(&keys, "srv-1"),
        Some(pair.public_key.clone())
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&pair.paths.key_path), 0o600);
        assert_eq!(mode(&pair.paths.public_key_path), 0o644);
        assert_eq!(mode(&keys), 0o700);
    }

    remove_key(&keys, "srv-1").unwrap();
    assert_eq!(read_public_key(&keys, "srv-1"), None);
}

#[test]
fn imports_a_private_key_and_drops_its_comment() {
    let dir = tempfile::tempdir().unwrap();
    let made = generate_key(&dir.path().join("made"), "origin").unwrap();

    let pair = import_key(&dir.path().join("keys"), "srv-2", &made.paths.key_path).unwrap();

    assert_eq!(pair.public_key.split(' ').count(), 2);
    assert!(made.public_key.starts_with(&pair.public_key));
}

#[test]
fn refuses_a_missing_or_public_key() {
    let dir = tempfile::tempdir().unwrap();
    let public = dir.path().join("id.pub");
    fs::write(&public, "ssh-ed25519 AAAA x\n").unwrap();

    assert!(matches!(
        import_key(dir.path(), "srv", &dir.path().join("none")),
        Err(KeyError::Missing { .. })
    ));
    assert_eq!(
        import_key(dir.path(), "srv", &public),
        Err(KeyError::Public)
    );
}

#[test]
fn quotes_the_copy_id_command_for_a_shell() {
    assert_eq!(
        copy_id_command(
            "root",
            "203.0.113.10",
            22,
            Path::new("/Users/jean/Library/Application Support/Pupitre/keys/srv-a.pub")
        ),
        "ssh-copy-id -i '/Users/jean/Library/Application Support/Pupitre/keys/srv-a.pub' root@203.0.113.10"
    );
    assert_eq!(
        copy_id_command("dev", "h", 2222, Path::new("/k/a.pub")),
        "ssh-copy-id -i /k/a.pub -p 2222 dev@h"
    );
}
