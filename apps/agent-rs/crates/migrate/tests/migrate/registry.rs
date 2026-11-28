use std::sync::{Arc, Mutex};

use contract::ConfigState;
use gocompat::json::Value;
use migrate::{Options, Runner};

use crate::support::*;

const LEGACY_REGISTRY: &str = "# Projects added from Pupitre or by an agent.
# This file survives deployments: the repository never touches it.

eight|eight|-|bun|127.0.0.1|3000|eight|bun run dev
nine|apps/nine|https://github.com/me/nine|pnpm|127.0.0.1|https:3001|-|pnpm dev|pnpm install --frozen-lockfile
ten|ten|-|bun|127.0.0.1|3002|api.ten|bun run dev|-|release/2.0
my.site|my.site|-|bun|127.0.0.1|3003|my-site|bun run dev
";

fn document(fake: &sys::fake::FakeSys, path: &str) -> Value {
    serde_json::from_str(&file(fake, path).unwrap_or_else(|| panic!("{path} was not written"))).unwrap()
}

fn projects(fake: &sys::fake::FakeSys) -> Vec<Value> {
    document(fake, PROJECTS)["projects"].as_array().cloned().unwrap_or_default()
}

fn only_process(project: &Value) -> &Value {
    let processes = project["processes"].as_array().unwrap();
    assert_eq!(processes.len(), 1, "{project}");

    &processes[0]
}

fn routes(process: &Value) -> Vec<Value> {
    process["routes"].as_array().cloned().unwrap_or_default()
}

fn assert_second_pass_changes_nothing(fake: &sys::fake::FakeSys, path: &str) {
    let before = file(fake, path);
    let again = runner(fake, migrate::all()).run().unwrap();

    assert!(again.applied.is_empty(), "{again:?}");
    assert_eq!(file(fake, path), before, "a second pass must change nothing");
}

#[test]
fn the_registry_keeps_the_go_identifiers_and_numbers() {
    let listed: Vec<(i64, String, String, Vec<String>)> = migrate::all()
        .into_iter()
        .map(|migration| {
            (migration.id, migration.slug, migration.since, migration.touches.iter().map(|target| target.to_string()).collect())
        })
        .collect();

    let expected = [
        (1, "projects-local-json", "0.1.0", vec!["projects.local.conf", "projects"]),
        (2, "projects-processes", "0.2.0", vec!["projects", "env"]),
        (3, "projects-boot", "0.3.0", vec!["projects"]),
        (4, "runtime-versions", "0.3.0", vec!["install"]),
        (5, "projects-runtimes", "0.3.0", vec!["projects"]),
        (6, "key-signers", "0.10.0", vec!["signers.json"]),
        (7, "projects-protected", "1.2.0", vec!["projects"]),
        (8, "license-cache", "2.0.0", vec!["entitlement.json", "license.json"]),
        (9, "browser-without-gallery", "2.1.0", vec!["install"]),
        (10, "processes-port-span", "2.2.0", vec!["projects"]),
    ]
    .map(|(id, slug, since, touches)| (id, slug.to_string(), since.to_string(), touches.into_iter().map(str::to_string).collect()));

    assert_eq!(listed, expected);
}

