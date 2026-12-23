use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};

use gocompat::json::Value;
use serde_json::json;
use sys::fake::{Proc, UnitState};

use super::{HELLO, Setup, decode_response, serve_lines};

/// Register already refuses a handler the contract does not know; these are the commands whose handler is not ported yet.
const NOT_YET_SERVED: [(&str, &str); 0] = [];

const BUCKET_UNREACHABLE: &str =
    "the production server reaches a bucket over HTTPS with the system's roots alone, so no test bucket answers it here";

/// The commands whose answer another test holds to its definition, and why it cannot be checked here.
const ANSWERS_CHECKED_ELSEWHERE: [(&str, &str, &str); 6] = [
    (
        "agent.upgrade",
        "a release is verified against the key embedded in the binary, which no test can sign for",
        "crates/selfupdate/tests/selfupdate/commands.rs",
    ),
    ("backup.run", BUCKET_UNREACHABLE, "crates/backup/src/tests/commands.rs a_backup_from_the_protocol_streams_its_steps"),
    (
        "backup.inspect",
        BUCKET_UNREACHABLE,
        "crates/backup/src/tests/commands.rs the_commands_read_their_secrets_on_the_line_after_the_request",
    ),
    ("backup.delete", BUCKET_UNREACHABLE, "crates/backup/src/tests/prune.rs deleting_a_backup_empties_its_prefix_and_tells_the_platform"),
    ("backup.restore.setup", BUCKET_UNREACHABLE, "crates/backup/src/tests/restore.rs a_fresh_server_comes_back_as_the_backup_left_it"),
    ("backup.restore.data", BUCKET_UNREACHABLE, "crates/backup/src/tests/restore.rs a_fresh_server_comes_back_as_the_backup_left_it"),
];

const HOST_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIIIpnKVP1oHEgOAeBppA7YR+8vwKg5ylIyTLxWKT7IaS";
const TRUSTED_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
const SUDO_PASSWORD: &str =
    "$6$rounds=100000$Wq3vX8zYk1pL0sQe$PrJH1rPtYcXhyW28FJS0rQ7sq5jLB9mY/GZ8GL1MQMXesQF1UBBe.X8g.Z1cutPJzEeignRlhLB1GHAcUHivm.";
const ENROLMENT_TOKEN: &str = "enr-jeton-de-test";

struct AnswerCase {
    cmd: &'static str,
    params: Value,
    secret: String,
}

fn case(cmd: &'static str, params: Value) -> AnswerCase {
    AnswerCase { cmd, params, secret: String::new() }
}

fn secret(cmd: &'static str, params: Value, line: String) -> AnswerCase {
    AnswerCase { cmd, params, secret: line }
}

