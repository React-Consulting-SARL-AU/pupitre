use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

use super::fixture::{Fixture, bare_ubuntu, projects_dir, unreadable};
use super::{assert_contract, debian_fixture, managed_fixture, netstat_fixture, occupied_fixture, secured_fixture};
use crate::{SCRIPT, run};

/// An argv per shell, not a path: busybox is a dispatcher whose shell is the `sh` applet.
fn shells() -> Vec<Vec<&'static str>> {
    let mut found = vec![vec!["/bin/sh"]];

    for candidate in [vec!["/bin/dash"], vec!["/usr/bin/dash"], vec!["/bin/busybox", "sh"]] {
        if Path::new(candidate[0]).is_file() {
            found.push(candidate);
        }
    }

    found
}

/// busybox answers uname, df, free, ss and id from its own applets, so the fixture's fake PATH is never reached.
fn shells_that_obey_path() -> Vec<Vec<&'static str>> {
    shells().into_iter().filter(|shell| !shell[0].ends_with("busybox")).collect()
}

fn shell_command(shell: &[&str], args: &[&str]) -> Command {
    let mut command = Command::new(shell[0]);
    command.args(&shell[1..]).args(args);

    command
}

fn written_script() -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("probe.sh").to_string_lossy().into_owned();
    fs::write(&path, SCRIPT).unwrap();

    (dir, path)
}

#[test]
fn script_parses() {
    let (_dir, path) = written_script();

    for shell in shells() {
        let out = shell_command(&shell, &["-n", &path]).output().unwrap();

        assert!(out.status.success(), "{} -n probe.sh:\n{}", shell.join(" "), String::from_utf8_lossy(&out.stderr));
    }
}

#[test]
fn script_passes_shellcheck() {
    let Ok(out) = Command::new("shellcheck").args(["-s", "sh", "-S", "warning"]).arg(written_script().1).output() else {
        return;
    };

    assert!(out.status.success(), "shellcheck -s sh:\n{}", String::from_utf8_lossy(&out.stdout));
}

fn run_script(shell: &[&str], root: &str, fixture: &Fixture, env: &[(String, String)]) -> Vec<u8> {
    let mut child = shell_command(
        shell,
        &["-s", "--", &format!("--root={root}"), &format!("--projects={}", projects_dir(root)), &format!("--version={}", fixture.current)],
    )
    .env_clear()
    .envs(env.iter().map(|(key, value)| (key.as_str(), value.as_str())))
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();

    child.stdin.take().unwrap().write_all(SCRIPT.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();

    assert!(out.status.success(), "{} probe.sh:\n{}", shell.join(" "), String::from_utf8_lossy(&out.stderr));
    assert!(out.stderr.is_empty(), "probe.sh must stay silent on stderr:\n{}", String::from_utf8_lossy(&out.stderr));

    out.stdout
}

fn tree(root: &Path) -> Vec<String> {
    let mut entries = Vec::new();
    let mut pending = vec![root.to_path_buf()];

    while let Some(path) = pending.pop() {
        let metadata = fs::symlink_metadata(&path).unwrap();
        entries.push(format!("{} {:o} {}", path.display(), metadata.permissions().mode(), metadata.len()));

        if metadata.is_dir() {
            pending.extend(fs::read_dir(&path).unwrap().map(|entry| entry.unwrap().path()));
        }
    }

    entries.sort();

    entries
}

#[test]
fn script_runs_from_standard_input_and_touches_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_string_lossy().into_owned();
    let fixture = bare_ubuntu();
    let env = fixture.on_disk(&root);

    let before = tree(dir.path());
    run_script(&["/bin/sh"], &root, &fixture, &env);

    assert_eq!(tree(dir.path()), before, "probe.sh left something behind");
}

#[test]
fn both_probes_produce_the_same_json() {
    for (name, fixture) in [
        ("bare", bare_ubuntu()),
        ("managed", managed_fixture()),
        ("secured", secured_fixture()),
        ("occupied", occupied_fixture()),
        ("incompatible", debian_fixture()),
        ("netstat", netstat_fixture()),
        ("unreadable", unreadable()),
    ] {
        for shell in shells_that_obey_path() {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().to_string_lossy().into_owned();
            let env = fixture.on_disk(&root);

            let want = i18n::isolated(|| run(&fixture.options(&root)).json());
            let got = run_script(&shell, &root, &fixture, &env);

            assert_eq!(
                String::from_utf8_lossy(&got),
                String::from_utf8_lossy(&want),
                "{name}: {} disagrees with the Rust probe",
                shell.join(" ")
            );

            assert_contract(&got);
        }
    }
}