#[test]
fn migration_one_carries_the_rows_of_eight_nine_and_ten_columns_to_json() {
    let fake = new_sys();
    configured(&fake);
    put(&fake, LEGACY, LEGACY_REGISTRY);
    put(&fake, ENV, "PUPITRE_DOMAIN=flyleaf.dev\n");

    let outcome = runner(&fake, migrate::all()).run().unwrap();
    assert_eq!((outcome.state, outcome.revision, outcome.applied.len()), (ConfigState::Current, 10, 10));

    let projects = projects(&fake);
    assert_eq!(projects.len(), 4, "{projects:?}");

    let eight = &projects[0];
    assert_eq!(
        (&eight["name"], &eight["dir"], eight.get("repo"), eight.get("branch")),
        (&Value::from("eight"), &Value::from("eight"), None, None)
    );

    let process = only_process(eight);
    assert_eq!(
        (&process["id"], &process["dir"], &process["port"], process.get("install")),
        (&Value::from("eight"), &Value::from("."), &Value::from(3000), None)
    );
    assert_eq!(routes(process), [serde_json::json!({"label": "eight", "port": 3000, "hostname": "eight.flyleaf.dev"})]);

    let nine = &projects[1];
    assert_eq!(
        (&nine["name"], &nine["dir"], &nine["repo"]),
        (&Value::from("nine"), &Value::from("apps"), &Value::from("https://github.com/me/nine"))
    );

    let process = only_process(nine);
    assert_eq!(
        (&process["dir"], &process["port"], &process["install"]),
        (&Value::from("nine"), &Value::from(3001), &Value::from("pnpm install --frozen-lockfile"))
    );
    assert!(routes(process).is_empty());

    let ten = &projects[2];
    assert_eq!(ten["branch"], "release/2.0");
    assert_eq!(only_process(ten).get("install"), None);
    assert_eq!(routes(only_process(ten))[0]["hostname"], "api.ten.flyleaf.dev");

    let dotted = only_process(&projects[3]);
    assert_eq!((&routes(dotted)[0]["label"], &dotted["id"]), (&Value::from("my-site"), &Value::from("my-site")), "{dotted}");

    assert_eq!(file(&fake, LEGACY), None, "the old file must be gone once its rows are carried over");
    assert!(file(&fake, &format!("{BACKUPS}/{}/projects.local.conf", outcome.backup)).is_some(), "the old file must be kept in the backup");

    assert_second_pass_changes_nothing(&fake, PROJECTS);
}

#[test]
fn migration_one_keeps_a_route_without_a_hostname_when_the_machine_has_no_domain() {
    let fake = new_sys();
    configured(&fake);
    put(&fake, LEGACY, "web|web|-|bun|127.0.0.1|3000|shop|bun run dev\n");

    let journal = Arc::new(Mutex::new(Vec::<String>::new()));
    let written = journal.clone();

    Runner::new(Options {
        logf: Some(Arc::new(move |line| written.lock().unwrap().push(line.to_string()))),
        ..options(&fake, migrate::all())
    })
    .run()
    .unwrap();

    let projects = projects(&fake);
    assert_eq!(projects.len(), 1);
    assert_eq!(routes(only_process(&projects[0])), [serde_json::json!({"label": "web", "port": 3000})]);

    let journal = journal.lock().unwrap().join("\n");
    assert!(
        journal.contains("projects: web kept its subdomain \"shop\" without a hostname: the machine has no PUPITRE_DOMAIN"),
        "{journal}"
    );
}

#[test]
fn migration_one_leaves_a_machine_without_the_old_file_alone() {
    let fake = new_sys();
    configured(&fake);

    runner(&fake, migrate::all()).run().unwrap();

    assert_eq!(file(&fake, PROJECTS), None, "a machine that never held the old registry gets no JSON one from a migration");
}

#[test]
fn migration_one_keeps_what_an_interrupted_run_already_wrote() {
    let fake = new_sys();
    configured(&fake);
    put(
        &fake,
        PROJECTS,
        "{\"projects\":[{\"name\":\"web\",\"dir\":\"web\",\"pkgmgr\":\"bun\",\"host\":\"127.0.0.1\",\"port\":3000,\"routes\":[{\"label\":\"web\",\"port\":3000,\"hostname\":\"kept.flyleaf.dev\"}],\"cmd\":\"bun run dev\"}]}\n",
    );
    put(&fake, LEGACY, "web|web|-|bun|127.0.0.1|3000|web|bun run dev\napi|api|-|bun|127.0.0.1|3001|-|bun run api\n");
    put(&fake, ENV, "PUPITRE_DOMAIN=flyleaf.dev\n");

    runner(&fake, migrate::all()).run().unwrap();

    let projects = projects(&fake);
    assert_eq!(projects.len(), 2);
    assert_eq!(routes(only_process(&projects[0]))[0]["hostname"], "kept.flyleaf.dev", "the JSON rows win");
    assert_eq!(projects[1]["name"], "api", "the old file only fills what they lack");
}

