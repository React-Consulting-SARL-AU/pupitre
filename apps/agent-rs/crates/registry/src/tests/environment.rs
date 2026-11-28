use super::{DOMAIN, route, single};
use crate::*;

fn intranet() -> Project {
    Project {
        name: "intranet".into(),
        dir: "intranet".into(),
        processes: vec![
            Process {
                id: "server".into(),
                dir: ROOT_DIR.into(),
                pkgmgr: "gradle".into(),
                host: LOOPBACK.into(),
                port: 8080,
                port_span: 10,
                cmd: "./gradlew bootRun".into(),
                routes: vec![route("api", 8080, "api.flyleaf.dev"), route("admin-v2", 8081, "")],
                ..Process::default()
            },
            Process {
                id: "web-client".into(),
                dir: "client".into(),
                pkgmgr: "pnpm".into(),
                host: "intranet.localhost".into(),
                port: 5173,
                cmd: "pnpm dev".into(),
                ..Process::default()
            },
        ],
        ..Project::default()
    }
}

fn lookup<'a>(env: &'a [String], name: &str) -> &'a str {
    env.iter().find_map(|pair| pair.strip_prefix(&format!("{name}="))).unwrap_or_default()
}

#[test]
fn a_process_receives_the_machine_its_project_and_itself() {
    let project = intranet();

    let got = list(&project.process_environment(PROJECTS_DIR, DOMAIN, &project.processes[0]));

    assert_eq!(
        got,
        [
            "PUPITRE=1",
            "PUPITRE_DOMAIN=flyleaf.dev",
            "PUPITRE_HOST=127.0.0.1",
            "PUPITRE_LOCAL_URL=http://127.0.0.1:8080",
            "PUPITRE_PORT=8080",
            "PUPITRE_PORT_LAST=8089",
            "PUPITRE_PORT_RANGE=8080-8089",
            "PUPITRE_PROCESS=server",
            "PUPITRE_PROCESS_DIR=/home/dev/projects/intranet",
            "PUPITRE_PROCESS_SERVER_PORT=8080",
            "PUPITRE_PROCESS_SERVER_PORT_RANGE=8080-8089",
            "PUPITRE_PROCESS_SERVER_URL=https://api.flyleaf.dev",
            "PUPITRE_PROCESS_WEB_CLIENT_PORT=5173",
            "PUPITRE_PROCESS_WEB_CLIENT_PORT_RANGE=5173-5173",
            "PUPITRE_PROCESS_WEB_CLIENT_URL=http://intranet.localhost:5173",
            "PUPITRE_PROJECT=intranet",
            "PUPITRE_PROJECTS_DIR=/home/dev/projects",
            "PUPITRE_PROJECT_DIR=/home/dev/projects/intranet",
            "PUPITRE_PROJECT_URL=https://api.flyleaf.dev",
            "PUPITRE_PUBLIC_URL=https://api.flyleaf.dev",
            "PUPITRE_ROUTE_ADMIN_V2_PORT=8081",
            "PUPITRE_ROUTE_ADMIN_V2_URL=http://127.0.0.1:8081",
            "PUPITRE_ROUTE_API_PORT=8080",
            "PUPITRE_ROUTE_API_URL=https://api.flyleaf.dev",
            "PUPITRE_URL=https://api.flyleaf.dev",
        ]
    );
}

#[test]
fn an_unpublished_process_has_no_public_url_and_a_machine_without_domain_no_domain() {
    let project = intranet();
    let env = project.process_environment(PROJECTS_DIR, "", &project.processes[1]);

    for absent in ["PUPITRE_PUBLIC_URL", "PUPITRE_DOMAIN"] {
        assert!(!env.contains_key(absent), "{absent} must be absent: {env:?}");
    }

    assert_eq!(env["PUPITRE_URL"], "http://intranet.localhost:5173");
    assert_eq!(env["PUPITRE_PROCESS_DIR"], "/home/dev/projects/intranet/client");
}

