use std::collections::BTreeSet;
use std::fmt::Write as _;

use contract::{ErrorCode, REMEDY_PORT_TAKEN};
use sys::fake::{FakeSys, SysContext};

use super::*;

mod affixes;
mod environment;

const DOMAIN: &str = "flyleaf.dev";

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(golden::testdata().join("internal/registry/testdata").join(name)).unwrap()
}

fn domain_file() -> Vec<u8> {
    format!("{}={DOMAIN}\n", sys::env::DOMAIN_KEY).into_bytes()
}

fn loaded() -> (FakeSys, File) {
    let fake = FakeSys::new();

    {
        let mut state = fake.lock();
        state.files.insert(DEFAULT_CONF.into(), fixture("projects.conf"));
        state.files.insert(DEFAULT_LOCAL.into(), fixture("projects.local.json"));
        state.files.insert(sys::env::PATH.into(), domain_file());
    }

    let file = reload(&fake);

    (fake, file)
}

fn reload(fake: &FakeSys) -> File {
    File::load(&SysContext::new(fake), &Paths::default())
}

fn conf(fake: &FakeSys, lines: &[&str]) {
    fake.lock().files.insert(DEFAULT_CONF.into(), lines.join("\n").into_bytes());
}

fn local(fake: &FakeSys) -> String {
    String::from_utf8(fake.lock().files[DEFAULT_LOCAL].clone()).unwrap()
}

pub(crate) fn route(label: &str, port: i64, hostname: &str) -> Route {
    Route { label: label.into(), port, hostname: hostname.into() }
}

pub(crate) fn single(name: &str, dir: &str, port: i64, cmd: &str, routes: Vec<Route>) -> Project {
    Project {
        name: name.into(),
        dir: dir.into(),
        processes: vec![Process {
            id: label_from(name),
            dir: ROOT_DIR.into(),
            pkgmgr: "bun".into(),
            host: LOOPBACK.into(),
            port,
            routes,
            cmd: cmd.into(),
            ..Process::default()
        }],
        ..Project::default()
    }
}

fn process<'a>(project: &'a Project, id: &str) -> &'a Process {
    project.process(id).unwrap_or_else(|| panic!("no process {id} in {project:?}"))
}

fn listening(ports: &[i64]) -> Vec<u8> {
    let mut table = String::from("  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n");

    for (at, port) in ports.iter().enumerate() {
        writeln!(
            table,
            "   {at}: 0100007F:{port:04X} 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 {} 1 0000 100 0 0 10 0",
            12345 + at
        )
        .unwrap();
    }

    table.into_bytes()
}

fn refusal(error: Error) -> protocol::Error {
    match error {
        Error::Refused(refusal) => refusal,
        Error::Sys(error) => panic!("expected a protocol error, got {error}"),
    }
}

fn add(fake: &FakeSys, file: &mut File, project: Project) -> Result<(), Error> {
    file.add(&SysContext::new(fake), project)
}

#[test]
fn load_reads_the_repository_registry() {
    let fake = FakeSys::new();
    fake.lock().files.insert(DEFAULT_CONF.into(), fixture("projects.conf"));

    let file = reload(&fake);

    assert_eq!(file.projects.len(), 2, "want the two uncommented rows: {:?}", file.projects);

    let shots = &file.projects[1];
    assert!(shots.name == "shots" && shots.processes.len() == 1 && shots.is_service(), "unexpected row: {shots:?}");

    let only = &shots.processes[0];
    assert!(
        only.id == "shots" && only.pkgmgr == "service" && only.port == 8099 && only.cmd == "-" && only.dir == ROOT_DIR,
        "a row is a project of one process, its columns kept verbatim: {only:?}"
    );
    assert_eq!(only.routes, [route("shots", 8099, "")], "a subdomain is a route, without a hostname while the machine has no domain");

    let api = &file.projects[0];
    assert!(
        api.name == "api"
            && api.dir == "api-server"
            && api.repo == "https://github.com/me/api-server"
            && process(api, "api").dir == "server",
        "the first segment of a row's folder is the repository, the rest the process's folder: {api:?}"
    );
}

#[test]
fn rows_of_one_repository_become_one_project() {
    let fake = FakeSys::new();
    conf(
        &fake,
        &[
            "shop|shop/apps/web|https://github.com/me/shop|bun|127.0.0.1|3100|shop-web|bun run dev --port 3100",
            "other|other|-|bun|127.0.0.1|3300|-|bun run dev",
            "shop-mail|shop|-|none|127.0.0.1|3101|shop-mail|bun --cwd=apps/mail run dev -- --port 3101",
        ],
    );
    fake.lock().files.insert(sys::env::PATH.into(), domain_file());

    let file = reload(&fake);
    let names: Vec<&str> = file.projects.iter().map(|project| project.name.as_str()).collect();
    assert_eq!(names, ["shop", "other"]);

    let shop = &file.projects[0];
    assert!(shop.dir == "shop" && shop.repo == "https://github.com/me/shop" && shop.processes.len() == 2, "unexpected project: {shop:?}");

    let web = process(shop, "shop");
    assert!(web.dir == "apps/web" && web.port == 3100 && web.routes[0].hostname == format!("shop-web.{DOMAIN}"), "{web:?}");

    let mail = process(shop, "shop-mail");
    assert!(mail.dir == ROOT_DIR && mail.pkgmgr == "none", "{mail:?}");

    let row = |name: &str, dir: &str, pkgmgr: &str, port: i64, cmd: &str| Row {
        name: name.into(),
        dir: dir.into(),
        pkgmgr: pkgmgr.into(),
        host: LOOPBACK.into(),
        port,
        cmd: cmd.into(),
        ..Row::default()
    };

    let (projects, windows) = group(&[
        row("api", "api-server/server", "gradle", 8080, "./gradlew bootRun"),
        row("api-web", "api-server/client", "pnpm", 5180, "pnpm run dev"),
        row("api-server", "elsewhere", "bun", 3000, "bun run dev"),
    ]);

    let names: Vec<&str> = projects.iter().map(|project| project.name.as_str()).collect();
    assert_eq!(names, ["api", "api-server"], "a folder name another row holds falls back to the first row");
    assert_eq!(windows["api"], "api/api");
    assert_eq!(windows["api-web"], "api/api-web");
    assert_eq!(windows["api-server"], "api-server/api-server");
}

