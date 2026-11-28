use std::collections::BTreeMap;
use std::io::Write;
use std::sync::{Mutex, mpsc};

use contract::{CONNECTION_CLOUDFLARE, ProcessState, ProjectState, ServiceState, SudoState};
use gocompat::context::Context as Channel;
use modtest::{OTHER_VERSION, Passing, UnitState};
use modules::Engine;
use sys::{Command, Entry, Node, Output, Ranged, Sys};
use time::OffsetDateTime;

use super::*;

fn log_path(window: &str) -> String {
    tmux::Options::default().log_path(window)
}

fn web_machine() -> FakeSys {
    let fake = FakeSys::new();
    machine(&fake);

    let mut state = fake.lock();
    state.files.insert(registry::DEFAULT_CONF.into(), CONF.as_bytes().to_vec());
    state.dirs.insert("/home/dev/projects/web".into());
    state.serves("web/web", 3000);
    drop(state);

    fake
}

fn append(fake: &FakeSys, path: &str, text: &str) {
    fake.lock().files.entry(path.to_string()).or_default().extend_from_slice(text.as_bytes());
}

fn follow_all(reader: &Reader) -> Vec<String> {
    let mut emitted = Vec::new();
    reader.follow(&Channel::background(), "web", "web", 10, &mut |line| emitted.push(line.to_string())).unwrap();

    emitted
}

fn refusal<T: std::fmt::Debug>(result: Result<T>) -> protocol::Error {
    match result {
        Err(error) => error.downcast::<protocol::Error>().map(|refused| *refused).unwrap_or_else(|other| panic!("not a refusal: {other}")),
        Ok(value) => panic!("expected a refusal, got {value:?}"),
    }
}

#[test]
fn snapshot_reads_the_machine_the_projects_and_the_license() {
    let (fake, reader) = fixture();
    fake.lock().files.insert("/home/dev/projects/web/.git/HEAD".into(), b"ref: refs/heads/feat/local-planning\n".to_vec());

    let snapshot = reader.snapshot();

    contract::validate_value("SnapshotResult", &snapshot).expect("snapshot violates the contract");

    let machine = &snapshot.machine;
    assert!(machine.hostname == "pupitre-staging" && machine.os == "ubuntu" && machine.version == "24.04", "{machine:?}");
    assert!(machine.arch == "arm64" && machine.ram_total_mb == 7937 && machine.uptime_s == 98765, "{machine:?}");
    assert!(machine.load == [0.12, 0.34, 0.56] && machine.disk_free_gb == 60.0, "{machine:?}");

    let projects = snapshot.projects.unwrap();
    assert_eq!(projects.len(), 2, "the two rows of the registry");
    assert_eq!(projects[0].branch, "feat/local-planning", "the whole branch path must survive");
    assert_eq!(snapshot.license, License::Dev);
}

#[test]
fn snapshot_says_what_sudo_asks_of_dev() {
    let (fake, reader) = fixture();

    assert_eq!(reader.snapshot().machine.sudo, None, "no sudoers rule");

    fake.lock().files.insert(sudo::PATH.into(), sudo::OPEN.as_bytes().to_vec());
    assert_eq!(reader.snapshot().machine.sudo, Some(SudoState::NopasswdAll));

    fake.lock().files.insert(sudo::PATH.into(), sudo::RESTRICTED.as_bytes().to_vec());
    let snapshot = reader.snapshot();
    assert_eq!(snapshot.machine.sudo, Some(SudoState::Password));

    contract::validate_value("SnapshotResult", &snapshot).unwrap();
}

#[test]
fn add_then_up_brings_the_project_online_and_down_stops_it() {
    let (fake, reader) = fixture();
    fake.lock().serves("api/api", 5173);

    let (project, processes) = declared("api", 5173, "bun run dev --port 5173");
    let added = reader.add(project, &processes).unwrap();
    let added_processes = added.project.processes.clone().unwrap();
    assert!(
        added.project.state == ProjectState::Stopped && added_processes.len() == 1 && added_processes[0].state == ProcessState::Stopped,
        "a project that has just been declared is stopped, got {added:?}"
    );

    let up = reader.up("api", "").unwrap();
    assert_eq!(up.state, ProjectState::Online);

    let got = project_of(&reader.snapshot().projects.unwrap(), "api");
    let api = process_of(&got, "api");
    assert!(got.state == ProjectState::Online && api.state == ProcessState::Online && api.port == 5173, "{got:?}");

    append(&fake, &log_path("api/api"), "vite v7 ready in 412 ms\n");

    let lines = reader.logs("api", "api", 1).unwrap();
    assert_eq!(lines.join(""), "vite v7 ready in 412 ms", "project.logs must return the output");

    let down = reader.down("api", "").unwrap();
    assert_eq!(down.state, ProjectState::Stopped);
    assert_eq!(project_of(&reader.snapshot().projects.unwrap(), "api").state, ProjectState::Stopped);
}

