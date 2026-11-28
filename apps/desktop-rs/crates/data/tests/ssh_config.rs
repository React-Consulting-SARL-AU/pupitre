#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use pupitre_data::ssh_config::{
    Origin, RenderOptions, SshPaths, SshServer, alias, app_ssh_paths, control_dir, control_path,
    control_path_fits, known_hosts_key, read_system_hosts, render_ssh_config, ssh_args,
};

fn app_server() -> SshServer {
    SshServer {
        id: "srv-a".to_owned(),
        host: "203.0.113.10".to_owned(),
        port: 22,
        user: "root".to_owned(),
        origin: Origin::App,
        slug: Some("staging".to_owned()),
        key_path: Some(PathBuf::from("/data/keys/srv-a")),
        host_fingerprint: None,
    }
}

fn system_server() -> SshServer {
    SshServer {
        id: "srv-b".to_owned(),
        host: "dev-vps".to_owned(),
        port: 22,
        user: String::new(),
        origin: Origin::System,
        slug: None,
        key_path: None,
        host_fingerprint: None,
    }
}

fn paths(root: &str) -> SshPaths {
    app_ssh_paths(Path::new(root), Path::new("/home/jean"))
}

fn render(
    servers: &[SshServer],
    paths: &SshPaths,
    multiplexes: bool,
    control: Option<&str>,
) -> String {
    render_ssh_config(
        servers,
        paths,
        &RenderOptions {
            multiplexes,
            control: control.map(Path::new),
            reserved: &[],
            link: None,
        },
    )
}

#[cfg(unix)]
#[test]
fn renders_the_same_bytes_as_the_electron_app() {
    let config = render(
        &[app_server(), system_server()],
        &paths("/data"),
        true,
        Some("/tmp/pupitre-501"),
    );

    assert_eq!(
        config,
        "# Written by Pupitre. Your own ~/.ssh/config is never touched.\n\
         # Passed to ssh with -F: nothing here leaks into your system configuration.\n\
         \n\
         Host pupitre-srv-a staging\n  HostName 203.0.113.10\n  Port 22\n  User root\n  IdentityFile /data/keys/srv-a\n  IdentitiesOnly yes\n  UserKnownHostsFile /data/ssh/known_hosts\n  StrictHostKeyChecking accept-new\n  ControlMaster auto\n  ControlPath /tmp/pupitre-501/%C\n  ControlPersist 10m\n  ServerAliveInterval 30\n"
    );
}

#[test]
fn separates_blocks_with_a_blank_line() {
    let second = SshServer {
        id: "srv-c".to_owned(),
        slug: None,
        key_path: None,
        ..app_server()
    };

    let config = render(&[app_server(), second], &paths("/data"), false, None);

    assert!(config.contains("  ServerAliveInterval 30\n\nHost pupitre-srv-c\n"));
    assert!(config.ends_with("  ServerAliveInterval 30\n"));
}

#[test]
fn keeps_the_id_alone_when_the_name_is_that_of_a_system_host() {
    let reserved = ["staging".to_owned()];
    let config = render_ssh_config(
        &[app_server()],
        &paths("/data"),
        &RenderOptions {
            multiplexes: true,
            control: None,
            reserved: &reserved,
            link: None,
        },
    );

    assert!(config.contains("Host pupitre-srv-a\n"));
    assert!(!config.contains("staging"));
}

#[test]
fn accepts_the_host_key_on_first_contact_requires_it_once_pinned() {
    let pinned = SshServer {
        host_fingerprint: Some("SHA256:abc".to_owned()),
        ..app_server()
    };

    assert!(
        render(&[app_server()], &paths("/data"), true, None)
            .contains("  StrictHostKeyChecking accept-new")
    );

    let config = render(&[pinned], &paths("/data"), true, None);
    assert!(config.contains("  StrictHostKeyChecking yes"));
    assert!(!config.contains("accept-new"));
}

#[test]
fn writes_no_block_for_a_server_with_a_newline_in_its_paths() {
    let broken = SshServer {
        key_path: Some(PathBuf::from("/data/keys/srv-a\nProxyCommand evil")),
        ..app_server()
    };
    let other = SshServer {
        id: "srv-c".to_owned(),
        slug: None,
        ..app_server()
    };

    let config = render(&[broken, other], &paths("/data"), true, None);

    assert!(!config.contains("ProxyCommand"));
    assert!(config.contains("Host pupitre-srv-c\n"));
}