#[test]
fn the_repository_registry_takes_the_domain_of_the_machine() {
    let (_, file) = loaded();

    let shots = file.get("shots").unwrap();
    assert_eq!(shots.processes[0].routes, [route("shots", 8099, &format!("shots.{DOMAIN}"))]);

    let routes = shots.contract(PROJECTS_DIR).processes.unwrap()[0].routes.clone().unwrap();
    assert!(routes.len() == 1 && routes[0].hostname == format!("shots.{DOMAIN}"), "the contract must carry the route: {routes:?}");
}

#[test]
fn local_rows_win_on_equal_names() {
    let (_, file) = loaded();

    assert!(file.get("web").unwrap().local, "a row of the local file is local");

    let api = file.get("api").unwrap();
    assert_eq!(process(api, "api").port, 8081, "the local row wins");
    assert!(api.local, "a shadowed row becomes local");
}

#[test]
fn order_follows_first_appearance() {
    let (_, file) = loaded();

    let names: Vec<&str> = file.projects.iter().map(|project| project.name.as_str()).collect();
    assert_eq!(names.join(" "), "api shots web scratch");
}

#[test]
fn port_keeps_only_its_number() {
    let fake = FakeSys::new();
    conf(&fake, &["mail|web/apps/mail|-|pnpm|127.0.0.1|https:5180|mail|pnpm run dev --port 5180\n"]);

    assert_eq!(reload(&fake).get("mail").unwrap().processes[0].port, 5180, "https:5180 must read as 5180");
}

#[test]
fn the_local_registry_is_one_json_document() {
    let (_, file) = loaded();

    let web = file.get("web").unwrap();
    assert!(web.local && web.repo == "https://github.com/me/web" && web.processes.len() == 2, "unexpected row: {web:?}");

    let routes = &process(web, "web").routes;
    assert!(routes.len() == 2 && routes[1] == route("admin", 3010, &format!("admin-web.{DOMAIN}")), "every route is read: {routes:?}");

    let mail = process(web, "mail");
    assert!(mail.dir == "apps/mail" && mail.pkgmgr == "pnpm", "every process is read: {mail:?}");
    assert_eq!(file.get("scratch").unwrap().processes[0].dir, ROOT_DIR, "a process without a folder runs from the project's own");

    assert!(parse_local(b"web|web|-|bun|127.0.0.1|3000|web|bun run dev\n").is_err(), "the local file is read as JSON, and as nothing else");
}

#[test]
fn install_command_is_derived_when_the_column_is_empty() {
    let (_, file) = loaded();

    for (window, want) in [
        ("web/web", "bun install"),
        ("api/api", "./gradlew --version"),
        ("web/mail", "pnpm install"),
        ("scratch/scratch", ""),
        ("shots/shots", ""),
    ] {
        let (name, id) = split_window(window).unwrap();
        let project = file.get(name).unwrap_or_else(|| panic!("{name} missing from the registry"));

        assert_eq!(process(project, id).install_command(), want, "{window}");
    }
}

#[test]
fn install_column_wins_over_the_derived_command() {
    let (_, file) = loaded();

    assert_eq!(file.get("scratch").unwrap().processes[0].install, "", "scratch has no install column");

    let mut python = process(file.get("api").unwrap(), "api").clone();
    python.install = "python3 -m venv .venv".into();

    assert_eq!(python.install_command(), "python3 -m venv .venv");
}