/// In order: each case runs on the machine the ones before it left.
fn answer_cases(platform_url: &str) -> Vec<AnswerCase> {
    let web = json!({"name": "web"});
    let demo = json!({"id": "tool.demo"});
    let api = json!([{"id": "api", "pkgmgr": "bun", "host": "127.0.0.1", "port": 3001, "routes": [{"label": "api", "port": 3001, "subdomain": "api"}], "cmd": "bun run dev --port 3001", "install": "-"}]);
    let none = json!({});

    vec![
        case("hello", json!({"app_version": "0.2.0", "protocol": contract::protocol_version()})),
        case("ping", none.clone()),
        case("catalog", none.clone()),
        case("module.config", demo.clone()),
        case("install.check", json!({"modules": ["tool.demo"], "config": {"tool.demo": {"port": 9000}}})),
        secret(
            "install",
            json!({"modules": ["tool.demo"], "config": {"tool.demo": {"port": 9000}}, "secrets_stdin": true}),
            r#"{"tool.demo":{"password":"s3cret-de-test"}}"#.to_string(),
        ),
        case("upgrade", json!({"modules": ["tool.demo"]})),
        case("report", none.clone()),
        case("probe", none.clone()),
        case("agent.migrate", none.clone()),
        case("snapshot", none.clone()),
        case("status", none.clone()),
        case("service.status", demo.clone()),
        case("service.stop", demo.clone()),
        case("service.start", demo.clone()),
        case("service.restart", demo.clone()),
        case("service.logs", json!({"id": "tool.demo", "lines": 2})),
        case("service.secret", json!({"id": "tool.demo", "key": "DEMO_PASSWORD"})),
        case("completions", json!({"path": "web"})),
        case("project.detect", json!({"dir": "flyleaf"})),
        case("project.list", none.clone()),
        case("project.add", json!({"name": "api", "dir": "api", "repo": "-", "processes": api})),
        case(
            "project.update",
            json!({"name": "api", "patch": {"processes": [{"id": "api", "pkgmgr": "bun", "host": "127.0.0.1", "port": 3001, "routes": [{"label": "api", "port": 3001, "subdomain": "api"}, {"label": "docs", "port": 3002}], "cmd": "bun run dev --port 3001"}]}}),
        ),
        case("project.remove", json!({"name": "api"})),
        case("project.up", web.clone()),
        case("project.restart", web.clone()),
        case("project.debug", json!({"name": "web", "process": "web"})),
        case("project.attach", json!({"name": "web", "process": "web"})),
        case("project.logs", json!({"name": "web", "process": "web"})),
        case("project.install", web.clone()),
        case("project.branches", web.clone()),
        case("project.checkout", json!({"name": "web", "branch": "main"})),
        case("project.pull", web.clone()),
        case("project.sync", web.clone()),
        case("project.git_status", web.clone()),
        case("project.working_tree", web.clone()),
        case("project.diff", json!({"name": "web", "path": "README.md"})),
        case("project.url", web.clone()),
        case("project.env", web.clone()),
        case("project.down", web.clone()),
        case("agent.open", json!({"kind": "claude", "project": "web"})),
        case("agent.pair", json!({"kind": "t3code", "label": "laptop"})),
        case("sessions.list", none.clone()),
        case("processes.list", none.clone()),
        case("process.kill", json!({"pid": 5200})),
        case("sessions.clean", none.clone()),
        case("fs.list", json!({"path": "notes"})),
        case("fs.stat", json!({"path": "notes/readme.md", "hash": true})),
        case("fs.read", json!({"path": "notes/readme.md"})),
        case("fs.write", json!({"path": "notes/todo.md", "content": "LSByaWVuCg=="})),
        case("fs.mkdir", json!({"path": "notes/drafts"})),
        case("fs.rename", json!({"path": "notes/todo.md", "to": "notes/drafts/todo.md"})),
        case("fs.remove", json!({"path": "notes/drafts", "recursive": true})),
        case("db.list", json!({"engine": "mysql"})),
        case("db.drop", json!({"engine": "mysql", "name": "shop"})),
        case("db.dump", json!({"engine": "mysql"})),
        case("db.import", json!({"engine": "mysql"})),
        case("db.shell", json!({"engine": "mysql", "name": "shop"})),
        case("db.url", json!({"engine": "mysql", "name": "shop"})),
        case("db.query", json!({"engine": "mysql", "name": "shop", "query": "SELECT 1"})),
        case("tunnel.status", none.clone()),
        case("tunnel.sync", none.clone()),
        case("tunnel.restart", none.clone()),
        case("access.create", json!({"id": "abcdef012345", "name": "Simulateur iOS", "hash": "f".repeat(64), "projects": ["web"]})),
        case("access.update", json!({"id": "abcdef012345", "projects": null})),
        case("access.list", none.clone()),
        case("access.revoke", json!({"id": "abcdef012345"})),
        case("secrets.sync", json!({"project": "web"})),
        case("backup.status", none.clone()),
        case("backup.contents", none.clone()),
        case("backup.restore.abort", none.clone()),
        case("platform.sync", none.clone()),
        case("keys.trust", json!({"public_key": TRUSTED_KEY})),
        case("keys.sync", none.clone()),
        case("keys.list", none.clone()),
        case("doctor", none.clone()),
        case("diag", none.clone()),
        case("harden", json!({"user": "dev"})),
        secret("harden.sudo", json!({"user": "dev", "secrets_stdin": true}), format!(r#"{{"password_hash":"{SUDO_PASSWORD}"}}"#)),
        secret(
            "enroll",
            json!({"platform_url": platform_url, "secrets_stdin": true}),
            format!(r#"{{"enrollment_token":"{ENROLMENT_TOKEN}"}}"#),
        ),
        case("uninstall", json!({"modules": ["tool.demo"]})),
        case("reboot", none),
    ]
}

fn not_yet_served(cmd: &str) -> bool {
    NOT_YET_SERVED.iter().any(|(waiting, _)| *waiting == cmd)
}

fn capabilities(setup: &Setup) -> Vec<String> {
    let cli = setup.cli();

    cli.new_server(&cli.new_engine(), false).capabilities()
}

#[test]
fn the_server_answers_every_command_of_the_contract() {
    let served: BTreeSet<String> = capabilities(&Setup::new()).iter().map(|cmd| contract::params_definition(cmd)).collect();

    let unserved: BTreeSet<String> =
        contract::definition_names().into_iter().filter(|name| name.ends_with("Params") && !served.contains(name)).collect();
    let waiting: BTreeSet<String> = NOT_YET_SERVED.iter().map(|(cmd, _)| contract::params_definition(cmd)).collect();

    assert_eq!(unserved, waiting, "the contract's commands without a handler are exactly those not ported yet");
}

#[test]
fn every_served_command_has_its_answer_checked() {
    let mut checked = BTreeSet::new();

    for case in answer_cases("http://platform.test") {
        assert!(checked.insert(case.cmd), "{} has two cases", case.cmd);
    }

    let served: BTreeSet<String> = capabilities(&Setup::new()).into_iter().collect();
    let excluded = |cmd: &str| ANSWERS_CHECKED_ELSEWHERE.iter().any(|(elsewhere, _, _)| *elsewhere == cmd);

    for cmd in &served {
        assert!(!(checked.contains(cmd.as_str()) && excluded(cmd)), "{cmd} has a case and is excluded");
        assert!(
            checked.contains(cmd.as_str()) || excluded(cmd),
            "{cmd} is served and nothing holds its answer to {}",
            contract::result_definition(cmd)
        );
    }

    for cmd in checked {
        assert!(served.contains(cmd) || not_yet_served(cmd), "{cmd} has a case and is no longer served");
    }

    for (cmd, why, place) in ANSWERS_CHECKED_ELSEWHERE {
        assert!(served.contains(cmd) || not_yet_served(cmd), "{cmd} is excluded and is no longer served");
        assert!(!why.is_empty() && !place.is_empty(), "{cmd} is excluded without saying why and where its answer is checked");
    }
}

/// A platform that answers the state read and the enrolment exchange, and nothing else.
fn console() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());

    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || answer_console(stream));
        }
    });

    url
}

