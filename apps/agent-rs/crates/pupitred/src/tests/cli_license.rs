use time::Duration;

use super::{Setup, decode_response, error_code};

fn last_read(setup: &Setup, days_ago: i64) {
    let read = gocompat::time::now_local() - Duration::days(days_ago);
    let cache = license::Cache { state: "valid".to_string(), valid_until: read + Duration::hours(24), checked_at: read };

    setup.put(license::DEFAULT_CACHE_PATH, &gocompat::json::marshal(&cache));
}

fn declare_project(setup: &Setup) {
    setup.put(registry::DEFAULT_CONF, b"web|web|-|bun|127.0.0.1|3000|web|bun run dev --port 3000\n");

    let mut state = setup.fake.lock();
    state.dirs.insert("/home/dev/projects/web".to_string());
    state.serves("web/web", 3000);
}

fn start_project(setup: &Setup) {
    last_read(setup, 0);

    let lines = setup.serve_on(&[
        r#"{"id":1,"cmd":"hello","params":{"app_version":"0.2.0","protocol":3}}"#,
        r#"{"id":2,"cmd":"project.up","params":{"name":"web"}}"#,
    ]);

    assert_eq!(decode_response(&lines[1])["result"]["state"], "online", "the project did not start: {}", lines[1]);
}

fn hello_license(line: &str) -> String {
    let response = decode_response(line);
    assert_eq!(response["ok"], true, "hello failed: {line}");

    response["result"]["license"].as_str().unwrap().to_string()
}

fn projects(line: &str) -> Vec<gocompat::json::Value> {
    let response = decode_response(line);
    assert_eq!(response["ok"], true, "snapshot failed: {line}");

    response["result"]["projects"].as_array().cloned().unwrap_or_default()
}

#[test]
fn six_days_without_the_platform_change_nothing() {
    let setup = Setup::new();
    declare_project(&setup);
    last_read(&setup, 6);

    let lines = setup.serve_on(&[
        r#"{"id":1,"cmd":"hello","params":{"app_version":"0.2.0","protocol":3}}"#,
        r#"{"id":2,"cmd":"catalog","params":{}}"#,
        r#"{"id":3,"cmd":"snapshot","params":{}}"#,
    ]);

    assert_eq!(hello_license(&lines[0]), "grace", "license on the sixth day");
    assert_eq!(decode_response(&lines[1])["ok"], true, "catalog refused on the sixth day: {}", lines[1]);
    assert_eq!(projects(&lines[2]).len(), 1, "the projects are gone: {}", lines[2]);
}

#[test]
fn on_the_eighth_day_the_agent_restricts_itself_without_stopping_anything() {
    let setup = Setup::new();
    declare_project(&setup);
    start_project(&setup);

    last_read(&setup, 8);
    let before = setup.fake.lock().mutations.len();

    let lines = setup.serve_on(&[
        r#"{"id":1,"cmd":"hello","params":{"app_version":"0.2.0","protocol":3}}"#,
        r#"{"id":2,"cmd":"install","params":{"modules":["tool.demo"]}}"#,
        r#"{"id":3,"cmd":"snapshot","params":{}}"#,
        r#"{"id":4,"cmd":"status","params":{}}"#,
        r#"{"id":5,"cmd":"ping","params":{}}"#,
    ]);

    assert_eq!(hello_license(&lines[0]), "restricted", "license on the eighth day");
    assert_eq!(error_code(&lines[1]), "license_required");

    let listed = projects(&lines[2]);
    assert!(listed.len() == 1 && listed[0]["state"] == "online", "the project is no longer running: {}", lines[2]);

    for line in &lines[3..] {
        assert_eq!(decode_response(line)["ok"], true, "command refused in restricted mode: {line}");
    }

    let mutations = setup.fake.lock().mutations.clone();
    assert_eq!(mutations.len(), before, "restricted mode touched the machine: {:?}", &mutations[before..]);
}