#[test]
fn add_creates_no_folder_for_a_repository_project() {
    let (fake, reader) = fixture();

    let (mut project, mut processes) = declared("intranet", 8081, "./gradlew :server:bootRun");
    project.repo = "https://github.com/eapc-dev/intranet.git".into();
    processes.push(ProcessRequest {
        id: "client".into(),
        dir: "client".into(),
        pkgmgr: "pnpm".into(),
        host: "127.0.0.1".into(),
        port: 3001,
        cmd: "pnpm dev --port 3001".into(),
        ..ProcessRequest::default()
    });

    reader.add(project, &processes).unwrap();

    let state = fake.lock();
    for path in ["/home/dev/projects/intranet", "/home/dev/projects/intranet/client"] {
        assert!(!state.dirs.contains(path), "{path} must not exist before the clone: {:?}", state.mutations);
    }
}

#[test]
fn add_refuses_a_repository_project_whose_folder_is_already_busy() {
    let (fake, reader) = fixture();
    {
        let mut state = fake.lock();
        state.dirs.insert("/home/dev/projects/intranet".into());
        state.files.insert("/home/dev/projects/intranet/client/package.json".into(), b"{}".to_vec());
    }

    let (mut project, processes) = declared("intranet", 8081, "./gradlew :server:bootRun");
    project.repo = "https://github.com/eapc-dev/intranet.git".into();

    let failure = refusal(reader.add(project.clone(), &processes));
    assert!(
        failure.code == ErrorCode::BadRequest && failure.message.contains("/home/dev/projects/intranet"),
        "expected a bad_request naming the folder, got {failure:?}"
    );
    assert_eq!(reader.list().len(), 2, "nothing must have been declared");

    fake.lock().files.remove("/home/dev/projects/intranet/client/package.json");
    reader.add(project, &processes).expect("an empty folder is fine, git clones into it");
}

#[test]
fn add_creates_the_process_folders_of_a_folder_project() {
    let (fake, reader) = fixture();
    fake.lock().dirs.insert("/home/dev/projects/local".into());

    let (project, mut processes) = declared("local", 8081, "bun run dev");
    processes.push(ProcessRequest {
        id: "client".into(),
        dir: "client".into(),
        pkgmgr: "bun".into(),
        host: "127.0.0.1".into(),
        port: 3001,
        cmd: "bun run dev --port 3001".into(),
        ..ProcessRequest::default()
    });

    reader.add(project, &processes).unwrap();

    let state = fake.lock();
    assert!(state.dirs.contains("/home/dev/projects/local/client"), "the client folder must exist: {:?}", state.mutations);
}

#[test]
fn a_command_that_died_reads_as_failed_until_it_is_stopped_or_started_again() {
    let (fake, reader) = fixture();

    let (project, processes) = declared("api", 5173, "bun run dev --port 5173");
    reader.add(project, &processes).unwrap();

    let up = reader.up("api", "").unwrap();
    assert_eq!(up.state, ProjectState::Starting, "a command that has not bound its port yet is starting");

    fake.lock().dies("api/api", 1);
    let got = project_of(&reader.snapshot().projects.unwrap(), "api");
    assert!(got.state == ProjectState::Failed && process_of(&got, "api").pid == 0, "a dead command is a failure with no pid: {got:?}");

    let again = reader.up("api", "").unwrap();
    assert_eq!(again.state, ProjectState::Starting, "up must replace the corpse and start again");

    fake.lock().dies("api/api", 0);
    let down = reader.down("api", "").unwrap();
    assert_eq!(down.state, ProjectState::Stopped, "down must close a dead window");

    let state = fake.lock();
    assert!(!state.windows.contains_key("api/api"), "the corpse must be gone: {:?}", state.mutations);
}

