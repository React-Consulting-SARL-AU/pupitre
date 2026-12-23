use contract::{ProjectState, Route, validate_value};
use modtest::FakeSys;
use registry::RouteRequest;

use super::*;

pub(super) const DOMAIN: &str = "flyleaf.dev";

pub(super) fn published() -> (FakeSys, Reader) {
    let (fake, reader) = fixture();
    set_domain(&fake, DOMAIN);

    (fake, reader)
}

pub(super) fn set_domain(fake: &FakeSys, domain: &str) {
    fake.lock().files.insert(sys::env::PATH.into(), format!("{}={domain}\n", sys::env::DOMAIN_KEY).into_bytes());
}

pub(super) fn turbo() -> registry::Project {
    registry::Project { name: "shop".into(), dir: "shop".into(), ..registry::Project::default() }
}

pub(super) fn running(cmd: &str, routes: Vec<RouteRequest>) -> Vec<ProcessRequest> {
    vec![ProcessRequest {
        id: "shop".into(),
        dir: registry::ROOT_DIR.into(),
        pkgmgr: "bun".into(),
        host: "127.0.0.1".into(),
        port: 3100,
        cmd: cmd.into(),
        routes,
        ..ProcessRequest::default()
    }]
}

pub(super) fn mail() -> ProcessRequest {
    ProcessRequest {
        id: "mail".into(),
        dir: "apps/mail".into(),
        pkgmgr: "bun".into(),
        host: "127.0.0.1".into(),
        port: 3105,
        cmd: "bun run dev --port 3105".into(),
        ..ProcessRequest::default()
    }
}

fn request(label: &str, port: i64, subdomain: &str) -> RouteRequest {
    RouteRequest { label: label.into(), port, subdomain: subdomain.into(), ..RouteRequest::default() }
}

pub(super) fn refusal<T: std::fmt::Debug>(result: Result<T>) -> protocol::Error {
    match result {
        Err(error) => error.downcast_ref::<protocol::Error>().unwrap_or_else(|| panic!("expected a protocol error, got {error}")).clone(),
        Ok(value) => panic!("expected a protocol error, got {value:?}"),
    }
}

pub(super) fn mutations_since(fake: &FakeSys, before: usize) -> Vec<String> {
    fake.lock().mutations[before..].to_vec()
}

fn processes(list: Vec<ProcessRequest>) -> UpdatePatch {
    UpdatePatch { processes: Some(list), ..UpdatePatch::default() }
}

