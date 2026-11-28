#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

use pupitre_data::ssh_config::{Origin, RenderOptions, SshServer, app_ssh_paths};
use pupitre_data::ssh_files::{ensure_control_dir, ensure_link, write_ssh_config};

fn uid(dir: &std::path::Path) -> u32 {
    fs::metadata(dir).unwrap().uid()
}

#[test]
fn creates_the_link_in_dot_pupitre_pointing_at_the_folder() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("Pupitre Dev (app.pupitre.studio)");
    fs::create_dir_all(&root).unwrap();
    let paths = app_ssh_paths(&root, &base.path().join("home"));

    let link = ensure_link(&paths).unwrap();

    assert_eq!(
        link,
        base.path()
            .join("home/.pupitre/pupitre-dev-app-pupitre-studio")
    );
    assert_eq!(
        fs::canonicalize(&link).unwrap(),
        fs::canonicalize(&root).unwrap()
    );
    assert_eq!(
        fs::metadata(base.path().join("home/.pupitre"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    assert_eq!(ensure_link(&paths), Some(link));
}

#[test]
fn takes_over_a_link_to_a_folder_that_is_gone_and_leaves_anything_else() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("data");
    fs::create_dir_all(&root).unwrap();
    let paths = app_ssh_paths(&root, &base.path().join("home"));
    fs::create_dir_all(paths.link.parent().unwrap()).unwrap();

    symlink(base.path().join("moved"), &paths.link).unwrap();
    assert!(ensure_link(&paths).is_some());

    fs::remove_file(&paths.link).unwrap();
    fs::create_dir(&paths.link).unwrap();
    assert_eq!(ensure_link(&paths), None);
}

#[test]
fn closes_the_control_folder_and_refuses_what_is_not_its_own() {
    let base = tempfile::tempdir().unwrap();
    let me = uid(base.path());
    let dir = base.path().join("pupitre-501");

    assert!(ensure_control_dir(&dir, me));
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(ensure_control_dir(&dir, me));
    assert_eq!(
        fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
        0o700
    );

    let linked = base.path().join("linked");
    symlink(base.path(), &linked).unwrap();
    assert!(!ensure_control_dir(&linked, me));

    let file = base.path().join("file");
    fs::write(&file, "").unwrap();
    assert!(!ensure_control_dir(&file, me));

    assert!(!ensure_control_dir(&dir, me + 1));
}

#[test]
fn writes_the_config_private_and_an_empty_known_hosts_once() {
    let base = tempfile::tempdir().unwrap();
    let paths = app_ssh_paths(base.path(), &base.path().join("home"));
    let server = SshServer {
        id: "srv-a".to_owned(),
        host: "203.0.113.10".to_owned(),
        port: 22,
        user: "root".to_owned(),
        origin: Origin::App,
        slug: None,
        key_path: None,
        host_fingerprint: None,
    };
    let options = RenderOptions {
        multiplexes: true,
        control: None,
        reserved: &[],
        link: None,
    };

    write_ssh_config(std::slice::from_ref(&server), &paths, &options).unwrap();
    fs::write(&paths.known_hosts_path, "203.0.113.10 ssh-ed25519 AAAA\n").unwrap();
    write_ssh_config(&[server], &paths, &options).unwrap();

    let mode = |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&paths.config_path), 0o600);
    assert_eq!(mode(&paths.dir), 0o700);
    assert!(
        fs::read_to_string(&paths.config_path)
            .unwrap()
            .contains("Host pupitre-srv-a\n")
    );
    assert_eq!(
        fs::read_to_string(&paths.known_hosts_path).unwrap(),
        "203.0.113.10 ssh-ed25519 AAAA\n"
    );
}
