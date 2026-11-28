use std::collections::BTreeMap;
use std::path::Path;

use contract::DetectedRoute;

use super::detect::only;
use super::*;

const ROOT: &str = "/home/dev/projects/candidate";

fn seed(fake: &FakeSys, from: &Path, relative: &str) {
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        let inside = if relative.is_empty() { name } else { format!("{relative}/{name}") };

        if entry.file_type().unwrap().is_dir() {
            fake.lock().dirs.insert(format!("{ROOT}/{inside}"));
            seed(fake, &entry.path(), &inside);

            continue;
        }

        fake.lock().files.insert(format!("{ROOT}/{inside}"), std::fs::read(entry.path()).unwrap());
    }
}

fn monorepo_fixture() -> (FakeSys, Reader) {
    let (fake, reader) = fixture();
    fake.lock().dirs.insert(ROOT.into());

    seed(&fake, &golden::go_agent().join("internal/state/testdata/monorepo"), "");

    (fake, reader)
}

#[test]
fn detect_reads_a_turborepo_as_one_project_with_several_ports() {
    let (_fake, reader) = monorepo_fixture();

    let whole = reader.detect("", "candidate", "").expect("detect");

    contract::validate_value("ProjectDetectResult", &whole).expect("detection violates the contract");

    let detected = only(&whole);

    assert_eq!(
        (detected.pkgmgr.as_str(), detected.install.as_str(), detected.cmd.as_str()),
        ("pnpm", "pnpm install", "pnpm exec turbo run dev"),
        "{detected:?}"
    );

    // One host per project: the first workspace freezing a .localhost name gives it, and only web does.
    assert_eq!(detected.host_hint, "atlas.localhost");

    // Folders come in name order; web's 3000 is held by the fixture's declared project, so 3003 is proposed.
    let route = |label: &str, port: i64| DetectedRoute { label: label.into(), port };
    assert_eq!(detected.routes, vec![route("api", 3001), route("docs", 3002), route("web", 3003)]);

    assert_eq!(detected.port_hint, 3001, "the main port is the first route's");
}

#[test]
fn detect_skips_the_workspaces_that_do_not_listen() {
    let (_fake, reader) = monorepo_fixture();

    let detected = only(&reader.detect("", "candidate", "").expect("detect"));

    assert!(detected.routes.iter().all(|route| route.label != "ui"), "a package that never listens is not a route: {:?}", detected.routes);
}

#[test]
fn detect_gives_each_workspace_its_own_port() {
    let (fake, reader) = monorepo_fixture();
    fake.lock()
        .files
        .insert(format!("{ROOT}/apps/api/package.json"), br#"{"name":"@atlas/api","scripts":{"start":"node server.js -p 3002"}}"#.to_vec());

    let detected = only(&reader.detect("", "candidate", "").expect("detect"));

    let mut ports = BTreeMap::new();

    for route in &detected.routes {
        if let Some(holder) = ports.insert(route.port, route.label.clone()) {
            panic!("{holder} and {} share port {}: {:?}", route.label, route.port, detected.routes);
        }
    }
}

#[test]
fn detect_reads_the_workspaces_of_pnpm() {
    let (fake, reader) = monorepo_fixture();

    {
        let mut state = fake.lock();
        state
            .files
            .insert(format!("{ROOT}/package.json"), br#"{"name":"atlas","private":true,"scripts":{"dev":"turbo run dev"}}"#.to_vec());
        state.files.insert(format!("{ROOT}/pnpm-workspace.yaml"), b"packages:\n  - 'apps/*'\n  - packages/*\n".to_vec());
        state.files.insert(format!("{ROOT}/pnpm-lock.yaml"), b"lockfileVersion: '9.0'\n".to_vec());
    }

    let detected = only(&reader.detect("", "candidate", "").expect("detect"));

    assert!(detected.routes.len() == 3 && detected.pkgmgr == "pnpm", "{detected:?}");
}

#[test]
fn detect_does_not_read_workspaces_without_turbo() {
    let (fake, reader) = monorepo_fixture();
    fake.lock().files.remove(&format!("{ROOT}/turbo.json"));

    let detected = only(&reader.detect("", "candidate", "").expect("detect"));

    assert!(detected.routes.is_empty() && detected.cmd.starts_with("pnpm dev"), "{detected:?}");
}