#[test]
fn snapshot_answers_under_three_hundred_milliseconds_with_ten_projects() {
    let fake = FakeSys::new();
    machine(&fake);

    {
        let mut state = fake.lock();
        let mut rows = String::new();

        for at in 0..10 {
            let name = format!("{}-app", char::from(b'a' + at as u8));
            let port = 3000 + at;
            rows += &format!("{name}|{name}|-|bun|127.0.0.1|{port}|{name}|bun run dev --port {port}\n");
            state.dirs.insert(format!("/home/dev/projects/{name}"));
            state.serves(&format!("{name}/{name}"), port);
        }

        state.files.insert(registry::DEFAULT_CONF.into(), rows.into_bytes());
    }

    let reader = new_reader(&fake, Registry::new(), quick());
    reader.up(ALL, "").unwrap();

    let started = std::time::Instant::now();
    let snapshot = reader.snapshot();
    let elapsed = started.elapsed();

    let projects = snapshot.projects.unwrap();
    assert_eq!(projects.len(), 10);
    for project in &projects {
        assert_eq!(project.state, ProjectState::Online, "{}", project.name);
    }

    assert!(elapsed < std::time::Duration::from_millis(300), "snapshot took {elapsed:?}, the budget is 300 ms");
}

#[test]
fn up_all_leaves_the_service_rows_to_systemd() {
    let (fake, reader) = fixture();

    reader.up(ALL, "").unwrap();

    let state = fake.lock();
    assert!(!state.windows.contains_key("shots/shots"), "a service row never gets a tmux window");
    assert!(state.windows.contains_key("web/web"), "web must have been started");
}

#[test]
fn a_service_row_is_seen_through_its_port() {
    let (fake, reader) = fixture();

    assert_eq!(project_of(&reader.snapshot().projects.unwrap(), "shots").state, ProjectState::Down);

    fake.lock().listen.insert(8099);
    assert_eq!(project_of(&reader.snapshot().projects.unwrap(), "shots").state, ProjectState::Service);
}

#[test]
fn follow_emits_the_tail_then_what_the_log_gains() {
    let fake = web_machine();
    let path = log_path("web/web");

    let grown = fake.clone();
    let grown_path = path.clone();
    let rounds = Mutex::new(0);
    let grow: Sleep = Arc::new(move |_| {
        let mut rounds = rounds.lock().unwrap();
        *rounds += 1;
        if *rounds == 1 {
            append(&grown, &grown_path, "second\n");
        }
    });

    let reader = new_reader(&fake, Registry::new(), grow);
    reader.up("web", "").unwrap();
    fake.lock().files.insert(path, b"premier\n".to_vec());

    assert_eq!(follow_all(&reader), ["premier", "second"], "the tail comes first, then what follows");
}

#[test]
fn follow_holds_a_half_line_until_its_newline() {
    let fake = web_machine();
    let path = log_path("web/web");

    let grown = fake.clone();
    let grown_path = path.clone();
    let rounds = Mutex::new(0);
    let grow: Sleep = Arc::new(move |_| {
        let mut rounds = rounds.lock().unwrap();
        *rounds += 1;
        match *rounds {
            1 => append(&grown, &grown_path, "12.8 KiB/56"),
            2 => append(&grown, &grown_path, ".5 KiB downloaded\nnext\n"),
            _ => {}
        }
    });

    let reader = new_reader(&fake, Registry::new(), grow);
    reader.up("web", "").unwrap();
    fake.lock().files.insert(path, b"premier\n".to_vec());

    assert_eq!(follow_all(&reader).join("|"), "premier|12.8 KiB/56.5 KiB downloaded|next", "a line read in two pieces travels once, whole");
}

