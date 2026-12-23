use serde_json::json;

use super::*;

fn web() -> serde_json::Value {
    json!({
        "name": "web", "dir": "web", "path": "/home/dev/projects/web", "repo": "https://github.com/me/web", "branch": "feat/planning",
        "processes": [{
            "id": "web", "dir": ".", "path": "/home/dev/projects/web", "pkgmgr": "bun", "host": "127.0.0.1", "port": 3000,
            "routes": [], "cmd": "bun run dev --port 3000", "state": "online",
        }],
        "state": "online", "boot": false, "runtimes": {}, "protected": true,
    })
}

fn param(raw: &str, key: &str) -> String {
    let params: serde_json::Value = gocompat::json::unmarshal(raw.as_bytes()).unwrap();

    params[key].as_str().unwrap_or_default().to_string()
}

/// The handlers of web, one project with one process, standing in for state's and the database module's own.
fn fixture() -> Server {
    let mut server = server(License::Dev);

    for cmd in ["project.up", "project.down", "project.restart"] {
        server.register(cmd, |_, raw| {
            let name = param(raw, "name");

            if name != "web" {
                return Err(registry::not_found(&name));
            }

            Ok(json!({"state": "online"}))
        });
    }

    server.register("status", |_, _| {
        Ok(json!({
            "services": [{"id": "db.postgres", "name": "PostgreSQL", "state": "running", "configured": true, "runs": true, "version": "17.2"}],
            "projects": [web()],
        }))
    });
    server.register("project.list", |_, _| Ok(json!({"projects": [web()]})));
    server.register("project.logs", |_, _| Ok(json!({"lines": []})));
    server.register("project.branches", |_, _| {
        Ok(json!({"repo": true, "root": "/home/dev/projects/web", "current": "feat/planning", "dirty": false, "local": ["main", "feat/planning"], "remote": []}))
    });
    server.register("project.sync", |_, _| Ok(json!({"pulled": true, "installed": false, "state": "online"})));
    server.register("db.url", |_, _| Ok(json!({"url": "postgresql://dev@127.0.0.1:5432/postgres"})));
    server.register("db.import", |_, _| Ok(json!({"imported": ["shop"]})));
    server.register("doctor", |_, _| {
        Ok(json!({"checks": [
            {"name": "pupitred", "ok": true},
            {"name": "core.system", "ok": false, "message": "not installed", "fix": "sudo pupitred install"},
        ]}))
    });

    server
}

#[test]
fn dev_covers_the_driving_verbs() {
    let server = fixture();

    let cases: [(&[&str], &str); 13] = [
        (&["up", "web"], "web"),
        (&["status"], "web"),
        (&["logs", "web", "-n", "5"], ""),
        (&["branch"], "web"),
        (&["branch", "web"], "feat/planning"),
        (&["attach", "web"], "tmux attach-session -t =pupitre:=web/web"),
        (&["attach", "web", "web"], "tmux attach-session -t =pupitre:=web/web"),
        (&["logs", "web", "web", "-n", "5"], ""),
        (&["up", "web", "web"], "web"),
        (&["db", "url"], "postgresql://dev@127.0.0.1:5432/postgres"),
        (&["db", "url", "postgres"], "postgresql://dev@127.0.0.1:5432/postgres"),
        (&["restart", "web"], "web"),
        (&["down", "web"], "web"),
    ];

    for (args, want) in cases {
        let got = dev(&server, args);

        assert_eq!(got.code, 0, "dev {} exited {}\n{}", args.join(" "), got.code, got.stderr);
        assert!(got.stdout.contains(want), "dev {} printed {:?}, want {want:?} inside", args.join(" "), got.stdout);
    }
}

#[test]
fn dev_prints_the_columns_go_printed() {
    let server = fixture();

    assert_eq!(dev(&server, &["up", "web"]).stdout, format!("{:<24} {:<9}\n", "web", "online"));
    assert_eq!(
        dev(&server, &["status"]).stdout,
        format!("{:<24} {:<9} 17.2\n\n{:<24} {:<9} {:<11} feat/planning\n", "db.postgres", "running", "web", "online", "port 3000")
    );
    assert_eq!(dev(&server, &["branch", "web"]).stdout, "web · feat/planning\n    main\n  * feat/planning\n");
    assert_eq!(dev(&server, &["attach", "web", "--json"]).stdout, "{\n  \"command\": \"tmux attach-session -t =pupitre:=web/web\"\n}\n");
}