#[test]
fn add_writes_the_local_file_only() {
    let (fake, mut file) = loaded();
    let before = fake.lock().files[DEFAULT_CONF].clone();

    let mut added = single("shop", "shop", 3200, "bun run dev --port 3200", vec![route("shop", 3200, &format!("shop.{DOMAIN}"))]);
    added.repo = "-".into();
    add(&fake, &mut file, added).unwrap();

    assert_eq!(fake.lock().files[DEFAULT_CONF], before, "the repository registry must never be rewritten");

    let written = local(&fake);
    assert!(
        written.contains(r#""name": "shop""#)
            && written.contains(r#""hostname": "shop.flyleaf.dev""#)
            && !written.contains(r#""repo": "-""#),
        "the row must be written as JSON, its values without the dashes of the old format:\n{written}"
    );

    let reloaded = reload(&fake);
    let shop = reloaded.get("shop").unwrap();
    assert!(shop.processes[0].port == 3200 && shop.local && shop.repo.is_empty() && shop.processes[0].routes.len() == 1, "{shop:?}");
    assert!(reloaded.get("web").is_some(), "adding must not drop the other local rows");
}

#[test]
fn add_refuses_a_duplicate_port_with_a_fix() {
    i18n::isolated(|| {
        let (fake, mut file) = loaded();

        let failure = refusal(add(&fake, &mut file, single("twin", "twin", 3000, "bun run dev", vec![])).unwrap_err());

        assert!(
            failure.message.contains("3000") && failure.message.contains("web"),
            "the message must name the port and its holder: {}",
            failure.message
        );
        assert!(failure.fix.contains("3001"), "the fix must propose a free port: {}", failure.fix);

        let remedy = failure.remedy.expect("the free port must travel as a number, not only in the sentence");
        assert!(remedy.code == REMEDY_PORT_TAKEN && remedy.port_free == 3001, "{remedy:?}");
        assert!(reload(&fake).get("twin").is_none(), "a refused project must not be written");
    });
}

#[test]
fn add_refuses_a_duplicate_hostname_and_name() {
    i18n::isolated(|| {
        let (fake, mut file) = loaded();

        let failure = refusal(
            add(
                &fake,
                &mut file,
                single("other", "other", 3300, "bun run dev", vec![route("other", 3300, &format!("admin-web.{DOMAIN}"))]),
            )
            .unwrap_err(),
        );
        assert!(
            failure.message.contains(&format!("admin-web.{DOMAIN}")) && failure.message.contains("web") && !failure.fix.is_empty(),
            "the refusal must name the address and its holder, with a fix: {failure:?}"
        );

        assert!(add(&fake, &mut file, single("web", "web2", 3400, "bun run dev", vec![])).is_err(), "a name is unique");
        assert!(add(&fake, &mut file, single("web2", "web", 3400, "bun run dev", vec![])).is_err(), "a folder is one project");
    });
}

#[test]
fn add_takes_several_processes_and_refuses_what_they_share() {
    let (fake, mut file) = loaded();

    let server = Process {
        id: "server".into(),
        dir: ROOT_DIR.into(),
        pkgmgr: "gradle".into(),
        host: LOOPBACK.into(),
        port: 8090,
        cmd: "./gradlew :server:bootRun".into(),
        ..Process::default()
    };
    let client = Process {
        id: "client".into(),
        dir: "client".into(),
        pkgmgr: "pnpm".into(),
        host: LOOPBACK.into(),
        port: 3001,
        routes: vec![route("client", 3001, &format!("intranet.{DOMAIN}"))],
        cmd: "pnpm dev".into(),
        ..Process::default()
    };
    let intranet = Project {
        name: "intranet".into(),
        dir: "intranet".into(),
        repo: "https://github.com/me/intranet".into(),
        processes: vec![server.clone(), client],
        ..Project::default()
    };
    add(&fake, &mut file, intranet).unwrap();

    let reloaded = reload(&fake);
    let added = reloaded.get("intranet").unwrap();
    assert!(added.processes.len() == 2 && process(added, "client").dir == "client" && added.processes[0].id == "server", "{added:?}");

    let paths: Vec<String> = added.contract(PROJECTS_DIR).processes.unwrap().into_iter().map(|process| process.path).collect();
    assert_eq!(paths, [format!("{PROJECTS_DIR}/intranet"), format!("{PROJECTS_DIR}/intranet/client")], "each process carries its own path");

    let bun = |id: &str, dir: &str, port: i64| Process {
        id: id.into(),
        dir: dir.into(),
        pkgmgr: "bun".into(),
        host: LOOPBACK.into(),
        port,
        cmd: "bun dev".into(),
        ..Process::default()
    };

    for (label, processes) in [
        ("same id", vec![server.clone(), bun("server", "", 3002)]),
        ("same port", vec![server.clone(), bun("twin", "", 8090)]),
        ("bad id", vec![bun("Server", "", 3002)]),
        ("escape", vec![bun("up", "../etc", 3002)]),
    ] {
        let name = format!("bad-{}", label_from(label));
        let project = Project { name: name.clone(), dir: name, processes, ..Project::default() };

        assert!(add(&fake, &mut file, project).is_err(), "{label}: must be refused");
    }
}

#[test]
fn add_refuses_a_port_held_by_a_route_of_another_project() {
    i18n::isolated(|| {
        let (fake, mut file) = loaded();

        let failure = refusal(
            add(&fake, &mut file, single("twin", "twin", 3200, "bun run dev", vec![route("web", 3200, ""), route("api", 3010, "")]))
                .unwrap_err(),
        );

        assert!(
            failure.message.contains("3010") && failure.message.contains("web"),
            "the message must name the port and its holder: {}",
            failure.message
        );
    });
}

#[test]
fn add_refuses_a_hostname_outside_the_domain_and_an_invalid_one() {
    let (fake, mut file) = loaded();

    for (label, hostname) in [
        ("foreign", "shop.elsewhere.org".to_string()),
        ("bare", DOMAIN.to_string()),
        ("invalid", format!("-shop.{DOMAIN}")),
        ("one", "shop".to_string()),
    ] {
        let result = add(&fake, &mut file, single(&format!("h-{label}"), "h", 3900, "bun run dev", vec![route("web", 3900, &hostname)]));

        assert!(!refusal(result.expect_err(label)).fix.is_empty(), "{label}: a refused hostname must carry a fix");
    }
}

#[test]
fn add_refuses_a_label_that_is_not_one_word_or_repeats() {
    let (fake, mut file) = loaded();

    for (label, routes) in [
        ("case", vec![route("Web", 3900, "")]),
        ("dotted", vec![route("web.api", 3900, "")]),
        ("duplicate", vec![route("web", 3900, ""), route("web", 3901, "")]),
    ] {
        assert!(
            add(&fake, &mut file, single(&format!("l-{label}"), "l", 3900, "bun run dev", routes)).is_err(),
            "{label}: must be refused"
        );
    }
}

#[test]
fn resolve_routes_composes_the_hostname_once_from_the_domain() {
    let request = |label: &str, port: i64, subdomain: &str, hostname: &str| RouteRequest {
        label: label.into(),
        port,
        subdomain: subdomain.into(),
        hostname: hostname.into(),
    };

    let routes = resolve_routes(
        DOMAIN,
        &Naming::default(),
        &[
            request("web", 3000, "shop", ""),
            request("api", 3001, "api-shop", ""),
            request("docs", 3002, "", ""),
            request("admin", 3003, "", &format!("admin.shop.{DOMAIN}")),
        ],
    )
    .unwrap();

    assert_eq!(
        routes,
        [
            route("web", 3000, &format!("shop.{DOMAIN}")),
            route("api", 3001, &format!("api-shop.{DOMAIN}")),
            route("docs", 3002, ""),
            route("admin", 3003, &format!("admin.shop.{DOMAIN}"))
        ]
    );

    let refused = resolve_routes("", &Naming::default(), &[request("web", 3000, "shop", "")])
        .expect_err("a subdomain on a machine without a domain must be refused");
    assert!(!refused.fix.is_empty(), "that refusal must say what to do");

    assert!(
        resolve_routes(DOMAIN, &Naming::default(), &[request("web", 3000, "shop", &format!("shop.{DOMAIN}"))]).is_err(),
        "a subdomain and a hostname at once"
    );
}

#[test]
fn add_refuses_invalid_fields() {
    let (fake, mut file) = loaded();

    let mut yarny = single("yarny", "yarny", 3503, "yarn dev", vec![]);
    yarny.processes[0].pkgmgr = "yarn".into();

    for (label, project) in [
        ("name", single("Web", "web3", 3500, "bun run dev", vec![])),
        ("escape", single("up", "../etc", 3501, "bun run dev", vec![])),
        ("absolute", single("abs", "/etc", 3502, "bun run dev", vec![])),
        ("port", single("low", "low", 80, "bun run dev", vec![])),
        ("pkgmgr", yarny),
        ("route", single("low-route", "low", 3504, "bun run dev", vec![route("web", 80, "")])),
    ] {
        assert!(add(&fake, &mut file, project).is_err(), "{label}: must be refused");
    }
}

#[test]
fn branch_is_written_and_read_back() {
    let (fake, mut file) = loaded();

    let mut added = single("two", "two", 3200, "bun run dev --port 3200", vec![]);
    added.repo = "https://github.com/me/two".into();
    added.branch = "release/2.0".into();
    add(&fake, &mut file, added).unwrap();

    let written = local(&fake);
    assert!(
        written.contains(r#""branch": "release/2.0""#) && !written.contains(r#""install""#),
        "the branch is written, and an install the manager derives is not:\n{written}"
    );

    let reloaded = reload(&fake);
    let two = reloaded.get("two").unwrap();
    assert_eq!(two.branch, "release/2.0", "the branch must survive a reload");
    assert_eq!(two.processes[0].install_command(), "bun install", "an absent install line still derives its command");
    assert_eq!(two.contract(PROJECTS_DIR).branch, "release/2.0");
}

#[test]
fn rows_of_eight_and_nine_columns_are_still_projects() {
    let fake = FakeSys::new();
    conf(
        &fake,
        &[
            "eight|eight|-|bun|127.0.0.1|3000|eight|bun run dev",
            "nine|nine|-|bun|127.0.0.1|3001|nine|bun run dev|bun install --frozen-lockfile",
            "ten|ten|-|bun|127.0.0.1|3002|ten|bun run dev|-|main",
        ],
    );

    let file = reload(&fake);
    assert_eq!(file.projects.len(), 3, "{:?}", file.projects);

    for (name, want) in [("eight", ""), ("nine", ""), ("ten", "main")] {
        assert_eq!(file.get(name).unwrap().branch, want, "{name}");
    }

    assert_eq!(file.get("nine").unwrap().processes[0].install_command(), "bun install --frozen-lockfile");
}

#[test]
fn resolve_routes_takes_a_subdomain_of_several_levels() {
    let routes = resolve_routes(
        DOMAIN,
        &Naming::default(),
        &[RouteRequest { label: "web".into(), port: 3200, subdomain: "api.shop".into(), hostname: String::new() }],
    )
    .expect("a client who owns the certificate may publish under several levels");

    assert_eq!(routes[0].hostname, format!("api.shop.{DOMAIN}"));
}

#[test]
fn resolve_routes_refuses_a_subdomain_dns_would_not_carry() {
    let long = "a".repeat(SUBDOMAIN_MAX + 1);

    for (at, sub) in ["-shop", "shop-", ".shop", "shop.", "api..shop", "Shop", "api_shop", &long].into_iter().enumerate() {
        let port = 3601 + at as i64;
        let request = RouteRequest { label: format!("sub{port}"), port, subdomain: sub.into(), hostname: String::new() };

        let refused = resolve_routes(DOMAIN, &Naming::default(), &[request]).expect_err(sub);
        assert!(!refused.fix.is_empty(), "{sub:?}: a refused subdomain must carry a fix");
    }
}

#[test]
fn update_replaces_the_processes_and_keeps_the_rest() {
    let (fake, mut file) = loaded();
    let ctx = SysContext::new(&fake);

    let mut web = process(file.get("web").unwrap(), "web").clone();
    web.cmd = "turbo run dev".into();
    web.routes = vec![route("web", 3000, &format!("boutique.{DOMAIN}")), route("api", 3001, &format!("api-boutique.{DOMAIN}"))];

    let updated = file.update(&ctx, "web", Patch { processes: Some(vec![web]), ..Patch::default() }).unwrap();

    assert!(
        updated.repo == "https://github.com/me/web" && updated.processes.len() == 1 && updated.processes[0].port == 3000,
        "{updated:?}"
    );
    assert!(updated.processes[0].routes.len() == 2 && updated.processes[0].routes[0].hostname == format!("boutique.{DOMAIN}"));

    let reloaded = reload(&fake);
    let web = reloaded.get("web").unwrap();
    assert!(web.processes[0].cmd == "turbo run dev" && web.processes.len() == 1, "the update must survive a reload: {web:?}");
    assert!(reloaded.get("scratch").is_some(), "the other local rows must stay");

    let updated = file.update(&ctx, "web", Patch { branch: Some("release/2.0".into()), ..Patch::default() }).unwrap();
    assert!(updated.branch == "release/2.0" && updated.processes.len() == 1, "a branch alone changes nothing else: {updated:?}");

    let moved = "git@gitlab.com:flyleaf/web.git";
    let updated = file.update(&ctx, "web", Patch { repo: Some(moved.into()), ..Patch::default() }).unwrap();
    assert!(updated.repo == moved && updated.branch == "release/2.0", "a repository alone changes nothing else: {updated:?}");
    assert_eq!(reload(&fake).get("web").unwrap().repo, moved, "the repository must survive a reload");
}

#[test]
fn update_moves_a_project_into_a_folder_that_groups_it() {
    let (fake, mut file) = loaded();
    let ctx = SysContext::new(&fake);

    let moved = file.update(&ctx, "web", Patch { dir: Some("acme/web".into()), ..Patch::default() }).unwrap();
    assert_eq!(moved.dir, "acme/web");
    assert_eq!(reload(&fake).get("web").unwrap().dir, "acme/web", "the folder must survive a reload");

    file.update(&ctx, "web", Patch { dir: Some("acme/web".into()), ..Patch::default() }).expect("its own folder is not a collision");
}

#[test]
fn update_refuses_a_folder_that_would_mix_two_projects() {
    let (fake, mut file) = loaded();
    let ctx = SysContext::new(&fake);
    add(&fake, &mut file, single("api-two", "acme/api", 3710, "bun run dev", vec![])).unwrap();

    for dir in [
        "",
        ".",
        "..",
        "../web",
        "/srv/web",
        "acme/../web",
        "a b",
        "-web",
        ".web",
        "acme//web",
        "web/inside",
        "acme",
        "acme/api",
        "acme/api/web",
    ] {
        let refused = file.update(&ctx, "web", Patch { dir: Some(dir.into()), ..Patch::default() });
        assert!(refused.is_err(), "{dir:?} must be refused");
    }

    assert_eq!(reload(&fake).get("web").unwrap().dir, "web", "nothing must have been written");

    add(&fake, &mut file, single("api-docs", "acme/api/docs", 3720, "bun run dev", vec![])).unwrap();
    for name in ["api-two", "api-docs"] {
        let refused = file.update(&ctx, name, Patch { dir: Some("elsewhere".into()), ..Patch::default() });
        assert!(refused.is_err(), "{name} shares its folder with another project");
    }
}

#[test]
fn rehost_moves_every_name_under_the_old_domain() {
    let (fake, mut file) = loaded();
    let ctx = SysContext::new(&fake);

    let moved = file.rehost(&ctx, DOMAIN, "flyleaf.studio").unwrap();
    assert_eq!(moved, ["admin-web.flyleaf.dev", "api.flyleaf.dev", "mail.flyleaf.dev", "web.flyleaf.dev"]);
    assert_eq!(file.domain, "flyleaf.studio", "the registry now resolves against the new domain");

    let reloaded = reload(&fake);
    let web = reloaded.get("web").unwrap();
    let routes = &process(web, "web").routes;
    assert!(routes[0].hostname == "web.flyleaf.studio" && routes[1].hostname == "admin-web.flyleaf.studio", "{routes:?}");
    assert_eq!(process(web, "mail").routes[0].hostname, "mail.flyleaf.studio", "every process moves");

    assert_eq!(file.rehost(&ctx, "flyleaf.studio", "flyleaf.studio").unwrap(), Vec::<String>::new(), "the same domain moves nothing");
}

#[test]
fn update_does_not_compete_with_itself() {
    let (fake, mut file) = loaded();
    let ctx = SysContext::new(&fake);

    let current = file.get("web").unwrap().clone();
    file.update(&ctx, "web", Patch { processes: Some(current.processes.clone()), ..Patch::default() })
        .expect("keeping one's own port and hostname is not a collision");

    let mut web = process(&current, "web").clone();
    web.routes = vec![route("web", 3000, &format!("api.{DOMAIN}"))];
    assert!(
        file.update(&ctx, "web", Patch { processes: Some(vec![web]), ..Patch::default() }).is_err(),
        "another project's hostname is taken"
    );

    assert!(
        file.update(&ctx, "shots", Patch { branch: Some("main".into()), ..Patch::default() }).is_err(),
        "a row of the repository is not rewritten"
    );
    assert!(file.update(&ctx, "ghost", Patch::default()).is_err(), "an unknown project must be refused");
}

#[test]
fn add_refuses_a_branch_git_must_never_see() {
    let (fake, mut file) = loaded();

    let mut orphan = single("orphan", "orphan", 3700, "bun run dev", vec![]);
    orphan.branch = "--orphan".into();

    assert!(add(&fake, &mut file, orphan).is_err(), "an option must never pass for a branch name");
}

#[test]
fn remove_takes_the_local_row_out() {
    let (fake, mut file) = loaded();

    let removed = file.remove(&SysContext::new(&fake), "web").unwrap();
    assert!(removed.dir == "web" && removed.hostnames().len() == 3, "the folder and every name must be reported: {removed:?}");

    let reloaded = reload(&fake);
    assert!(reloaded.get("web").is_none(), "web must be gone");
    assert!(reloaded.get("scratch").is_some(), "the other local rows must stay");
}

#[test]
fn remove_restores_the_shadowed_row() {
    let (fake, mut file) = loaded();

    file.remove(&SysContext::new(&fake), "api").unwrap();

    let reloaded = reload(&fake);
    let api = reloaded.get("api").expect("api comes back from the repository registry");
    assert!(api.processes[0].port == 8080 && !api.local, "the repository row must be the one left: {api:?}");
}

#[test]
fn remove_refuses_a_row_of_the_repository() {
    let (fake, mut file) = loaded();
    let ctx = SysContext::new(&fake);

    assert!(file.remove(&ctx, "shots").is_err(), "a row that only the repository declares cannot be removed here");
    assert!(file.remove(&ctx, "ghost").is_err(), "an unknown project must be refused");
}

#[test]
fn free_port_skips_the_registry_and_the_listening_ports() {
    let (_, file) = loaded();

    assert_eq!(file.free_port(3000, &BTreeSet::new()), 3001);
    assert_eq!(file.free_port(3000, &BTreeSet::from([3001, 3002])), 3003);
    assert_eq!(file.free_port(3010, &BTreeSet::new()), 3011, "the port of a route counts as taken");
}

#[test]
fn a_refused_port_proposes_one_nothing_listens_on() {
    let (fake, mut file) = loaded();
    fake.lock().files.insert("/proc/net/tcp".into(), listening(&[3001, 3002]));

    let failure = refusal(add(&fake, &mut file, single("twin", "twin", 3000, "bun run dev", vec![])).unwrap_err());

    assert_eq!(failure.remedy.map(|remedy| remedy.port_free), Some(3003), "the free port must skip what listens");
}

fn spanning(name: &str, port: i64, span: i64, routes: Vec<Route>) -> Project {
    let mut project = single(name, name, port, "bun run dev", routes);
    project.processes[0].port_span = span;

    project
}

#[test]
fn a_span_holds_every_port_it_covers() {
    i18n::isolated(|| {
        let (fake, mut file) = loaded();

        add(&fake, &mut file, spanning("gateway", 3300, 5, vec![route("api", 3302, "")]))
            .expect("a route inside its own span is the span's");

        let mut reloaded = reload(&fake);
        let gateway = reloaded.get("gateway").unwrap();
        assert!(gateway.processes[0].port_span == 5 && gateway.contract(PROJECTS_DIR).processes.unwrap()[0].port_span == 5, "{gateway:?}");

        for port in 3300..=3304 {
            assert!(reloaded.ports().contains(&port), "{port} is inside the span and must count as taken");
        }

        let failure = refusal(add(&fake, &mut reloaded, single("other", "other", 3303, "bun run dev", vec![])).unwrap_err());
        assert!(
            failure.message.contains("3303")
                && failure.message.contains("gateway")
                && failure.remedy.as_ref().map(|remedy| remedy.port_free) == Some(3305),
            "the refusal must name the span's holder and the first port past it: {failure:?}"
        );
    });
}

#[test]
fn a_span_overlapping_another_proposes_where_the_whole_span_fits() {
    let (fake, mut file) = loaded();

    let failure = refusal(add(&fake, &mut file, spanning("gateway", 3005, 10, vec![])).unwrap_err());
    assert_eq!(failure.remedy.map(|remedy| remedy.port_free), Some(3011), "the free port must leave room for ten");

    assert_eq!(file.free_span(3005, 10, &BTreeSet::from([3015])), 3016, "a listening port inside the block pushes it further");
}

#[test]
fn a_span_stays_within_its_bounds() {
    let (fake, mut file) = loaded();

    for (label, project) in
        [("too wide", spanning("wide", 3300, port_span_max() + 1, vec![])), ("past the last port", spanning("edge", 65530, 10, vec![]))]
    {
        assert!(!refusal(add(&fake, &mut file, project).expect_err(label)).fix.is_empty(), "{label}: a refused span must carry a fix");
    }

    add(&fake, &mut file, single("plain", "plain", 3300, "bun run dev", vec![])).unwrap();

    assert_eq!(reload(&fake).get("plain").unwrap().processes[0].port_span, 1, "a process that names no span holds one port");
    assert_eq!(reload(&fake).get("api").unwrap().processes[0].port_span, 1, "a row of the repository's registry holds one port");
}

#[test]
fn path_is_absolute_and_inside_the_projects_root() {
    let (_, file) = loaded();

    for (name, want) in
        [("web", format!("{PROJECTS_DIR}/web")), ("api", format!("{PROJECTS_DIR}/api-server")), ("shots", PROJECTS_DIR.to_string())]
    {
        let project = file.get(name).unwrap();

        assert_eq!(project.path(PROJECTS_DIR), want, "{name}");
        assert_eq!(project.contract(PROJECTS_DIR).path, want, "{name}: the contract must carry the same path");
    }

    let web = file.get("web").unwrap();
    assert_eq!(process(web, "mail").path(&web.path(PROJECTS_DIR)), format!("{PROJECTS_DIR}/web/apps/mail"));

    let api = file.get("api").unwrap();
    assert_eq!(process(api, "api").path(&api.path(PROJECTS_DIR)), format!("{PROJECTS_DIR}/api-server/server"));
}

#[test]
fn window_names_a_process_of_a_project() {
    assert_eq!(window("intranet", "server"), "intranet/server");
    assert_eq!(split_window("intranet/server"), Some(("intranet", "server")));

    for name in ["scratch", "", "/server", "intranet/"] {
        assert_eq!(split_window(name), None, "{name:?} is not a window of ours");
    }
}

#[test]
fn label_from_folds_a_name_into_one_label() {
    for (name, want) in [("web", "web"), ("my.site", "my-site"), ("My_App", "my-app"), ("--", "web"), ("İstanbul", "istanbul")] {
        assert_eq!(label_from(name), want, "{name:?}");
    }
}

#[test]
fn under_refuses_what_leaves_the_root() {
    let root = "/home/dev/projects";

    for (relative, want) in [
        ("web", format!("{root}/web")),
        ("web/apps/mail", format!("{root}/web/apps/mail")),
        (".", root.to_string()),
        ("web/../mail", format!("{root}/mail")),
        ("/etc/shadow", format!("{root}/etc/shadow")),
        ("..", String::new()),
        ("../../etc", String::new()),
        ("web/../../../etc", String::new()),
    ] {
        assert_eq!(under(root, relative), want, "{relative:?}");
    }

    assert_eq!(clean("a//b/./c/.."), "a/b");
    assert_eq!(clean("../a/../.."), "../..");
    assert_eq!(clean("/../a"), "/a");
    assert_eq!(clean(""), ".");
}

#[test]
fn load_drops_a_row_that_aims_outside_the_projects_root() {
    let fake = FakeSys::new();
    conf(
        &fake,
        &[
            "web|web|-|bun|127.0.0.1|3000|web|bun run dev",
            "escapee|../../etc|-|none|127.0.0.1|3001|-|sh",
            "..|.|-|none|127.0.0.1|3002|-|sh",
            "deep|web/../../../etc|-|none|127.0.0.1|3003|-|sh",
        ],
    );

    let file = reload(&fake);
    let names: Vec<&str> = file.projects.iter().map(|project| project.name.as_str()).collect();
    assert_eq!(names, ["web"], "only the contained row is a project");
}

#[test]
fn an_unreadable_local_file_is_a_problem_and_is_never_rewritten() {
    i18n::isolated(|| {
        let fake = FakeSys::new();
        fake.lock().files.insert(DEFAULT_CONF.into(), fixture("projects.conf"));
        fake.lock().files.insert(DEFAULT_LOCAL.into(), b"{\"projects\": [ oops\n".to_vec());
        let ctx = SysContext::new(&fake);

        let mut file = File::load(&ctx, &Paths { backups: "/var/lib/pupitre/config-backups".into(), ..Paths::default() });

        let failure = file.problem().cloned().expect("the load must say the local file is unreadable");
        assert_eq!(file.projects.len(), 2, "the repository's rows still read");
        assert!(
            failure.code == ErrorCode::BadRequest
                && failure.message.contains(DEFAULT_LOCAL)
                && failure.fix.contains("/var/lib/pupitre/config-backups"),
            "the refusal must name the file and the backups: {failure:?}"
        );
        assert!(
            failure.message.contains("invalid character 'o' looking for beginning of value"),
            "Go's own words for the cause: {failure:?}"
        );

        assert!(file.add(&ctx, single("shop", "shop", 3200, "bun run dev --port 3200", vec![])).is_err(), "a write must be refused");
        assert!(file.update(&ctx, "api", Patch::default()).is_err(), "an update must be refused");
        assert!(file.remove(&ctx, "api").is_err(), "a removal must be refused");

        assert_eq!(local(&fake), "{\"projects\": [ oops\n", "the file was rewritten");
        assert!(ctx.output().join("\n").contains(DEFAULT_LOCAL), "the problem must be journaled:\n{:?}", ctx.output());
    });
}

#[test]
fn a_local_file_of_the_wrong_shape_is_refused_in_go_words() {
    for (raw, want) in [
        ("[]", "json: cannot unmarshal array into Go value of type registry.document"),
        (r#"{"projects": {}}"#, "json: cannot unmarshal object into Go struct field document.projects of type []json.RawMessage"),
        (r#"{"projects": 3}"#, "json: cannot unmarshal number into Go struct field document.projects of type []json.RawMessage"),
    ] {
        assert_eq!(parse_local(raw.as_bytes()).unwrap_err(), want, "{raw}");
    }

    for raw in ["null", "{}", r#"{"projects": null}"#, r#"{"PROJECTS": []}"#] {
        assert_eq!(parse_local(raw.as_bytes()).unwrap(), Vec::<Project>::new(), "{raw}");
    }
}

#[test]
fn a_row_that_fails_validation_survives_a_write_verbatim() {
    let fake = FakeSys::new();
    fake.lock().files.insert(sys::env::PATH.into(), domain_file());
    fake.lock().files.insert(
        DEFAULT_LOCAL.into(),
        br#"{"projects": [
  {"name": "Bad Name", "dir": "bad", "processes": [{"id": "bad", "dir": ".", "pkgmgr": "bun", "host": "127.0.0.1", "port": 3100, "routes": [], "cmd": "bun run dev"}], "runtimes": {}, "boot": false},
  {"name": "escapee", "dir": "../../etc", "processes": [{"id": "escapee", "dir": ".", "pkgmgr": "bun", "host": "127.0.0.1", "port": 3101, "routes": [], "cmd": "bun run dev"}], "runtimes": {}, "boot": false},
  {"name": "odd", "dir": "odd", "processes": "not a list"},
  {"name": "web", "dir": "web", "processes": [{"id": "web", "dir": ".", "pkgmgr": "bun", "host": "127.0.0.1", "port": 3000, "routes": [], "cmd": "bun run dev --port 3000"}], "runtimes": {}, "boot": false}
]}
"#
        .to_vec(),
    );
    let ctx = SysContext::new(&fake);

    let mut file = File::load(&ctx, &Paths::default());
    assert!(file.problem().is_none(), "a row that fails validation is not a problem of the file");

    let names: Vec<&str> = file.projects.iter().map(|project| project.name.as_str()).collect();
    assert_eq!(names, ["web"], "only the valid row is a project");

    let journal = ctx.output().join("\n");
    for named in ["Bad Name", "escapee", "odd"] {
        assert!(journal.contains(named), "every row set aside must be journaled:\n{journal}");
    }

    file.add(&ctx, single("shop", "shop", 3200, "bun run dev --port 3200", vec![])).unwrap();

    let written = local(&fake);
    for kept in [r#""Bad Name""#, r#""../../etc""#, r#""not a list""#, r#""shop""#, r#""web""#] {
        assert!(written.contains(kept), "{kept} must survive the write:\n{written}");
    }

    assert_eq!(reload(&fake).projects.len(), 2, "the rows set aside stay set aside");
}

#[test]
fn removable_refuses_a_row_of_the_repository_before_any_write() {
    let (_, file) = loaded();

    assert!(file.removable("shots").is_err(), "a row of the repository is not removable");
    assert!(file.removable("ghost").is_err(), "an unknown project is not removable");
    assert!(file.removable("web").is_ok(), "a local row is removable");
}

fn bare(name: &str) -> Project {
    Project { name: name.into(), dir: name.into(), ..Project::default() }
}

#[test]
fn a_project_without_a_process_is_written_and_read_again() {
    let (fake, mut file) = loaded();
    let ctx = SysContext::new(&fake);

    file.add(&ctx, bare("ui-kit")).unwrap();

    let again = reload(&fake);
    let kit = again.get("ui-kit").expect("the row must not be set aside");
    assert!(kit.processes.is_empty() && kit.local && kit.url().is_empty(), "{kit:?}");
}

#[test]
fn a_project_loses_its_last_process_and_gets_one_later() {
    let (fake, mut file) = loaded();
    let ctx = SysContext::new(&fake);
    let standing = file.get("web").unwrap().processes.clone();

    file.update(&ctx, "web", Patch { processes: Some(Vec::new()), ..Patch::default() }).unwrap();
    assert!(reload(&fake).get("web").unwrap().processes.is_empty());

    file.update(&ctx, "web", Patch { processes: Some(standing.clone()), ..Patch::default() }).unwrap();
    assert_eq!(reload(&fake).get("web").unwrap().processes, standing);
}

#[test]
fn a_row_without_any_list_of_processes_is_not_a_bare_project() {
    let fake = FakeSys::new();
    fake.lock().files.insert(
        DEFAULT_LOCAL.into(),
        br#"{"projects":[{"name":"old","dir":"old","pkgmgr":"bun","host":"127.0.0.1","port":3000,"cmd":"bun run dev"},{"name":"nil","dir":"nil","processes":null},{"name":"kit","dir":"kit","processes":[]}]}"#.to_vec(),
    );

    let names: Vec<String> = reload(&fake).projects.iter().map(|project| project.name.clone()).collect();
    assert_eq!(names, ["kit"]);
}