#[test]
fn follow_outlives_a_restart_and_reads_the_new_journal_from_its_first_byte() {
    let fake = web_machine();
    let path = log_path("web/web");

    let shared: Arc<Mutex<Option<Arc<Reader>>>> = Arc::new(Mutex::new(None));
    let grown = fake.clone();
    let grown_path = path.clone();
    let late = shared.clone();
    let rounds = Mutex::new(0);
    let grow: Sleep = Arc::new(move |_| {
        let round = {
            let mut rounds = rounds.lock().unwrap();
            *rounds += 1;
            *rounds
        };
        let reader = late.lock().unwrap().clone().unwrap();

        match round {
            1 => {
                reader.down("web", "web").unwrap();
            }
            2 => {
                reader.up("web", "web").unwrap();
            }
            3 => append(&grown, &grown_path, "ready again\n"),
            _ => {}
        }
    });

    let reader = Arc::new(new_reader(&fake, Registry::new(), grow));
    *shared.lock().unwrap() = Some(reader.clone());

    reader.up("web", "").unwrap();
    fake.lock()
        .files
        .insert(path, b"=== pupitre up 2026-09-18T10:00:00Z ===\na long first run that the new journal is shorter than\n".to_vec());

    let emitted = follow_all(&reader);
    *shared.lock().unwrap() = None;

    let joined = emitted.join("\n");
    assert!(joined.contains("=== pupitre down "), "the stop marker reaches the reader: {emitted:?}");
    assert_eq!(joined.matches("=== pupitre up ").count(), 2, "the new run's start marker reaches the reader once: {emitted:?}");
    assert!(joined.ends_with("ready again"), "the new run's lines follow its marker: {emitted:?}");
}

fn redis(credentials: bool) -> Passing {
    Passing {
        package: "redis-server".into(),
        unit: "redis-server".into(),
        env_key: if credentials { "REDIS_PASSWORD".into() } else { String::new() },
        port: 6379,
        ..Passing::new("db.redis")
    }
}

#[test]
fn service_status_names_the_credential_keys_and_snapshot_does_not() {
    let (fake, _) = fixture();
    let mut catalog = Registry::new();
    catalog.register(redis(true));
    {
        let mut state = fake.lock();
        state.packages.insert("redis-server".into(), "7.0.15".into());
        state.units.insert("redis-server".into(), UnitState::Active);
    }
    let reader = new_reader(&fake, catalog, quick());

    let status = reader.service_status("db.redis").unwrap();
    assert_eq!(status.credentials.get("Mot de passe").map(String::as_str), Some("REDIS_PASSWORD"), "service.status must name the key");
    assert!(status.state == ServiceState::Running && status.port == 6379, "{status:?}");

    let services = reader.snapshot().services.unwrap();
    assert!(services.len() == 1 && services[0].credentials.is_empty(), "snapshot lists services without their credentials: {services:?}");
}

#[test]
fn a_service_says_whether_it_holds_a_process() {
    let (fake, _) = fixture();
    let mut catalog = Registry::new();
    catalog.register(redis(false));
    catalog.register(Passing::new("runtime.node"));
    {
        let mut state = fake.lock();
        state.packages.insert("redis-server".into(), "7.0.15".into());
        state.packages.insert("runtime-node".into(), "22.11.0".into());
        state.units.insert("redis-server".into(), UnitState::Active);
    }
    let reader = new_reader(&fake, catalog, quick());

    let runs: BTreeMap<String, bool> = reader.snapshot().services.unwrap().into_iter().map(|service| (service.id, service.runs)).collect();
    assert!(runs["db.redis"] && !runs["runtime.node"], "runs is the manifest's own answer, got {runs:?}");

    assert!(!reader.service_status("runtime.node").unwrap().runs, "service.status must agree with the snapshot");
}

#[test]
fn a_service_names_the_account_its_manifest_declares() {
    let (fake, _) = fixture();
    let mut catalog = Registry::new();
    catalog.register(Passing {
        package: "tunnel".into(),
        unit: "tunnel".into(),
        connection: CONNECTION_CLOUDFLARE.into(),
        ..Passing::new("exposure.tunnel")
    });
    catalog.register(Passing { package: "redis-server".into(), unit: "redis-server".into(), ..Passing::new("db.redis") });
    {
        let mut state = fake.lock();
        state.packages.insert("tunnel".into(), "2025.1.0".into());
        state.packages.insert("redis-server".into(), "7.0.15".into());
        state.units.insert("tunnel".into(), UnitState::Active);
        state.units.insert("redis-server".into(), UnitState::Active);
    }
    let reader = new_reader(&fake, catalog, quick());

    let connections: BTreeMap<String, String> =
        reader.snapshot().services.unwrap().into_iter().map(|service| (service.id, service.connection)).collect();
    assert!(
        connections["exposure.tunnel"] == CONNECTION_CLOUDFLARE && connections["db.redis"].is_empty(),
        "connection is the manifest's own answer, got {connections:?}"
    );
}

