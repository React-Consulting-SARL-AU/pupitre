#![allow(clippy::unwrap_used)]

use std::ffi::OsStr;
use std::fs;
use std::path::Path;

use pupitre_data::host_keys::{
    CHANGED_ACTIONS, HostKeyDecision, LiveKey, REINSTALLED_ACTION, SshTools, SystemSsh, ed25519_of,
    forget_host_key, forget_orphan_pin, host_key, host_key_decision, key_lines, live_keys,
    observed_fingerprint, record_host_key, trust_reinstalled,
};
use pupitre_data::keys::generate_key;
use pupitre_data::servers::ServersStore;
use pupitre_data::ssh_config::{SshPaths, app_ssh_paths};

const PINNED: &str = "SHA256:5ZmC0Tn0eYxJ0nR1cLcQK1a7q0mCq0k9YkGqiJ2b3Xk";
const OTHER: &str = "SHA256:t9bB1v2n3M4c5X6z7A8s9D0f1G2h3J4k5L6m7N8o9P0";
const HOST: &str = "203.0.113.10";

/// The scan is canned, since it would reach the network; `ssh-keygen` is the real one, which works on local files only.
struct CannedScan(Option<String>);

impl SshTools for CannedScan {
    fn keyscan(&self, _host: &str, _port: u32) -> Option<String> {
        self.0.clone()
    }

    fn keygen(&self, args: &[&OsStr], input: Option<&str>) -> Option<String> {
        SystemSsh.keygen(args, input)
    }
}

/// A real Ed25519 host key line, made with the system `ssh-keygen` in a temporary folder.
fn host_line(dir: &Path, host: &str) -> String {
    let pair = generate_key(&dir.join("host-keys"), "host").unwrap();
    let mut words = pair.public_key.split(' ');

    format!("{host} {} {}", words.next().unwrap(), words.next().unwrap())
}

fn paths(dir: &Path) -> SshPaths {
    let paths = app_ssh_paths(dir, &dir.join("home"));
    fs::create_dir_all(&paths.dir).unwrap();

    paths
}

fn fingerprint_of(dir: &Path, line: &str) -> String {
    live_keys(&CannedScan(Some(format!("{line}\n"))), HOST, 22)
        .first()
        .map(|key| key.fingerprint.clone())
        .unwrap_or_else(|| panic!("no fingerprint under {}", dir.display()))
}

fn store_with(dir: &Path, pin: Option<&str>) -> ServersStore {
    let pin = pin.map_or(String::new(), |pin| {
        format!(r#","hostFingerprint":"{pin}""#)
    });
    let path = dir.join("servers.json");
    fs::write(
        &path,
        format!(
            r#"{{"version":4,"servers":[{{"id":"srv-1","name":"Atelier","host":"{HOST}","port":22,"user":"root","origin":"app"{pin}}}]}}"#
        ),
    )
    .unwrap();

    ServersStore::open(path).unwrap()
}

#[test]
fn calls_first_contact_whatever_was_never_pinned() {
    assert_eq!(
        host_key_decision(None, None, &[]),
        HostKeyDecision::FirstContact
    );
    assert_eq!(
        host_key_decision(None, Some(PINNED), &[]),
        HostKeyDecision::FirstContact
    );
}

#[test]
fn trusts_the_fingerprint_that_has_not_moved_and_refuses_a_changed_one() {
    assert_eq!(
        host_key_decision(Some(PINNED), Some(PINNED), &[]),
        HostKeyDecision::Trusted {
            fingerprint: PINNED.to_owned()
        }
    );
    assert_eq!(
        host_key_decision(Some(PINNED), Some(OTHER), &[]),
        HostKeyDecision::Changed {
            expected: PINNED.to_owned(),
            observed: Some(OTHER.to_owned())
        }
    );
    assert_eq!(
        host_key_decision(Some(PINNED), None, &[]),
        HostKeyDecision::Changed {
            expected: PINNED.to_owned(),
            observed: None
        }
    );
    assert_eq!(CHANGED_ACTIONS, [REINSTALLED_ACTION, "cancel"]);
}

#[test]
fn believes_the_machine_as_it_answers_today_rather_than_the_apps_file() {
    assert_eq!(
        host_key_decision(Some(PINNED), Some(PINNED), &[OTHER.to_owned()]),
        HostKeyDecision::Changed {
            expected: PINNED.to_owned(),
            observed: Some(OTHER.to_owned())
        }
    );
    assert!(matches!(
        host_key_decision(
            Some(PINNED),
            Some(PINNED),
            &["SHA256:rsa".to_owned(), PINNED.to_owned()]
        ),
        HostKeyDecision::Trusted { .. }
    ));
}

#[test]
fn takes_the_ed25519_line_wherever_it_sits() {
    let listing = format!(
        "# Host [vps.test]:2222 found: line 1 \n[vps.test]:2222 ECDSA {OTHER}\n# Host [vps.test]:2222 found: line 2 \n[vps.test]:2222 ED25519 {PINNED}"
    );

    assert_eq!(ed25519_of(&listing).as_deref(), Some(PINNED));
    assert_eq!(ed25519_of(&format!("vps.test ECDSA {OTHER}\n")), None);
}

#[test]
fn keeps_only_key_lines_from_a_scan() {
    assert_eq!(
        key_lines("# comment\n\n  h ssh-ed25519 AAAA  \nh ssh-rsa BBBB\n"),
        vec!["h ssh-ed25519 AAAA", "h ssh-rsa BBBB"]
    );
}

#[test]
fn pairs_each_presented_line_with_its_fingerprint() {
    let dir = tempfile::tempdir().unwrap();
    let line = host_line(dir.path(), HOST);

    let keys = live_keys(&CannedScan(Some(format!("# banner\n{line}\n"))), HOST, 22);

    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].line, line);
    assert!(keys[0].fingerprint.starts_with("SHA256:"));
    assert_eq!(
        live_keys(&CannedScan(None), HOST, 22),
        Vec::<LiveKey>::new()
    );
}