#[test]
fn migration_two_gathers_the_rows_of_one_repository_into_one_project() {
    let fake = new_sys();
    configured(&fake);
    put(&fake, LEDGER, r#"{"revision":1,"applied":[]}"#);
    put(
        &fake,
        PROJECTS,
        &(r#"{"projects":["#.to_string()
            + r#"{"name":"api","dir":"api-server/server","repo":"https://github.com/me/api-server","pkgmgr":"gradle","host":"127.0.0.1","port":8080,"routes":[{"label":"api","port":8080,"hostname":"api.flyleaf.dev"}],"cmd":"SERVER_PORT=8080 ./gradlew bootRun"},"#
            + r#"{"name":"web","dir":"web","pkgmgr":"bun","host":"127.0.0.1","port":3000,"routes":[],"cmd":"bun run dev"},"#
            + r#"{"name":"api-web","dir":"api-server/client","pkgmgr":"pnpm","host":"127.0.0.1","port":5180,"routes":[{"label":"api-web","port":5180,"hostname":"api-web.flyleaf.dev"}],"cmd":"pnpm run dev --port 5180","install":"pnpm install --frozen-lockfile","branch":"release/2.0"}"#
            + "]}\n"),
    );
    put(&fake, ENV, "PUPITRE_DOMAIN=flyleaf.dev\nPUPITRE_DEBUG_PORTS=\"api:5005 web:5006 ghost:5007\"\n");

    let outcome = runner(&fake, migrate::all()).run().unwrap();
    assert_eq!((outcome.revision, outcome.applied.len(), outcome.applied[0].id, outcome.applied[3].id), (10, 9, 2, 5));

    let projects = projects(&fake);
    assert_eq!(projects.iter().map(|project| project["name"].clone()).collect::<Vec<_>>(), ["api-server", "web"]);

    let server = &projects[0];
    assert_eq!(
        (&server["dir"], &server["repo"], &server["branch"]),
        (&Value::from("api-server"), &Value::from("https://github.com/me/api-server"), &Value::from("release/2.0"))
    );

    let processes = server["processes"].as_array().unwrap();
    assert_eq!(processes.len(), 2);
    assert_eq!(
        (&processes[0]["id"], &processes[0]["dir"], &processes[0]["port"]),
        (&Value::from("api"), &Value::from("server"), &Value::from(8080))
    );
    assert_eq!(routes(&processes[0])[0]["hostname"], "api.flyleaf.dev");
    assert_eq!(
        (&processes[1]["id"], &processes[1]["dir"], &processes[1]["install"]),
        (&Value::from("api-web"), &Value::from("client"), &Value::from("pnpm install --frozen-lockfile"))
    );

    let web = only_process(&projects[1]);
    assert_eq!((&web["dir"], &web["id"]), (&Value::from("."), &Value::from("web")), "a row alone keeps its name and runs from its root");

    let env = file(&fake, ENV).unwrap();
    assert!(
        env.contains(r#"PUPITRE_DEBUG_PORTS="api-server/api:5005 web/web:5006 ghost:5007""#) && env.contains("PUPITRE_DOMAIN=flyleaf.dev"),
        "{env}"
    );

    assert_second_pass_changes_nothing(&fake, PROJECTS);
}

#[test]
fn migration_three_writes_the_boot_column_on_every_row() {
    let fake = new_sys();
    configured(&fake);
    put(&fake, LEDGER, r#"{"revision":2,"applied":[]}"#);
    put(
        &fake,
        PROJECTS,
        "{\"projects\":[{\"name\":\"web\",\"dir\":\"web\",\"processes\":[{\"id\":\"web\",\"dir\":\".\",\"pkgmgr\":\"bun\",\"host\":\"127.0.0.1\",\"port\":3000,\"routes\":[],\"cmd\":\"bun run dev\"}]},{\"name\":\"api\",\"dir\":\"api\",\"boot\":true,\"processes\":[{\"id\":\"api\",\"dir\":\".\",\"pkgmgr\":\"bun\",\"host\":\"127.0.0.1\",\"port\":3001,\"routes\":[],\"cmd\":\"bun run dev\"}]}]}\n",
    );

    let outcome = runner(&fake, migrate::all()).run().unwrap();
    assert_eq!((outcome.revision, outcome.applied.len(), outcome.applied[0].id), (10, 8, 3));

    let projects = projects(&fake);
    assert_eq!(
        (&projects[0]["boot"], &projects[1]["boot"]),
        (&Value::Bool(false), &Value::Bool(true)),
        "false unless it already said true"
    );

    assert_second_pass_changes_nothing(&fake, PROJECTS);
}

#[test]
fn migration_seven_protects_every_project_published_before_the_gate() {
    let fake = new_sys();
    configured(&fake);
    put(&fake, LEDGER, r#"{"revision":6,"applied":[]}"#);
    put(
        &fake,
        PROJECTS,
        "{\"projects\":[{\"name\":\"web\",\"dir\":\"web\",\"boot\":false,\"legacy\":1,\"processes\":[{\"id\":\"web\",\"dir\":\".\",\"pkgmgr\":\"bun\",\"host\":\"127.0.0.1\",\"port\":3000,\"routes\":[],\"cmd\":\"bun run dev\"}]},{\"name\":\"hooks\",\"dir\":\"hooks\",\"boot\":false,\"protected\":false,\"processes\":[{\"id\":\"hooks\",\"dir\":\".\",\"pkgmgr\":\"bun\",\"host\":\"127.0.0.1\",\"port\":3001,\"routes\":[],\"cmd\":\"bun run dev\"}]}]}\n",
    );

    let outcome = runner(&fake, migrate::all()).run().unwrap();
    assert_eq!((outcome.applied.len(), outcome.applied[0].id), (4, 7));

    let projects = projects(&fake);
    assert_eq!((&projects[0]["protected"], &projects[1]["protected"]), (&Value::Bool(true), &Value::Bool(false)));
    assert_eq!(projects[0]["legacy"], 1, "a field the code no longer names must survive");

    assert_second_pass_changes_nothing(&fake, PROJECTS);
}

#[test]
fn migration_three_leaves_a_machine_without_a_registry_alone() {
    let fake = new_sys();
    configured(&fake);
    put(&fake, LEDGER, r#"{"revision":2,"applied":[]}"#);

    runner(&fake, migrate::all()).run().unwrap();

    assert_eq!(file(&fake, PROJECTS), None, "no registry, nothing to carry");
}

#[test]
fn migration_four_turns_each_runtime_version_into_a_list_of_one() {
    let fake = new_sys();
    put(&fake, LEDGER, r#"{"revision":3,"applied":[]}"#);
    put(
        &fake,
        INSTALL,
        &(r#"{"modules":["core.system","runtime.node","runtime.java","runtime.python","runtime.go","db.postgres"],"config":{"#.to_string()
            + r#""runtime.node":{"node_version":"22","bun":true},"#
            + r#""runtime.java":{"java_version":"17"},"#
            + r#""runtime.python":{"python_versions":["3.12"],"python_version":"3.11"},"#
            + r#""runtime.go":{"gopath":"/srv/go"},"#
            + r#""db.postgres":{"version":"17","port":5432}"#
            + "}}\n"),
    );

    let outcome = runner(&fake, migrate::all()).run().unwrap();
    assert_eq!((outcome.revision, outcome.applied.len(), outcome.applied[0].id), (10, 7, 4));

    let config = &document(&fake, INSTALL)["config"];
    for (module, expected) in [
        ("runtime.node", r#"{"bun":true,"node_versions":["22"]}"#),
        ("runtime.java", r#"{"java_versions":["17"]}"#),
        ("runtime.python", r#"{"python_versions":["3.12"]}"#),
        ("runtime.go", r#"{"gopath":"/srv/go"}"#),
        ("db.postgres", r#"{"port":5432,"version":"17"}"#),
    ] {
        assert_eq!(gocompat::json::marshal_string(&config[module]), expected, "{module}");
    }

    assert_second_pass_changes_nothing(&fake, INSTALL);
}

#[test]
fn migration_five_writes_the_runtimes_column_on_every_row() {
    let fake = new_sys();
    configured(&fake);
    put(&fake, LEDGER, r#"{"revision":4,"applied":[]}"#);
    put(
        &fake,
        PROJECTS,
        "{\"projects\":[{\"name\":\"web\",\"dir\":\"web\",\"boot\":false,\"processes\":[{\"id\":\"web\",\"dir\":\".\",\"pkgmgr\":\"bun\",\"host\":\"127.0.0.1\",\"port\":3000,\"routes\":[],\"cmd\":\"bun run dev\"}]},{\"name\":\"api\",\"dir\":\"api\",\"boot\":true,\"runtimes\":{\"java\":\"17\"},\"processes\":[{\"id\":\"api\",\"dir\":\".\",\"pkgmgr\":\"gradle\",\"host\":\"127.0.0.1\",\"port\":8080,\"routes\":[],\"cmd\":\"./gradlew bootRun\"}]}]}\n",
    );

    let outcome = runner(&fake, migrate::all()).run().unwrap();
    assert_eq!((outcome.revision, outcome.applied.len(), outcome.applied[0].id), (10, 6, 5));

    let projects = projects(&fake);
    assert_eq!((&projects[0]["runtimes"], &projects[1]["runtimes"]["java"]), (&serde_json::json!({}), &Value::from("17")));

    assert_second_pass_changes_nothing(&fake, PROJECTS);
}

#[test]
fn migration_nine_drops_the_gallery_subdomain_and_nothing_else() {
    let fake = new_sys();
    put(&fake, LEDGER, r#"{"revision":8,"applied":[]}"#);
    put(
        &fake,
        INSTALL,
        "{\"modules\":[\"core.system\",\"ai.browser\",\"ai.claude\"],\"config\":{\"ai.browser\":{\"subdomain\":\"shots\",\"kept\":1},\"ai.claude\":{\"subdomain\":\"not-ours\"}},\"secrets\":{\"ai.browser\":{}}}\n",
    );

    let outcome = runner(&fake, migrate::all()).run().unwrap();
    assert!(outcome.failure.is_none() && outcome.applied.len() == 2 && outcome.applied[0].id == 9, "{outcome:?}");

    let install = document(&fake, INSTALL);
    assert_eq!(gocompat::json::marshal_string(&install["config"]["ai.browser"]), r#"{"kept":1}"#);
    assert_eq!(gocompat::json::marshal_string(&install["config"]["ai.claude"]), r#"{"subdomain":"not-ours"}"#, "another module's field");
    assert!(install["secrets"].get("ai.browser").is_some(), "a field the code no longer names must be carried as it is");

    assert_second_pass_changes_nothing(&fake, INSTALL);
}

#[test]
fn migration_nine_leaves_a_browser_without_gallery_alone() {
    let fake = new_sys();
    put(&fake, LEDGER, r#"{"revision":8,"applied":[]}"#);
    let untouched = "{\"modules\":[\"ai.browser\"],\"config\":{\"ai.browser\":{}}}\n";
    put(&fake, INSTALL, untouched);

    runner(&fake, migrate::all()).run().unwrap();

    assert_eq!(file(&fake, INSTALL).as_deref(), Some(untouched), "byte for byte");
}

#[test]
fn migration_ten_gives_every_process_a_span_of_one() {
    let fake = new_sys();
    put(&fake, LEDGER, r#"{"revision":9,"applied":[]}"#);
    put(&fake, INSTALL, "{\"modules\":[\"core.system\"]}\n");
    put(
        &fake,
        PROJECTS,
        "{\"projects\":[{\"name\":\"react\",\"processes\":[{\"id\":\"web\",\"port\":3000,\"routes\":[]},{\"id\":\"gate\",\"port\":3100,\"port_span\":10,\"routes\":[]}],\"kept\":1},{\"name\":\"intranet\",\"processes\":[{\"id\":\"client\",\"port\":3001}]}]}\n",
    );

    let outcome = runner(&fake, migrate::all()).run().unwrap();
    assert!(outcome.failure.is_none() && outcome.applied.len() == 1 && outcome.applied[0].id == 10, "{outcome:?}");

    let projects = projects(&fake);
    let spans: Vec<&Value> = vec![
        &projects[0]["processes"][0]["port_span"],
        &projects[0]["processes"][1]["port_span"],
        &projects[1]["processes"][0]["port_span"],
    ];
    assert_eq!(spans, [&Value::from(1), &Value::from(10), &Value::from(1)], "1, the 10 already there, 1");
    assert_eq!(projects[0]["kept"], 1, "a field the code no longer names must be carried as it is");

    assert_second_pass_changes_nothing(&fake, PROJECTS);
}

#[test]
fn migration_ten_leaves_a_machine_without_projects_alone() {
    let fake = new_sys();
    put(&fake, LEDGER, r#"{"revision":9,"applied":[]}"#);
    put(&fake, INSTALL, "{\"modules\":[\"core.system\"]}\n");

    let outcome = runner(&fake, migrate::all()).run().unwrap();
    assert_eq!(outcome.applied.len(), 1);
    assert_eq!(file(&fake, PROJECTS), None, "no registry, nothing to write");
}
