use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use contract::{DetectedProcess, ProjectDetect};
use sys::{Command, Entry, Node, Output, Real, Sys};
use time::OffsetDateTime;

use super::*;

/// What create-vite lays down: no lockfile, and a dev script that names no port.
const VITE_PACKAGE: &str = r#"{
  "name": "flyleaf",
  "private": true,
  "type": "module",
  "scripts": { "dev": "vite", "build": "vite build", "preview": "vite preview" },
  "devDependencies": { "vite": "^7.0.0" }
}
"#;

const VITE_CONFIG: &str = "import { defineConfig } from \"vite\"\n\nexport default defineConfig({ plugins: [] })\n";

/// Root's file that a link planted by dev points at: reading through the link would hand it to dev.
const STOLEN_MANIFEST: &str = r#"{"name":"stolen","scripts":{"dev":"vite --port 4999"}}"#;

/// Isolates git from any system or global config, so a developer's ~/.gitconfig never changes a reading.
const GIT_ENV: [&str; 7] = [
    "GIT_AUTHOR_NAME=Pupitre",
    "GIT_AUTHOR_EMAIL=test@pupitre.studio",
    "GIT_COMMITTER_NAME=Pupitre",
    "GIT_COMMITTER_EMAIL=test@pupitre.studio",
    "GIT_CONFIG_NOSYSTEM=1",
    "GIT_CONFIG_GLOBAL=/dev/null",
    "LC_ALL=C",
];

/// The real machine minus the user switch, recording every command line it runs.
#[derive(Clone, Default)]
struct AsMe {
    calls: Arc<Mutex<Vec<String>>>,
}