#[test]
fn quotes_a_path_containing_a_space() {
    let paths = paths("/Users/jean/Library/Application Support/Pupitre");
    let server = SshServer {
        key_path: Some(PathBuf::from(
            "/Users/jean/Library/Application Support/Pupitre/keys/srv-a",
        )),
        ..app_server()
    };

    let config = render(&[server], &paths, true, None);

    assert!(
        config.contains(
            "  IdentityFile \"/Users/jean/Library/Application Support/Pupitre/keys/srv-a\""
        )
    );
    assert!(config.contains(&format!(
        "  UserKnownHostsFile \"{}\"",
        paths.known_hosts_path.display()
    )));
}

#[cfg(unix)]
#[test]
fn names_the_key_and_known_hosts_through_the_link() {
    let paths = app_ssh_paths(
        Path::new("/Users/jean/Library/Application Support/Pupitre Dev (app.pupitre.studio)"),
        Path::new("/Users/jean"),
    );
    let server = SshServer {
        key_path: Some(paths.keys_dir.join("srv-a")),
        ..app_server()
    };

    let config = render_ssh_config(
        &[server],
        &paths,
        &RenderOptions {
            multiplexes: true,
            control: None,
            reserved: &[],
            link: Some(&paths.link),
        },
    );

    assert_eq!(
        paths.link,
        PathBuf::from("/Users/jean/.pupitre/pupitre-dev-app-pupitre-studio")
    );
    assert!(
        config.contains(
            "  IdentityFile /Users/jean/.pupitre/pupitre-dev-app-pupitre-studio/keys/srv-a"
        )
    );
    assert!(config.contains(
        "  UserKnownHostsFile /Users/jean/.pupitre/pupitre-dev-app-pupitre-studio/ssh/known_hosts"
    ));
    assert!(!config.contains('"'));
}

#[cfg(unix)]
#[test]
fn keeps_its_path_for_a_key_outside_the_app_folder() {
    let paths = paths("/data");
    let server = SshServer {
        key_path: Some(PathBuf::from("/elsewhere/keys/srv-a")),
        ..app_server()
    };

    let config = render_ssh_config(
        &[server],
        &paths,
        &RenderOptions {
            multiplexes: false,
            control: None,
            reserved: &[],
            link: Some(&paths.link),
        },
    );

    assert!(config.contains("  IdentityFile /elsewhere/keys/srv-a"));
    assert!(config.contains("  UserKnownHostsFile /home/jean/.pupitre/data/ssh/known_hosts"));
}

#[test]
fn writes_no_control_master_where_ssh_does_not_multiplex() {
    let config = render(
        &[app_server()],
        &paths("/data"),
        false,
        Some("/tmp/pupitre-501"),
    );

    assert!(!config.contains("Control"));
    assert!(config.contains("  ServerAliveInterval 30"));
}

#[test]
fn the_control_path_fits_a_unix_socket() {
    let dir = control_dir(501, Path::new("/tmp"));

    assert_eq!(control_path(&dir), PathBuf::from("/tmp/pupitre-501/%C"));
    assert!(control_path_fits(&dir));
    assert!(!control_path_fits(&PathBuf::from(format!(
        "/private/var/folders/{}",
        "x".repeat(60)
    ))));
    assert_ne!(
        control_dir(501, Path::new("/tmp")),
        control_dir(502, Path::new("/tmp"))
    );
}

#[cfg(unix)]
#[test]
fn ssh_arguments_and_aliases() {
    let paths = paths("/data");

    assert_eq!(
        ssh_args(&app_server(), &paths),
        vec!["-F", "/data/ssh/config", "pupitre-srv-a"]
    );
    assert_eq!(ssh_args(&system_server(), &paths), vec!["dev-vps"]);
    assert_eq!(alias(&app_server()), "pupitre-srv-a");
    assert_eq!(alias(&system_server()), "dev-vps");
}

#[test]
fn the_known_hosts_key_is_bare_on_port_22_and_bracketed_elsewhere() {
    assert_eq!(known_hosts_key("203.0.113.10", 22), "203.0.113.10");
    assert_eq!(known_hosts_key("203.0.113.10", 2222), "[203.0.113.10]:2222");
}

#[test]
fn reads_host_blocks_and_drops_patterns() {
    assert_eq!(
        read_system_hosts(
            "Host *\nHost dev-vps prod\n  User dev\n  HostName x\nHost bastion\nhost dev-vps\n"
        ),
        vec!["dev-vps", "prod", "bastion"]
    );
}