#[test]
fn service_status_refuses_what_is_not_installed() {
    let (fake, _) = fixture();

    let mut catalog = Registry::new();
    catalog.register(Passing::new("db.redis"));
    assert!(new_reader(&fake, catalog, quick()).service_status("db.redis").is_err(), "a module that is not installed has no status");

    let mut catalog = Registry::new();
    catalog.register(Passing::new("db.redis"));
    assert_eq!(code(new_reader(&fake, catalog, quick()).service_status("db.ghost")), ErrorCode::ServiceNotFound);
}

#[test]
fn url_prefers_the_tunnel_when_the_machine_has_a_domain() {
    let (fake, reader) = fixture();

    assert_eq!(reader.url("web").unwrap(), "http://127.0.0.1:3000", "with no domain the local address is the only true one");

    fake.lock().files.insert("/etc/pupitre/env".into(), b"PUPITRE_DOMAIN=dev.example.org\n".to_vec());
    assert_eq!(reader.url("web").unwrap(), "https://web.dev.example.org");
}

#[test]
fn install_runs_the_derived_command_in_the_project_folder() {
    let (fake, reader) = fixture();

    let installed = reader.install(&Channel::background(), "web", "", &mut |_| {}).unwrap();
    assert!(installed.len() == 1 && installed[0].process == "web" && installed[0].command == "bun install", "{installed:?}");

    let state = fake.lock();
    let last = state.calls.last().unwrap();
    assert!(last.user == "dev" && last.dir == "/home/dev/projects/web", "the install runs as dev in the project's folder: {last:?}");
    assert_eq!(last.argv.join(" "), "zsh -lc bun install", "the declared line travels as one word");
}

#[test]
fn debug_restarts_the_project_under_the_declared_port() {
    let (fake, reader) = fixture();
    fake.lock().files.insert("/etc/pupitre/env".into(), b"PUPITRE_DEBUG_PORTS=\"web/web:5005 api/api:5006\"\n".to_vec());

    reader.up("web", "").unwrap();

    let debug = reader.debug("web", "web").unwrap();

    contract::validate_value("ProjectDebugResult", &debug).expect("the result violates the contract");
    assert!(debug.debug_port == 5005 && debug.port == 3000 && debug.state == ProcessState::Online, "{debug:?}");

    let sent = fake.lock().commands().join("\n");
    assert!(
        sent.contains("bun run dev --port 3000 -PdebugPort=5005"),
        "the debug agent must be passed to the project's own command:\n{sent}"
    );
}

#[test]
fn debug_refuses_a_project_the_machine_declares_no_port_for() {
    let (fake, reader) = fixture();
    fake.lock().files.insert("/etc/pupitre/env".into(), b"PUPITRE_DEBUG_PORTS=\"api/api:5006\"\n".to_vec());

    assert_eq!(code(reader.debug("web", "web")), ErrorCode::BadRequest);
    assert!(!fake.lock().windows.contains_key("web/web"), "a refused debug must leave the project exactly as it was");
}

#[test]
fn debug_leaves_the_service_rows_to_systemd() {
    let (fake, reader) = fixture();
    fake.lock().files.insert("/etc/pupitre/env".into(), b"PUPITRE_DEBUG_PORTS=\"shots/shots:5005\"\n".to_vec());

    assert_eq!(code(reader.debug("shots", "shots")), ErrorCode::BadRequest);
}

#[test]
fn an_unknown_project_is_refused_everywhere() {
    let (_, reader) = fixture();

    let codes = [
        ("up", code(reader.up("ghost", ""))),
        ("down", code(reader.down("ghost", ""))),
        ("logs", code(reader.logs("ghost", "ghost", 0))),
        ("url", code(reader.url("ghost"))),
        ("remove", code(reader.remove("ghost"))),
        ("debug", code(reader.debug("ghost", "ghost"))),
        ("process", code(reader.up("web", "ghost"))),
    ];

    for (label, got) in codes {
        assert_eq!(got, ErrorCode::ProjectNotFound, "{label}");
    }
}