impl AsMe {
    fn lines(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl Sys for AsMe {
    fn run(&self, mut cmd: Command) -> sys::Result<Output> {
        self.calls.lock().unwrap().push(cmd.argv.join(" "));

        cmd.user = String::new();
        cmd.env.push(format!("HOME={}", std::env::var("HOME").unwrap_or_default()));
        cmd.env.extend(GIT_ENV.iter().map(|pair| pair.to_string()));

        Real.run(cmd)
    }

    fn stream(&self, cmd: Command, emit: &mut dyn FnMut(&str)) -> sys::Result<()> {
        Real.stream(cmd, emit)
    }

    fn read_file(&self, path: &str) -> sys::Result<Vec<u8>> {
        Real.read_file(path)
    }

    fn read_file_in(&self, root: &str, rel: &str) -> sys::Result<Vec<u8>> {
        Real.read_file_in(root, rel)
    }

    fn list_in(&self, root: &str, rel: &str) -> sys::Result<Vec<Node>> {
        Real.list_in(root, rel)
    }

    fn stat_in(&self, root: &str, rel: &str) -> sys::Result<Node> {
        Real.stat_in(root, rel)
    }

    fn write_file_in(&self, root: &str, rel: &str, owner: &str, data: &[u8]) -> sys::Result<()> {
        Real.write_file_in(root, rel, owner, data)
    }

    fn mkdir_in(&self, root: &str, rel: &str, owner: &str) -> sys::Result<()> {
        Real.mkdir_in(root, rel, owner)
    }

    fn rename_in(&self, root: &str, from: &str, to: &str) -> sys::Result<()> {
        Real.rename_in(root, from, to)
    }

    fn remove_in(&self, root: &str, rel: &str, recursive: bool) -> sys::Result<()> {
        Real.remove_in(root, rel, recursive)
    }

    fn create_in(&self, root: &str, rel: &str, owner: &str) -> sys::Result<Box<dyn Write + Send>> {
        Real.create_in(root, rel, owner)
    }

    fn read_dir(&self, path: &str) -> sys::Result<Vec<Entry>> {
        Real.read_dir(path)
    }

    fn write_file(&self, path: &str, data: &[u8], mode: u32) -> sys::Result<()> {
        Real.write_file(path, data, mode)
    }

    fn append_file(&self, path: &str, data: &[u8], owner: &str) -> sys::Result<()> {
        Real.append_file(path, data, owner)
    }

    fn stat(&self, path: &str) -> sys::Result<(i64, OffsetDateTime)> {
        Real.stat(path)
    }

    fn remove(&self, path: &str) -> sys::Result<()> {
        Real.remove(path)
    }

    fn exists(&self, path: &str) -> sys::Result<bool> {
        Real.exists(path)
    }

    fn chown(&self, _: &str, _: &str, _: &str) -> sys::Result<()> {
        Ok(())
    }

    fn owner(&self, path: &str) -> sys::Result<String> {
        Real.owner(path)
    }

    fn mkdir_all(&self, path: &str, mode: u32) -> sys::Result<()> {
        Real.mkdir_all(path, mode)
    }

    fn signal(&self, pid: i32, owner: &str, signal: i32) -> sys::Result<()> {
        Real.signal(pid, owner, signal)
    }
}

fn git_present() -> bool {
    std::process::Command::new("git").arg("--version").output().is_ok_and(|out| out.status.success())
}

fn run(dir: &Path, argv: &[&str]) {
    let out = std::process::Command::new(argv[0])
        .args(&argv[1..])
        .current_dir(dir)
        .envs(GIT_ENV.iter().filter_map(|pair| pair.split_once('=')))
        .output()
        .unwrap_or_else(|error| panic!("{argv:?}: {error}"));

    assert!(out.status.success(), "{} in {}: {}", argv.join(" "), dir.display(), String::from_utf8_lossy(&out.stderr));
}

fn write(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn plant(target: &Path, link: &Path) {
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(target, link).unwrap();
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn detector_at(base: &Path, machine: AsMe) -> Reader {
    Reader::new(Options {
        sys: Some(Arc::new(machine)),
        now: Some(modtest::clock(Duration::milliseconds(1))),
        registry: Some(Arc::new(Registry::new())),
        agent_version: "0.0.0-test".into(),
        paths: registry::Paths {
            conf: text(&base.join("projects.conf")),
            local: text(&base.join("projects.local.conf")),
            projects: text(&base.join("projects")),
            ..registry::Paths::default()
        },
        tmux: tmux::Options { user: "root".into(), log_dir: text(&base.join("logs")), ..tmux::Options::default() },
        detect: DetectOptions { cache: text(&base.join("cache")), name: Some(Arc::new(|| "detection".to_string())) },
        sleep: Some(quick()),
        ..Options::default()
    })
}

/// A bare origin seeded with these files on main, its working clone left at base/seed.
fn origin(base: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let origin = base.join(name);
    run(base, &["git", "init", "--quiet", "--bare", "--initial-branch=main", &text(&origin)]);

    let seed = base.join("seed");
    run(base, &["git", "clone", "--quiet", &text(&origin), &text(&seed)]);

    for (path, content) in files {
        write(&seed.join(path), content);
    }

    run(&seed, &["git", "add", "-A"]);
    run(&seed, &["git", "commit", "--quiet", "-m", "seed"]);
    run(&seed, &["git", "push", "--quiet", "origin", "main"]);

    origin
}

pub(super) fn only(detected: &ProjectDetect) -> DetectedProcess {
    let processes = detected.processes.clone().unwrap_or_default();
    assert_eq!(processes.len(), 1, "want one process: {processes:?}");

    processes[0].clone()
}

fn detect_fixture(files: &[(&str, &str)]) -> Reader {
    let (fake, reader) = fixture();

    let mut state = fake.lock();
    state.dirs.insert("/home/dev/projects/candidate".into());

    for (name, content) in files {
        state.files.insert(format!("/home/dev/projects/candidate/{name}"), content.as_bytes().to_vec());
    }

    reader
}

/// A file of the candidate folder: its path there, then its content.
type Seeded = (&'static str, &'static str);

fn detect_in(files: &[(&str, &str)]) -> ProjectDetect {
    detect_fixture(files).detect("", "candidate", "").expect("detect")
}

fn cloned(calls: &[String], flags: &[&str]) -> bool {
    calls.iter().any(|line| line.starts_with("git clone ") && line.contains(&flags.join(" ")))
}

fn read_nothing_stolen(detected: &ProjectDetect) {
    for process in detected.processes.clone().unwrap_or_default() {
        assert!(process.id != "stolen" && process.port_hint != 4999, "root followed a link out of the repository: {process:?}");
    }
}

#[test]
fn detect_reads_a_folder_without_installing_anything() {
    let detected = detect_in(&[("package.json", VITE_PACKAGE), ("vite.config.ts", VITE_CONFIG)]);

    contract::validate_value("ProjectDetectResult", &detected).expect("detection violates the contract");

    // 3000 belongs to the fixture's declared project, so the hint must name the next free port.
    let process = only(&detected);
    assert_eq!(
        (
            process.id.as_str(),
            process.dir.as_str(),
            process.pkgmgr.as_str(),
            process.install.as_str(),
            process.cmd.as_str(),
            process.port_hint
        ),
        ("flyleaf", ".", "bun", "bun install", "bun run dev --port 3001", 3001),
        "{process:?}"
    );
}

#[test]
fn detect_proposes_one_process_per_folder_that_asks_for_one() {
    let detected = detect_in(&[
        ("gradlew", "#!/bin/sh\n"),
        ("settings.gradle", "pluginManagement {}\ninclude 'client', 'server'\n"),
        ("server/build.gradle", "plugins { id \"org.grails.grails-web\" }\n"),
        ("client/package.json", r#"{"name":"client","scripts":{"dev":"pnpm tools:extract && vite --host 127.0.0.1"}}"#),
        ("client/pnpm-lock.yaml", "lockfileVersion: '9.0'\n"),
        ("client/vite.config.ts", "export default { server: { port: 3001 } }\n"),
        ("docs/README.md", "docs\n"),
        ("mobile/gradlew", "#!/bin/sh\n"),
        ("mobile/settings.gradle.kts", "include(\":app\")\n"),
        ("mobile/app/build.gradle.kts", "plugins { id(\"com.android.application\") }\n"),
        ("node_modules/left-pad/package.json", r#"{"name":"left-pad","scripts":{"dev":"node index.js --port 9000"}}"#),
    ]);

    contract::validate_value("ProjectDetectResult", &detected).expect("detection violates the contract");

    let processes = detected.processes.unwrap_or_default();
    assert_eq!(processes.len(), 2, "want the Grails server and the client: {processes:?}");

    let server = &processes[0];
    assert_eq!(
        (server.id.as_str(), server.dir.as_str(), server.pkgmgr.as_str(), server.cmd.as_str(), server.port_hint),
        ("server", ".", "gradle", "./gradlew :server:bootRun --args='--server.port=3001'", 3001),
        "the Grails subproject runs from the wrapper's folder"
    );

    let client = &processes[1];
    assert_eq!(
        (client.id.as_str(), client.dir.as_str(), client.pkgmgr.as_str(), client.cmd.as_str(), client.port_hint),
        ("client", "client", "pnpm", "pnpm dev --port 3002", 3002),
        "the client asks for 3001 too, and takes the next free port"
    );
}

#[test]
fn detect_keeps_the_port_a_server_declares_in_its_configuration() {
    let detected = detect_in(&[
        ("gradlew", "#!/bin/sh\n"),
        ("settings.gradle", "include 'client', 'server'\n"),
        ("server/build.gradle", "plugins { id \"org.grails.grails-web\" }\n"),
        (
            "server/grails-app/conf/application.yml",
            "grails:\n  profile: web\nserver:\n  port: 8081\n\nspring:\n  main:\n    banner-mode: 'off'\n",
        ),
        ("client/package.json", r#"{"name":"client","scripts":{"dev":"vite --host 127.0.0.1"}}"#),
        ("client/pnpm-lock.yaml", "lockfileVersion: '9.0'\n"),
        ("client/vite.config.ts", "export default { server: { port: 3001, proxy: { '/api': 'http://localhost:8081' } } }\n"),
    ]);

    let processes = detected.processes.unwrap_or_default();
    assert_eq!(processes.len(), 2, "{processes:?}");

    let server = &processes[0];
    assert_eq!(
        (server.id.as_str(), server.port_hint, server.cmd.as_str()),
        ("server", 8081, "./gradlew :server:bootRun --args='--server.port=8081'"),
        "the server keeps the port its configuration names"
    );

    let client = &processes[1];
    assert_eq!((client.port_hint, client.cmd.as_str()), (3001, "pnpm dev --port 3001"), "the client keeps its own port");
}

#[test]
fn detect_reads_a_spring_boot_port_from_its_properties() {
    let process = only(&detect_in(&[
        ("gradlew", "#!/bin/sh\n"),
        ("build.gradle", "plugins { id 'org.springframework.boot' version '3.3.0' }\n"),
        ("src/main/resources/application.properties", "spring.application.name=atlas\nserver.port = 9090\n"),
    ]));

    assert_eq!((process.port_hint, process.cmd.as_str()), (9090, "./gradlew bootRun --args='--server.port=9090'"));
}

#[test]
fn detect_proposes_the_root_build_itself_when_it_is_a_server() {
    let process =
        only(&detect_in(&[("gradlew", "#!/bin/sh\n"), ("build.gradle", "plugins { id 'org.springframework.boot' version '3.3.0' }\n")]));

    assert_eq!(
        (process.id.as_str(), process.dir.as_str(), process.cmd.as_str()),
        ("app", ".", "./gradlew bootRun --args='--server.port=3001'")
    );
}

#[test]
fn detect_names_the_manager_the_repository_proves() {
    let cases: [(&str, Vec<Seeded>, &str, &str); 6] = [
        (
            "a lockfile of pnpm",
            vec![("package.json", VITE_PACKAGE), ("pnpm-lock.yaml", "lockfileVersion: '9.0'\n")],
            "pnpm",
            "pnpm dev --port 3001",
        ),
        ("a lockfile of npm", vec![("package.json", VITE_PACKAGE), ("package-lock.json", "{}\n")], "npm", "npm run dev -- --port 3001"),
        (
            "a declared packageManager over a lockfile",
            vec![("package.json", r#"{"packageManager":"pnpm@9.0.0","scripts":{"dev":"vite"}}"#), ("bun.lock", "{}\n")],
            "pnpm",
            "pnpm dev --port 3001",
        ),
        ("a python project", vec![("pyproject.toml", "[project]\nname = \"flyleaf\"\n")], "uv", "uv run dev --port 3001"),
        ("a gradle project", vec![("gradlew", "#!/bin/sh\n")], "gradle", "./gradlew bootRun --args='--server.port=3001'"),
        ("a folder that proves nothing", vec![("README.md", "flyleaf\n")], "none", ""),
    ];

    for (name, files, pkgmgr, cmd) in cases {
        let process = only(&detect_in(&files));
        assert_eq!((process.pkgmgr.as_str(), process.cmd.as_str()), (pkgmgr, cmd), "{name}: {process:?}");
    }
}

#[test]
fn detect_takes_the_port_the_repository_asks_for() {
    let cases: [(&str, Vec<Seeded>, i64); 3] = [
        ("from the dev script", vec![("package.json", r#"{"scripts":{"dev":"vite --port 4321"}}"#)], 4321),
        (
            "from the vite configuration",
            vec![("package.json", VITE_PACKAGE), ("vite.config.ts", "export default { server: { port: 4200 } }\n")],
            4200,
        ),
        ("and gives up on a port a project already holds", vec![("package.json", r#"{"scripts":{"dev":"vite --port 3000"}}"#)], 3001),
    ];

    for (name, files, port) in cases {
        assert_eq!(only(&detect_in(&files)).port_hint, port, "{name}");
    }
}

#[test]
fn detect_reads_the_localhost_name_the_script_binds_to() {
    let cases = [
        ("from --host", "vite dev --host react-box.localhost --port 3000", "react-box.localhost"),
        ("from --host=", "vite --host=api.shop.localhost --port 3000", "api.shop.localhost"),
        ("not from an address", "vite --host 0.0.0.0 --port 3000", ""),
        ("not from a public name", "vite --host shop.example.org --port 3000", ""),
    ];

    for (name, script, host) in cases {
        let manifest = format!(r#"{{"scripts":{{"dev":"{script}"}}}}"#);

        assert_eq!(only(&detect_in(&[("package.json", &manifest)])).host_hint, host, "{name}");
    }
}

#[test]
fn detect_follows_a_script_that_runs_another_one() {
    let manifest = r#"{"scripts":{
		"dev": "bun run dev:web",
		"dev:web": "bun run dev:app",
		"dev:app": "bun run prepare && bun scripts/wrap.ts -- node vite.js dev --host react-box.localhost --port 4400",
		"loop": "bun run loop"
	}}"#;

    let process = only(&detect_in(&[("package.json", manifest)]));
    assert_eq!(
        (process.port_hint, process.host_hint.as_str(), process.cmd.as_str()),
        (4400, "react-box.localhost", "bun run dev --port 4400")
    );
}

#[test]
fn detect_refuses_what_it_cannot_read() {
    let reader = detect_fixture(&[("package.json", VITE_PACKAGE)]);

    for (name, repo, dir) in [
        ("a folder outside the projects root", "", "../../etc"),
        ("a folder that is not there", "", "ghost"),
        ("a repository and a folder at once", "https://example.invalid/x.git", "candidate"),
        ("neither of the two", "", ""),
    ] {
        assert_eq!(code(reader.detect(repo, dir, "")), ErrorCode::BadRequest, "{name}");
    }
}

#[test]
fn detect_refuses_a_branch_git_must_never_see() {
    let reader = detect_fixture(&[("package.json", VITE_PACKAGE)]);

    assert_eq!(code(reader.detect("https://example.invalid/x.git", "", "--upload-pack=touch")), ErrorCode::BadRequest);
}

#[test]
fn detect_clones_a_repository_and_leaves_nothing_behind() {
    if !git_present() {
        return;
    }

    let base = tempfile::tempdir().unwrap();
    let base = base.path();
    let origin = origin(base, "flyleaf.git", &[("package.json", VITE_PACKAGE), ("vite.config.ts", VITE_CONFIG)]);

    let machine = AsMe::default();

    // file:// keeps --depth honoured: git ignores it on a plain local path.
    let detected = detector_at(base, machine.clone()).detect(&format!("file://{}", text(&origin)), "", "").expect("detect");

    contract::validate_value("ProjectDetectResult", &detected).expect("detection violates the contract");

    let process = only(&detected);
    assert_eq!(
        (process.pkgmgr.as_str(), process.install.as_str(), process.cmd.as_str(), process.port_hint),
        ("bun", "bun install", "bun run dev --port 3000", 3000)
    );

    assert!(!base.join("cache/detection").exists(), "the shallow clone must be gone");
    assert!(!base.join("projects").exists(), "a detection writes nothing in the projects root");
    assert!(cloned(&machine.lines(), &["--depth", "1"]), "the clone must stay in surface: {:?}", machine.lines());
}

#[test]
fn detect_fetches_the_manifests_and_not_the_rest() {
    if !git_present() {
        return;
    }

    let base = tempfile::tempdir().unwrap();
    let base = base.path();
    let big = "x".repeat(200_000);
    let origin = origin(
        base,
        "atlas.git",
        &[
            ("package.json", r#"{"name":"atlas","packageManager":"pnpm@9.0.0","workspaces":["apps/*"]}"#),
            ("turbo.json", r#"{"tasks":{"dev":{}}}"#),
            ("apps/web/package.json", r#"{"name":"@atlas/web","scripts":{"dev":"vite --host atlas.localhost --port 3010"}}"#),
            ("apps/web/src/main.ts", "export {}\n"),
            ("assets/big.bin", &big),
            ("server/grails-app/conf/application.yml", "server:\n  port: 8081\n"),
        ],
    );
    run(&origin, &["git", "config", "uploadpack.allowFilter", "true"]);

    let machine = AsMe::default();
    let detected = detector_at(base, machine.clone()).detect(&format!("file://{}", text(&origin)), "", "").expect("detect");

    let process = only(&detected);
    assert!(
        process.id == "atlas"
            && process.pkgmgr == "pnpm"
            && process.host_hint == "atlas.localhost"
            && process.routes.len() == 1
            && process.routes[0].port == 3010,
        "{process:?}"
    );

    let calls = machine.lines();
    assert!(cloned(&calls, &["--filter=blob:limit=65536", "--no-checkout"]), "the clone must leave the big blobs behind: {calls:?}");

    for line in calls.iter().filter(|line| line.contains("git checkout")) {
        assert!(!line.contains("big.bin") && !line.contains("main.ts"), "only the manifests are written: {line}");
        assert!(line.contains("apps/web/package.json"), "the workspace manifests are among them: {line}");
        assert!(line.contains("server/grails-app/conf/application.yml"), "a server's own configuration is among them: {line}");
    }
}

#[test]
fn detect_reads_the_branch_it_is_given() {
    if !git_present() {
        return;
    }

    let base = tempfile::tempdir().unwrap();
    let base = base.path();
    let origin = origin(base, "flyleaf.git", &[("package.json", r#"{"scripts":{"dev":"vite --port 4321"}}"#)]);

    let seed = base.join("seed");
    run(&seed, &["git", "checkout", "--quiet", "-b", "release/2.0"]);
    write(&seed.join("package.json"), r#"{"scripts":{"dev":"vite --port 4200"}}"#);
    run(&seed, &["git", "add", "-A"]);
    run(&seed, &["git", "commit", "--quiet", "-m", "la deux"]);
    run(&seed, &["git", "push", "--quiet", "origin", "release/2.0"]);

    let machine = AsMe::default();
    let detected = detector_at(base, machine.clone()).detect(&format!("file://{}", text(&origin)), "", "release/2.0").expect("detect");

    assert_eq!(only(&detected).port_hint, 4200, "the branch's own port must be the one read");
    assert!(cloned(&machine.lines(), &["--branch", "release/2.0"]), "the clone must name the branch: {:?}", machine.lines());
}

#[test]
fn detect_refuses_a_repository_it_cannot_clone() {
    if !git_present() {
        return;
    }

    let base = tempfile::tempdir().unwrap();
    let base = base.path();

    let result = detector_at(base, AsMe::default()).detect(&format!("file://{}", text(&base.join("ghost.git"))), "", "");

    assert_eq!(code(result), ErrorCode::Internal);
    assert!(!base.join("cache/detection").exists(), "a failed clone leaves nothing behind");
}

#[test]
fn detect_in_a_folder_never_follows_a_link_out_of_the_projects_root() {
    let base = tempfile::tempdir().unwrap();
    let base = base.path();
    let secret = base.join("outside/package.json");
    write(&secret, STOLEN_MANIFEST);
    plant(&secret, &base.join("projects/candidate/package.json"));

    read_nothing_stolen(&detector_at(base, AsMe::default()).detect("", "candidate", "").expect("detect"));
}

#[test]
fn detect_refuses_a_project_folder_that_is_a_link_out_of_the_projects_root() {
    let base = tempfile::tempdir().unwrap();
    let base = base.path();
    write(&base.join("outside/package.json"), STOLEN_MANIFEST);
    std::fs::create_dir_all(base.join("projects")).unwrap();
    plant(&base.join("outside"), &base.join("projects/candidate"));

    assert_eq!(code(detector_at(base, AsMe::default()).detect("", "candidate", "")), ErrorCode::BadRequest);
}

#[test]
fn detect_in_a_folder_never_follows_a_workspace_glob_out_of_the_projects_root() {
    let base = tempfile::tempdir().unwrap();
    let base = base.path();
    write(&base.join("outside/web/package.json"), STOLEN_MANIFEST);
    write(&base.join("projects/candidate/turbo.json"), r#"{"tasks":{"dev":{}}}"#);
    write(&base.join("projects/candidate/package.json"), r#"{"name":"atlas","workspaces":["../../outside/*"]}"#);

    let detected = detector_at(base, AsMe::default()).detect("", "candidate", "").expect("detect");

    for process in detected.processes.unwrap_or_default() {
        assert!(process.routes.iter().all(|route| route.port != 4999), "a workspace glob led root out of the repository: {process:?}");
    }
}

#[test]
fn detect_of_a_cloned_repository_never_follows_a_link_it_carries() {
    if !git_present() {
        return;
    }

    let base = tempfile::tempdir().unwrap();
    let base = base.path();
    let secret = base.join("outside/package.json");
    write(&secret, STOLEN_MANIFEST);

    let origin = base.join("trap.git");
    run(base, &["git", "init", "--quiet", "--bare", "--initial-branch=main", &text(&origin)]);

    let seed = base.join("seed");
    run(base, &["git", "clone", "--quiet", &text(&origin), &text(&seed)]);
    plant(&secret, &seed.join("package.json"));
    run(&seed, &["git", "add", "-A"]);
    run(&seed, &["git", "commit", "--quiet", "-m", "trap"]);
    run(&seed, &["git", "push", "--quiet", "origin", "main"]);

    read_nothing_stolen(&detector_at(base, AsMe::default()).detect(&format!("file://{}", text(&origin)), "", "").expect("detect"));
}