#[test]
fn pairs_sort_as_whole_strings() {
    let env = Environment::from([("X".to_string(), "a".to_string()), ("X2".to_string(), "b".to_string())]);

    assert_eq!(list(&env), ["X2=b", "X=a"]);
}

fn file_of(projects: Vec<Project>, domain: &str) -> File {
    let fake = sys::fake::FakeSys::new();
    let mut file = File::load(&sys::fake::SysContext::new(&fake), &Paths::default());
    file.projects = projects;
    file.domain = domain.into();

    file
}

#[test]
fn a_terminal_takes_the_deepest_declared_folder_holding_it() {
    let document = file_of(vec![intranet(), single("blog", "blog", 3000, "bun dev", vec![])], DOMAIN).environment_document();

    for (dir, process) in [
        ("/home/dev/projects/intranet", "server"),
        ("/home/dev/projects/intranet/src/main", "server"),
        ("/home/dev/projects/intranet/client", "web-client"),
        ("/home/dev/projects/intranet/client/src", "web-client"),
        ("/home/dev/projects/intranet-old", ""),
        ("/home/dev/projects", ""),
        ("/home/dev/projects/blog", "blog"),
    ] {
        let env = document.at(dir);

        assert_eq!(lookup(&env, "PUPITRE_PROCESS"), process, "{dir}");
        assert!(
            lookup(&env, "PUPITRE") == "1" && lookup(&env, "PUPITRE_DOMAIN") == DOMAIN,
            "{dir}: the machine's variables hold everywhere"
        );
    }
}

#[test]
fn a_project_root_without_a_process_gets_the_project_alone() {
    let mut project = intranet();
    project.processes[0].dir = "server".into();

    let env = file_of(vec![project], "").environment_document().at("/home/dev/projects/intranet");

    assert!(
        lookup(&env, "PUPITRE_PROJECT") == "intranet"
            && lookup(&env, "PUPITRE_PROCESS").is_empty()
            && lookup(&env, "PUPITRE_PROCESS_SERVER_PORT") == "8080",
        "the project's own variables, no process's: {env:?}"
    );
}

#[test]
fn the_local_file_is_written_as_go_writes_it() {
    let fake = sys::fake::FakeSys::new();
    fake.lock().files.insert(
        DEFAULT_LOCAL.into(),
        br#"{"projects": [{"name": "Bad <Name>", "processes": [ 1,  2 ]}, {"name": "web", "dir": "web", "processes": [{"id": "web", "pkgmgr": "bun", "host": "127.0.0.1", "port": 3000, "cmd": "a && b"}]}]}"#
            .to_vec(),
    );
    let ctx = sys::fake::SysContext::new(&fake);

    let mut file = File::load(&ctx, &Paths::default());
    file.update(&ctx, "web", Patch { boot: Some(true), ..Patch::default() }).unwrap();

    let want = r#"{
  "projects": [
    {
      "name": "web",
      "dir": "web",
      "processes": [
        {
          "id": "web",
          "dir": ".",
          "pkgmgr": "bun",
          "host": "127.0.0.1",
          "port": 3000,
          "routes": [],
          "cmd": "a && b",
          "port_span": 1
        }
      ],
      "boot": true,
      "runtimes": {},
      "protected": false
    },
    {
      "name": "Bad <Name>",
      "processes": [
        1,
        2
      ]
    }
  ]
}
"#;
    let escaped = |code: &str| format!("{}u{code}", '\\');
    let want = want.replace('&', &escaped("0026")).replace('<', &escaped("003c")).replace('>', &escaped("003e"));

    assert_eq!(String::from_utf8(fake.lock().files[DEFAULT_LOCAL].clone()).unwrap(), want, "markup is escaped as json.Marshal escapes it");
    assert_eq!(fake.lock().modes[DEFAULT_LOCAL] & 0o777, 0o600);
}