#[test]
fn a_service_is_unconfigured_when_the_engine_left_it_for_later() {
    let (fake, _) = fixture();
    let mut catalog = Registry::new();
    catalog.register(redis(true));
    catalog.register(Passing::new("tool.demo"));
    {
        let mut state = fake.lock();
        state.packages.insert("redis-server".into(), "7.0.15".into());
        state.packages.insert("tool-demo".into(), "1.0".into());
        state.units.insert("redis-server".into(), UnitState::Active);
    }

    let reader = Reader::new(Options {
        sys: Some(Arc::new(fake.clone())),
        now: Some(modtest::clock(Duration::milliseconds(1))),
        registry: Some(Arc::new(catalog)),
        license: Some(Arc::new(|| License::Dev)),
        agent_version: "0.0.0-test".into(),
        deferred: Some(Arc::new(|| vec!["tool.demo".to_string()])),
        ..Options::default()
    });

    let configured: BTreeMap<String, bool> =
        reader.snapshot().services.unwrap().into_iter().map(|service| (service.id, service.configured)).collect();
    assert!(configured["db.redis"] && !configured["tool.demo"], "configured says what the engine left for later, got {configured:?}");

    assert!(!reader.service_status("tool.demo").unwrap().configured, "service.status must agree with the snapshot");

    // A reader without an engine behind it has nothing deferred to report.
    let (_, alone) = fixture();
    assert!(alone.snapshot().services.is_some(), "a snapshot always lists services");
}

#[test]
fn add_hands_the_project_folders_to_their_user() {
    let (fake, reader) = fixture();

    let (project, processes) = declared("api", 5173, "bun run dev --port 5173");
    reader.add(project, &processes).unwrap();

    let state = fake.lock();
    for dir in ["/home/dev/projects", "/home/dev/projects/api"] {
        assert!(
            state.dirs.contains(dir) && state.owners.get(dir).map(String::as_str) == Some("dev:dev"),
            "{dir} must exist and belong to dev, got owner={:?}",
            state.owners.get(dir)
        );
    }
}

#[test]
fn add_points_a_localhost_host_at_the_loopback_and_remove_forgets_it() {
    let (fake, reader) = fixture();
    fake.lock().files.insert("/etc/hosts".into(), b"127.0.0.1 localhost\n::1 localhost ip6-localhost\n".to_vec());
    let hosts = || String::from_utf8(fake.lock().files["/etc/hosts"].clone()).unwrap();

    for (at, (name, host)) in [("shop", "shop.localhost"), ("api", "127.0.0.1"), ("box", "box.localhost")].into_iter().enumerate() {
        let (project, mut processes) = declared(name, 5173 + at as i64, "bun run dev");
        processes[0].host = host.into();
        reader.add(project, &processes).unwrap();
    }

    assert_eq!(
        hosts(),
        "127.0.0.1 localhost\n::1 localhost ip6-localhost\n# >>> pupitre projects >>>\n127.0.0.1 box.localhost\n127.0.0.1 shop.localhost\n# <<< pupitre projects <<<\n"
    );

    reader.remove("shop").unwrap();

    assert_eq!(
        hosts(),
        "127.0.0.1 localhost\n::1 localhost ip6-localhost\n# >>> pupitre projects >>>\n127.0.0.1 box.localhost\n# <<< pupitre projects <<<\n"
    );

    let (out, mut processes) = declared("out", 5180, "bun run dev");
    processes[0].host = "shop.example.org".into();
    assert!(reader.add(out, &processes).is_err(), "a host that is neither the loopback nor a .localhost name must be refused");
}