#[test]
fn appends_a_recorded_key_on_its_own_line() {
    let base = tempfile::tempdir().unwrap();
    let paths = app_ssh_paths(base.path(), base.path());

    record_host_key("a ssh-ed25519 AAAA", &paths).unwrap();
    fs::write(&paths.known_hosts_path, "a ssh-ed25519 AAAA").unwrap();
    record_host_key("[b]:2222 ssh-ed25519 BBBB", &paths).unwrap();

    assert_eq!(
        fs::read_to_string(&paths.known_hosts_path).unwrap(),
        "a ssh-ed25519 AAAA\n[b]:2222 ssh-ed25519 BBBB\n"
    );
}

#[test]
fn reads_and_forgets_what_the_apps_file_holds_for_an_address() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let line = host_line(dir.path(), HOST);
    let tools = CannedScan(None);

    assert_eq!(observed_fingerprint(&tools, HOST, 22, &paths), None);

    record_host_key(&line, &paths).unwrap();

    assert_eq!(
        observed_fingerprint(&tools, HOST, 22, &paths),
        Some(fingerprint_of(dir.path(), &line))
    );

    forget_host_key(&tools, HOST, 22, &paths);

    assert_eq!(observed_fingerprint(&tools, HOST, 22, &paths), None);
}

#[test]
fn pins_a_first_contact_and_records_a_granted_pin_it_sees_presented() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let line = host_line(dir.path(), HOST);
    let fingerprint = fingerprint_of(dir.path(), &line);
    let tools = CannedScan(Some(format!("{line}\n")));

    let mut granted = store_with(dir.path(), Some(&fingerprint));
    assert_eq!(
        host_key(&mut granted, &tools, &paths, "srv-1").unwrap(),
        HostKeyDecision::Trusted {
            fingerprint: fingerprint.clone()
        }
    );
    assert!(
        fs::read_to_string(&paths.known_hosts_path)
            .unwrap()
            .contains(&line)
    );

    let mut fresh = store_with(dir.path(), None);
    assert_eq!(
        host_key(&mut fresh, &tools, &paths, "srv-1").unwrap(),
        HostKeyDecision::FirstContact
    );
    assert_eq!(
        fresh.by_id("srv-1").unwrap().host_fingerprint.as_deref(),
        Some(fingerprint.as_str())
    );
}

#[test]
fn a_reinstalled_machine_loses_its_pin_and_its_recorded_key() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let line = host_line(dir.path(), HOST);
    let tools = CannedScan(None);
    let mut store = store_with(dir.path(), Some(PINNED));
    record_host_key(&line, &paths).unwrap();

    trust_reinstalled(&mut store, &tools, &paths, "srv-1").unwrap();

    assert_eq!(store.by_id("srv-1").unwrap().host_fingerprint, None);
    assert_eq!(observed_fingerprint(&tools, HOST, 22, &paths), None);
}

#[test]
fn forgets_a_stale_pin_only_where_no_app_server_answers() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(dir.path());
    let tools = CannedScan(None);
    let store = store_with(dir.path(), None);
    let line = host_line(dir.path(), "198.51.100.7");
    record_host_key(&line, &paths).unwrap();

    assert!(!forget_orphan_pin(&store, &tools, &paths, HOST, 22));
    assert!(forget_orphan_pin(
        &store,
        &tools,
        &paths,
        "198.51.100.7",
        22
    ));
    assert_eq!(
        observed_fingerprint(&tools, "198.51.100.7", 22, &paths),
        None
    );
}