#[test]
fn add_resolves_each_name_on_the_web_once_from_the_domain() {
    let (fake, reader) = published();

    let routes = vec![request("web", 3100, "shop"), request("api", 3101, "api-shop"), request("docs", 3102, "")];
    let added = reader.add(turbo(), &running("bun run turbo run dev", routes)).unwrap();

    validate_value("ProjectAddResult", &added).unwrap();

    let routes = process_of(&added.project, "shop").routes.unwrap();
    let want = vec![
        Route { label: "web".into(), port: 3100, hostname: format!("shop.{DOMAIN}") },
        Route { label: "api".into(), port: 3101, hostname: format!("api-shop.{DOMAIN}") },
        Route { label: "docs".into(), port: 3102, hostname: String::new() },
    ];
    assert_eq!(routes, want);

    assert_eq!(added.project.url, format!("https://shop.{DOMAIN}"), "the address is the hostname of the main port's route");
    assert_eq!(process_of(&added.project, "shop").url, added.project.url);

    let local = String::from_utf8(fake.lock().files[registry::DEFAULT_LOCAL].clone()).unwrap();
    assert!(local.contains(r#""hostname": "api-shop.flyleaf.dev""#), "the hostname must be stored whole:\n{local}");
}

#[test]
fn the_address_comes_from_the_stored_hostname_not_from_the_domain_of_the_day() {
    let (fake, reader) = published();

    reader.add(turbo(), &running("bun run turbo run dev", vec![request("web", 3100, "shop")])).unwrap();

    set_domain(&fake, "other.example");

    assert_eq!(reader.url("shop").unwrap(), format!("https://shop.{DOMAIN}"));
    assert_eq!(project_of(&reader.snapshot().projects.unwrap(), "shop").url, format!("https://shop.{DOMAIN}"));
}

#[test]
fn add_refuses_a_subdomain_when_the_machine_has_no_domain() {
    let (fake, reader) = fixture();

    let failure = refusal(reader.add(turbo(), &running("bun run turbo run dev", vec![request("web", 3100, "shop")])));

    assert!(
        !failure.fix.is_empty() && failure.message.contains("shop"),
        "the refusal must name the subdomain and say what to do: {failure:?}"
    );
    assert!(!fake.lock().files.contains_key(registry::DEFAULT_LOCAL), "a refused project must not be written");
}

#[test]
fn update_replaces_the_routes_without_restarting_the_project() {
    let (fake, reader) = published();
    fake.lock().serves("shop/shop", 3100);

    reader.add(turbo(), &running("bun run turbo run dev", vec![request("web", 3100, "shop"), request("api", 3101, "api-shop")])).unwrap();
    reader.up("shop", "").unwrap();
    let before = fake.lock().mutations.len();

    let changed = running("bun run turbo run dev", vec![request("web", 3100, "boutique"), request("docs", 3102, "")]);
    let updated = reader.update("shop", processes(changed)).unwrap();

    validate_value("ProjectUpdateResult", &updated).unwrap();

    let routes = process_of(&updated.project, "shop").routes.unwrap();
    assert!(routes.len() == 2 && routes[0].hostname == format!("boutique.{DOMAIN}") && routes[1].hostname.is_empty(), "{routes:?}");
    assert_eq!(updated.project.url, format!("https://boutique.{DOMAIN}"));
    assert_eq!(updated.project.state, ProjectState::Online, "the project keeps running");

    let mutations = mutations_since(&fake, before);
    assert!(
        !mutations.iter().any(|mutation| mutation.starts_with("tmux kill-window") || mutation.starts_with("tmux new-window")),
        "a route changes nothing of what runs: {mutations:?}"
    );

    let got = process_of(&project_of(&reader.snapshot().projects.unwrap(), "shop"), "shop").routes.unwrap();
    assert!(got.len() == 2 && got[0].label == "web", "the snapshot reads the new routes: {got:?}");
}

#[test]
fn update_restarts_the_process_only_when_its_command_changed_and_it_was_running() {
    let (fake, reader) = published();
    fake.lock().serves("shop/shop", 3100);

    reader.add(turbo(), &running("bun run turbo run dev", Vec::new())).unwrap();

    let cmd = "bun run dev --port 3100";
    let stopped = reader.update("shop", processes(running(cmd, Vec::new()))).unwrap();
    assert_eq!(stopped.project.state, ProjectState::Stopped, "a stopped project takes its new command and stays stopped");
    assert_eq!(process_of(&stopped.project, "shop").cmd, cmd);

    reader.up("shop", "").unwrap();
    let before = fake.lock().mutations.len();

    let restarted = reader.update("shop", processes(running("bun run dev --host 127.0.0.1 --port 3100", Vec::new()))).unwrap();
    assert_eq!(restarted.project.state, ProjectState::Online, "the project comes back online on its new command");

    let mutations = mutations_since(&fake, before).join("\n");
    assert!(
        mutations.contains("tmux kill-window shop/shop") && mutations.contains("tmux new-window shop/shop"),
        "a changed command restarts the window: {mutations}"
    );

    let before = fake.lock().mutations.len();
    reader.update("shop", UpdatePatch { branch: Some("release/2.0".into()), ..UpdatePatch::default() }).unwrap();

    let mutations = mutations_since(&fake, before);
    assert!(!mutations.iter().any(|mutation| mutation.starts_with("tmux")), "a branch changes nothing of what runs: {mutations:?}");
}

#[test]
fn update_starts_nothing_for_a_new_process_and_stops_a_process_that_leaves() {
    let (fake, reader) = published();
    {
        let mut state = fake.lock();
        state.serves("shop/shop", 3100);
        state.serves("shop/mail", 3105);
        state.dirs.insert("/home/dev/projects/shop/apps/mail".into());
    }

    reader.add(turbo(), &running("bun run turbo run dev", Vec::new())).unwrap();
    reader.up("shop", "").unwrap();

    let mut both = running("bun run turbo run dev", Vec::new());
    both.push(mail());
    let before = fake.lock().mutations.len();

    let updated = reader.update("shop", processes(both)).unwrap();
    assert_eq!(updated.project.state, ProjectState::Partial, "{updated:?}");
    assert_eq!(process_of(&updated.project, "mail").state, contract::ProcessState::Stopped);
    assert_eq!(process_of(&updated.project, "shop").state, contract::ProcessState::Online);

    let mutations = mutations_since(&fake, before);
    assert!(!mutations.iter().any(|mutation| mutation.starts_with("tmux")), "declaring a process touches nothing that runs: {mutations:?}");

    reader.up("shop", "mail").unwrap();
    assert_eq!(project_of(&reader.snapshot().projects.unwrap(), "shop").state, ProjectState::Online);

    let updated = reader.update("shop", processes(running("bun run turbo run dev", Vec::new()))).unwrap();

    assert!(!fake.lock().windows.contains_key("shop/mail"), "a process that leaves the list is stopped");
    assert_eq!(updated.project.processes.unwrap().len(), 1);
    assert_eq!(updated.project.state, ProjectState::Online);
}

#[test]
fn update_refuses_an_unknown_project_and_a_foreign_hostname() {
    let (_, reader) = published();

    assert_eq!(code(reader.update("ghost", UpdatePatch::default())), ErrorCode::ProjectNotFound);

    reader.add(turbo(), &running("bun run turbo run dev", Vec::new())).unwrap();

    let foreign = running(
        "bun run turbo run dev",
        vec![RouteRequest { label: "web".into(), port: 3100, hostname: "shop.elsewhere.org".into(), ..RouteRequest::default() }],
    );
    let failure = refusal(reader.update("shop", processes(foreign)));

    assert!(failure.fix.contains(DOMAIN), "the fix must name the domain to use: {failure:?}");
}

#[test]
fn the_affixes_of_the_server_then_of_the_project_go_around_a_subdomain() {
    let (fake, reader) = published();
    let hostnames = |project: &contract::Project| -> Vec<String> {
        process_of(project, "shop").routes.unwrap().into_iter().map(|route| route.hostname).collect()
    };

    sys::env::set(&sys::fake::SysContext::new(&fake), sys::env::NAME_SUFFIX_KEY, "dev").unwrap();

    let routes = vec![request("web", 3100, "shop"), request("api", 3101, "api-dev")];
    let added = reader.add(turbo(), &running("bun run turbo run dev", routes)).unwrap();
    assert_eq!(hostnames(&added.project), [format!("shop-dev.{DOMAIN}"), format!("api-dev.{DOMAIN}")]);
    assert_eq!(added.project.naming, None);

    let patch = UpdatePatch {
        naming: Some(registry::Naming::new("", "acme")),
        ..processes(running("bun run turbo run dev", vec![request("web", 3100, "shop-dev"), request("docs", 3102, "docs")]))
    };
    let updated = reader.update("shop", patch).unwrap();
    validate_value("ProjectUpdateResult", &updated).unwrap();
    assert_eq!(hostnames(&updated.project), [format!("shop-acme.{DOMAIN}"), format!("docs-acme.{DOMAIN}")]);

    let environment = reader.registry().environment_document();
    let root = environment.at("/home/dev/projects/shop");
    assert!(root.contains(&format!("PUPITRE_PROJECT_URL=https://shop-acme.{DOMAIN}")), "{root:?}");

    let routed = processes(running("bun run turbo run dev", vec![request("web", 3100, "shop"), request("api", 3101, "api")]));
    let updated = reader.update("shop", routed).unwrap();
    assert_eq!(hostnames(&updated.project), [format!("shop-acme.{DOMAIN}"), format!("api-acme.{DOMAIN}")]);
}