#[test]
fn dev_sync_and_doctor_report_what_happened() {
    let server = fixture();

    let synced = dev(&server, &["sync", "web"]);
    assert!(synced.code == 0 && synced.stdout.contains("web ·"), "{synced:?}");

    let checked = dev(&server, &["doctor"]);
    assert!(checked.code == 1 && checked.stdout.contains("KO"), "{checked:?}");
}

#[test]
fn dev_answers_in_json_on_demand() {
    let server = fixture();

    let got = dev(&server, &["status", "--json"]);
    assert_eq!(got.code, 0, "stderr = {:?}", got.stderr);

    let value = contract::decode(got.stdout.as_bytes())
        .unwrap_or_else(|error| panic!("--json must print the protocol answer: {error}\n{}", got.stdout));

    contract::validate("StatusResult", &value).unwrap_or_else(|error| panic!("--json violates StatusResult: {error:?}"));
}

#[test]
fn dev_refuses_what_it_cannot_do() {
    let server = fixture();

    for args in [&[][..], &["fly"], &["up"], &["up", "--bogus"], &["db", "explode"]] {
        let got = dev(&server, args);

        assert!(got.code == 2 && got.stderr.contains("usage"), "dev {} exited {}, stderr = {:?}", args.join(" "), got.code, got.stderr);
    }

    let unknown = dev(&server, &["up", "absent"]);
    assert!(unknown.code == 1 && unknown.stderr.contains("project_not_found"), "{unknown:?}");
    assert!(unknown.stderr.contains("project.list"), "a refusal must carry its fix: {:?}", unknown.stderr);
}

#[test]
fn dev_refuses_everything_in_restricted_mode() {
    let mut server = server(License::Restricted);
    server.register("project.up", |_, _| Ok(json!({"state": "online"})));

    let got = dev(&server, &["up", "web"]);

    assert!(got.code == 1 && got.stderr.contains("license_required"), "{got:?}");
}

#[test]
fn dev_db_names_the_dumps_it_imported() {
    let got = dev(&fixture(), &["db", "import"]);

    assert_eq!(got.code, 0, "stderr = {:?}", got.stderr);
    assert!(got.stdout.contains("shop"), "db import must name what it loaded: {:?}", got.stdout);
}

fn with_a_kit() -> Server {
    let mut server = server(License::Dev);
    let kit = json!({
        "name": "ui-kit", "dir": "ui-kit", "path": "/home/dev/projects/ui-kit", "branch": "main", "processes": [],
        "state": "stopped", "boot": false, "runtimes": {}, "protected": true,
    });

    let listed = kit.clone();
    server.register("status", move |_, _| Ok(json!({"services": [], "projects": [listed.clone()]})));
    server.register("project.list", move |_, _| Ok(json!({"projects": [kit.clone()]})));
    server.register("project.up", |_, raw| {
        if param(raw, "name") == "all" {
            return Ok(
                json!({"state": "online", "projects": [{"name": "web", "state": "online"}, {"name": "ui-kit", "state": "stopped"}]}),
            );
        }

        Ok(json!({"state": "stopped"}))
    });

    server
}

#[test]
fn a_project_without_a_process_never_reads_as_stopped() {
    let server = with_a_kit();

    i18n::isolated(|| {
        assert_eq!(dev(&server, &["status"]).stdout, format!("{:24} {:21} main\n", "ui-kit", "no process"));

        let up = dev(&server, &["up", "ui-kit"]);
        assert!(up.code == 0 && up.stdout.contains("no process") && !up.stdout.contains("stopped"), "{up:?}");

        let all = dev(&server, &["up", "all"]);
        assert!(all.stdout.contains("web") && !all.stdout.contains("ui-kit"), "{all:?}");
    });
}

#[test]
fn asking_its_logs_says_it_has_no_process_rather_than_that_it_is_unknown() {
    let server = with_a_kit();

    for verb in ["logs", "attach"] {
        let got = i18n::isolated(|| dev(&server, &[verb, "ui-kit"]));
        assert!(got.code != 0 && got.stderr.contains("has no process") && !got.stderr.contains("unknown"), "{got:?}");
    }
}