#[test]
fn sync_hands_a_root_owned_folder_back_before_cloning() {
    let (fake, reader) = fixture();
    {
        let mut state = fake.lock();
        state.files.insert(registry::DEFAULT_CONF.into(), b"api|api|https://github.com/me/api|none|127.0.0.1|5173|-|sleep 1\n".to_vec());
        state.dirs.insert("/home/dev/projects/api".into());
        state.owners.insert("/home/dev/projects/api".into(), "root:root".into());
    }

    let synced = reader.sync(&Channel::background(), "api", &mut |_| {}).unwrap();

    let state = fake.lock();
    let owner = state.owners.get("/home/dev/projects/api").cloned().unwrap_or_default();
    assert!(
        synced.pulled && owner == "dev:dev",
        "the folder must belong to dev before the clone: pulled={} owner={owner:?}",
        synced.pulled
    );

    let clone = state.calls.iter().rfind(|call| call.argv.len() > 3 && call.argv[0] == "git" && call.argv[3] == "clone").expect("a clone");
    assert!(
        clone.user == "dev" && clone.argv.last().map(String::as_str) == Some("/home/dev/projects/api"),
        "the clone runs as dev into the project folder, got {clone:?}"
    );
}

#[test]
fn install_hands_the_output_over_line_by_line() {
    let (fake, reader) = fixture();
    fake.lock().replies.insert("zsh".into(), "bun install v1.2.3\n42 packages installed\n".into());

    let mut lines = Vec::new();
    reader.install(&Channel::background(), "web", "", &mut |line| lines.push(line.to_string())).unwrap();

    assert_eq!(lines.join("|"), "bun install v1.2.3|42 packages installed");
}

fn locked_reader(sys: Arc<dyn Sys>, dir: &tempfile::TempDir) -> (Reader, sys::lock::Held) {
    let path = dir.path().join("project-install.lock").to_string_lossy().into_owned();
    let held = sys::lock::acquire(&path).unwrap().expect("the lock could not be taken");

    (locked_at(sys, path), held)
}

fn locked_at(sys: Arc<dyn Sys>, path: String) -> Reader {
    Reader::new(Options {
        sys: Some(sys),
        now: Some(modtest::clock(Duration::milliseconds(1))),
        registry: Some(Arc::new(Registry::new())),
        license: Some(Arc::new(|| License::Dev)),
        agent_version: "0.0.0-test".into(),
        follow: FollowOptions { sleep: Some(quick()), ..FollowOptions::default() },
        install_lock: path,
        ..Options::default()
    })
}

#[test]
fn an_install_already_running_answers_busy() {
    let (fake, _) = fixture();
    let dir = tempfile::tempdir().unwrap();
    let (reader, _held) = locked_reader(Arc::new(fake), &dir);

    let refused = refusal(reader.install(&Channel::background(), "web", "", &mut |_| {}));
    assert_eq!(refused.code, ErrorCode::Busy, "a second install must be refused as busy");
}

#[test]
fn a_pull_on_a_busy_machine_answers_busy() {
    let (fake, _) = fixture();
    let dir = tempfile::tempdir().unwrap();
    let (reader, _held) = locked_reader(Arc::new(fake), &dir);

    let refused = refusal(reader.pull("web"));
    assert_eq!(refused.code, ErrorCode::Busy, "a pull against a running install must be refused as busy");
}

/// Streams nothing until the command's channel is cut, then fails as a killed process does.
struct Waiting(FakeSys);

impl Sys for Waiting {
    fn run(&self, cmd: Command) -> sys::Result<Output> {
        self.0.run(cmd)
    }

    fn stream(&self, cmd: Command, emit: &mut dyn FnMut(&str)) -> sys::Result<()> {
        let Some(channel) = cmd.context.clone() else {
            return self.0.stream(cmd, emit);
        };

        while !channel.is_done() {
            channel.wait(std::time::Duration::from_millis(10));
        }

        Err(sys::Error::message("killed with its channel"))
    }

    fn read_file(&self, path: &str) -> sys::Result<Vec<u8>> {
        self.0.read_file(path)
    }

    fn read_file_in(&self, root: &str, rel: &str) -> sys::Result<Vec<u8>> {
        self.0.read_file_in(root, rel)
    }

    fn list_in(&self, root: &str, rel: &str) -> sys::Result<Vec<Node>> {
        self.0.list_in(root, rel)
    }

    fn stat_in(&self, root: &str, rel: &str) -> sys::Result<Node> {
        self.0.stat_in(root, rel)
    }

    fn write_file_in(&self, root: &str, rel: &str, owner: &str, data: &[u8]) -> sys::Result<()> {
        self.0.write_file_in(root, rel, owner, data)
    }

    fn mkdir_in(&self, root: &str, rel: &str, owner: &str) -> sys::Result<()> {
        self.0.mkdir_in(root, rel, owner)
    }