fn answer_console(mut stream: TcpStream) {
    let mut reader = BufReader::new(&stream);
    let mut line = String::new();
    let _ = reader.read_line(&mut line);
    let path = line.split_whitespace().nth(1).unwrap_or_default().to_string();

    let mut length = 0;
    loop {
        line.clear();
        if reader.read_line(&mut line).is_err() || line.trim().is_empty() {
            break;
        }

        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
    }

    let _ = reader.read_exact(&mut vec![0; length]);

    let (status, body) = match path.as_str() {
        "/agent/state" => {
            (200, r#"{"license":"valid","valid_until":"2030-01-01T00:00:00Z","authorized_keys":[],"target_version":"1.4.0"}"#)
        }
        "/agent/exchange" => (200, r#"{"server_token":"jeton-de-serveur-neuf"}"#),
        _ => (204, ""),
    };

    let _ = write!(stream, "HTTP/1.1 {status} Status\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
}

fn seed_machine(setup: &Setup) {
    let mut state = setup.fake.lock();

    for (path, content) in [
        (registry::DEFAULT_CONF, "web|web|https://github.com/me/web|bun|127.0.0.1|3000|web|bun run dev --port 3000\n"),
        ("/home/dev/projects/web/.git", "gitdir\n"),
        ("/home/dev/projects/web/README.md", "# web\n"),
        ("/home/dev/projects/web/.env.example", "API_KEY=\n"),
        ("/home/dev/projects/flyleaf/package.json", "{\"scripts\":{\"dev\":\"vite\"}}\n"),
        ("/home/dev/notes/readme.md", "# notes\n"),
        ("/home/dev/.local/bin/claude", "claude\n"),
        ("/proc/meminfo", "MemTotal:       4015000 kB\n"),
        (daemon::DEFAULT_HOST_KEY_PATH, &format!("{HOST_KEY}\n")),
        ("/root/.ssh/authorized_keys", &format!("{TRUSTED_KEY} jordan@laptop\n")),
        (sudo::BINARY, "pupitred"),
        (sudo::PATH, sudo::OPEN),
        ("/etc/shadow", "root:*:20000:0:99999:7:::\ndev:!:20000:0:99999:7:::\n"),
    ] {
        state.files.insert(path.to_string(), content.as_bytes().to_vec());
    }

    for dir in ["/home/dev/projects/web", "/home/dev/projects/flyleaf", "/home/dev/notes"] {
        state.dirs.insert(dir.to_string());
    }

    state.serves("web/web", 3000);
    state.answer("SHOW DATABASES", "mysql\nshop\n");
    state.answer("rev-parse --show-toplevel", "/home/dev/projects/web\n");
    state.answer("rev-parse --abbrev-ref HEAD", "main\n");
    state.answer("for-each-ref --format=%(refname:short) refs/heads", "main\n");
    state.replies.insert("claude".to_string(), "2.1.263 (Claude Code)\n".to_string());
    state.spawn(Proc {
        pid: 5200,
        ppid: 1,
        user: "dev".to_string(),
        cpu: 1.5,
        rss: 262144,
        etimes: 30,
        args: "/home/dev/.local/bin/codex exec".to_string(),
        ..Proc::default()
    });
    state.units.insert("ssh".to_string(), UnitState::Active);
    state.files.insert(runtime::mise::PATH.to_string(), b"mise".to_vec());
    state.tools.insert("npm:t3".to_string(), "0.1.15".to_string());
    state.units.insert(ai::t3code::UNIT.to_string(), UnitState::Active);
    state.answer("pair --ttl 5m", "Pairing URL: http://127.0.0.1:3773/pair#token=X\nExpires: 2026-12-09T19:25:30.086Z\n");
    state.modes.insert(sudo::BINARY.to_string(), 0o755);
    state.modes.insert(sudo::PATH.to_string(), 0o440);
}

/// A command that takes a secret line gets a session of its own, the way the app sends it.
fn answer(server: &protocol::Server, case: &AnswerCase) -> Value {
    if case.secret.is_empty() {
        let result = server.call(case.cmd, &case.params, None).unwrap_or_else(|error| panic!("{}: {error:?}", case.cmd));

        return contract::decode(result.get().as_bytes()).unwrap();
    }

    let request = json!({"id": 2, "cmd": case.cmd, "params": case.params}).to_string();
    let lines = serve_lines(server, &[HELLO, &request, &case.secret]);

    let response = decode_response(lines.last().unwrap());
    assert_eq!(response["ok"], true, "{}: {}", case.cmd, lines.last().unwrap());

    response["result"].clone()
}

#[test]
fn every_answer_matches_its_result_definition() {
    let setup = Setup::new();
    setup.set_env("PUPITRE_PROJECT_INSTALL_LOCK_PATH", &setup.path("project-install.lock"));
    setup.set_env("PUPITRE_ACCESS_LOCK_PATH", &setup.path("access.lock"));
    seed_machine(&setup);

    let url = console();
    setup.set_env("PUPITRE_PLATFORM_URL", &url);

    let lines = setup.serve_on(&[
        HELLO,
        r#"{"id":2,"cmd":"install","params":{"modules":["tool.demo","db.mysql","exposure.cloudflare"],"config":{"core.system":{"git_name":"Jordan","git_email":"jordan@example.org"},"tool.demo":{"port":9000},"db.mysql":{"engine":"mysql","port":3306,"app_user":"app","remote_user":"remote"},"exposure.cloudflare":{"domain":"pupitre.sh","account_tag":"0123456789abcdef0123456789abcdef","tunnel_id":"01234567-89ab-cdef-0123-456789abcdef"}},"secrets_stdin":true}}"#,
        r#"{"tool.demo":{"password":"s3cret-de-test"},"db.mysql":{"app_password":"app-s3cret","remote_password":"remote-s3cret"},"exposure.cloudflare":{"tunnel_secret":"tunnel-s3cret"}}"#,
    ]);

    let installed = decode_response(lines.last().unwrap());
    assert!(
        installed["ok"] == true && installed["result"]["failed"].as_array().is_some_and(Vec::is_empty),
        "install: {}",
        lines.last().unwrap()
    );

    {
        let mut state = setup.fake.lock();
        let env = state.files.entry(sys::env::PATH.to_string()).or_default();
        env.extend_from_slice(b"PUPITRE_DEBUG_PORTS=\"web/web:9229\"\n");
    }

    setup.set_euid(0);

    let cli = setup.cli();
    let server = cli.new_server(&cli.new_engine(), false);
    let mut failures = BTreeMap::new();

    for case in answer_cases(&url).iter().filter(|case| !not_yet_served(case.cmd)) {
        let result = answer(&server, case);

        if let Err(error) = contract::validate(&contract::result_definition(case.cmd), &result) {
            failures.insert(case.cmd, error.to_string());
        }
    }

    assert!(failures.is_empty(), "answers outside their definition: {failures:#?}");
}