    fn rename_in(&self, root: &str, from: &str, to: &str) -> sys::Result<()> {
        self.0.rename_in(root, from, to)
    }

    fn remove_in(&self, root: &str, rel: &str, recursive: bool) -> sys::Result<()> {
        self.0.remove_in(root, rel, recursive)
    }

    fn create_in(&self, root: &str, rel: &str, owner: &str) -> sys::Result<Box<dyn Write + Send>> {
        self.0.create_in(root, rel, owner)
    }

    fn read_dir(&self, path: &str) -> sys::Result<Vec<Entry>> {
        self.0.read_dir(path)
    }

    fn write_file(&self, path: &str, data: &[u8], mode: u32) -> sys::Result<()> {
        self.0.write_file(path, data, mode)
    }

    fn append_file(&self, path: &str, data: &[u8], owner: &str) -> sys::Result<()> {
        self.0.append_file(path, data, owner)
    }

    fn stat(&self, path: &str) -> sys::Result<(i64, OffsetDateTime)> {
        self.0.stat(path)
    }

    fn remove(&self, path: &str) -> sys::Result<()> {
        self.0.remove(path)
    }

    fn exists(&self, path: &str) -> sys::Result<bool> {
        self.0.exists(path)
    }

    fn chown(&self, path: &str, user: &str, group: &str) -> sys::Result<()> {
        self.0.chown(path, user, group)
    }

    fn owner(&self, path: &str) -> sys::Result<String> {
        self.0.owner(path)
    }

    fn mkdir_all(&self, path: &str, mode: u32) -> sys::Result<()> {
        self.0.mkdir_all(path, mode)
    }

    fn signal(&self, pid: i32, owner: &str, signal: i32) -> sys::Result<()> {
        self.0.signal(pid, owner, signal)
    }

    fn ranged(&self) -> Option<&dyn Ranged> {
        self.0.ranged()
    }
}

#[test]
fn the_install_ends_with_the_channel_that_asked_for_it() {
    let (fake, _) = fixture();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("project-install.lock").to_string_lossy().into_owned();
    let reader = locked_at(Arc::new(Waiting(fake)), path);

    let (channel, cancel) = Channel::background().with_cancel();
    let (done, finished) = mpsc::channel();

    std::thread::spawn(move || {
        let failed = reader.install(&channel, "web", "", &mut |_| {}).is_err();
        let _ = done.send(failed);
    });

    cancel.cancel();

    let failed = finished.recv_timeout(std::time::Duration::from_secs(2)).expect("the install kept running after its channel was cut");
    assert!(failed, "an install killed with its channel reports the failure, not a success");
}

#[test]
fn the_reader_reads_the_modules_on_the_engines_install_file() {
    let (fake, _) = fixture();
    let mut catalog = Registry::new();
    catalog.register(Passing { unit: "demo".into(), versioned: true, ..Passing::new("db.demo") });
    let catalog = Arc::new(catalog);
    {
        let mut state = fake.lock();
        state.packages.insert(format!("db-demo-{OTHER_VERSION}"), "1.0".into());
        state.files.insert(
            "/srv/pupitre/install.json".into(),
            format!(r#"{{"modules":["db.demo"],"config":{{"db.demo":{{"version":"{OTHER_VERSION}"}}}}}}"#).into_bytes(),
        );
    }

    let mut engine = Engine::new(catalog.clone(), Arc::new(fake.clone()));
    engine.install_path = "/srv/pupitre/install.json".into();
    engine.agent_version = "0.0.0-test".into();
    let reader = Reader::from_engine(
        &Arc::new(engine),
        Options { follow: FollowOptions { sleep: Some(quick()), ..FollowOptions::default() }, ..Options::default() },
    );

    reader
        .service_status("db.demo")
        .expect("the module installed on the remembered version must be found through the engine's install file");

    let alone = Reader::new(Options {
        sys: Some(Arc::new(fake)),
        registry: Some(catalog),
        follow: FollowOptions { sleep: Some(quick()), ..FollowOptions::default() },
        ..Options::default()
    });
    assert!(alone.service_status("db.demo").is_err(), "a reader given no install file reads the default one, where nothing is remembered");
}
