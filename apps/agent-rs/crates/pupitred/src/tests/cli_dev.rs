use std::collections::BTreeMap;

use contract::{ModuleStatus, Report};
use modules::Request;

use super::Setup;

fn secrets() -> modules::Secrets {
    BTreeMap::from([("tool.demo".to_string(), BTreeMap::from([("password".to_string(), "s3cret-de-test".to_string())]))])
}

fn write_install_json(setup: &Setup, request: &Request) {
    std::fs::write(setup.path("install.json"), gocompat::json::marshal(request)).unwrap();
}

fn decode_report(stdout: &str) -> Report {
    let value = contract::decode(stdout.as_bytes()).unwrap_or_else(|error| panic!("report is not JSON: {error}\n{stdout}"));

    contract::validate("ReportResult", &value).unwrap_or_else(|error| panic!("report violates ReportResult: {error}"));

    gocompat::json::unmarshal(stdout.as_bytes()).unwrap()
}

#[test]
fn the_development_build_installs_without_a_token() {
    let setup = Setup::new();
    setup.unenrol();
    write_install_json(&setup, &Request { modules: vec!["tool.demo".to_string()], secrets: secrets(), ..Request::default() });

    let ran = setup.run(&["install", "--only=tool.demo"]);
    assert!(ran.code == 0 && !ran.stderr.contains("license_required"), "code = {}, stderr:\n{}", ran.code, ran.stderr);
}

#[test]
fn install_runs_on_a_dev_build() {
    let setup = Setup::new();
    write_install_json(
        &setup,
        &Request {
            modules: vec!["tool.demo".to_string(), "db.broken".to_string()],
            config: BTreeMap::from([("tool.demo".to_string(), BTreeMap::from([("port".to_string(), 9000.into())]))]),
            secrets: secrets(),
            ..Request::default()
        },
    );

    let ran = setup.run(&["install"]);
    assert_eq!(ran.code, 1, "stderr:\n{}", ran.stderr);

    for want in [
        "✓ tool.demo · install-package",
        "✗ db.broken · install-package",
        "replay: sudo pupitred install --only=db.broken",
        "1 failed step(s)",
    ] {
        assert!(ran.stderr.contains(want), "stderr lacks {want}:\n{}", ran.stderr);
    }

    assert!(!ran.stderr.contains("s3cret-de-test"), "secret printed on the terminal");

    assert_eq!(setup.file("/etc/pupitre/demo/tool.demo.conf").as_deref(), Some("port=9000\n"), "install.json values were not applied");
    assert_eq!(setup.fake.lock().env_value("DEMO_PASSWORD"), "s3cret-de-test");

    let reported = setup.run(&["report"]);
    assert_eq!(reported.code, 0, "report");

    let report = decode_report(&reported.stdout);
    assert!(report.failed.len() == 1 && report.modules[0].status == ModuleStatus::Fail, "unexpected report: {report:?}");
}

#[test]
fn install_only_and_skip_filter_the_request() {
    let setup = Setup::new();
    write_install_json(
        &setup,
        &Request { modules: vec!["tool.demo".to_string(), "db.broken".to_string()], secrets: secrets(), ..Request::default() },
    );

    let ran = setup.run(&["install", "--skip=db.broken"]);
    assert!(
        ran.code == 0 && !ran.stderr.contains("db.broken") && ran.stderr.contains("No failed step"),
        "code = {}, stderr:\n{}",
        ran.code,
        ran.stderr
    );

    let ran = setup.run(&["install", "--only=tool.demo"]);
    assert!(
        ran.code == 0 && ran.stderr.contains("· tool.demo · install-package (already done)"),
        "replay code = {}, stderr:\n{}",
        ran.code,
        ran.stderr
    );

    assert!(setup.fake.lock().packages.get("tool-demo").is_some_and(|version| !version.is_empty()), "tool.demo not installed");
}

#[test]
fn install_only_answers_for_a_module_left_for_later() {
    let setup = Setup::new();
    write_install_json(
        &setup,
        &Request { modules: vec!["tool.demo".to_string()], defer: vec!["tool.demo".to_string()], secrets: secrets(), ..Request::default() },
    );

    let ran = setup.run(&["install"]);
    assert!(
        ran.code == 0 && !ran.stderr.contains("tool.demo · write-config"),
        "a plain replay must leave a deferred module unconfigured, code = {}:\n{}",
        ran.code,
        ran.stderr
    );

    let ran = setup.run(&["install", "--only=tool.demo"]);
    assert!(ran.code == 0 && ran.stderr.contains("✓ tool.demo · write-config"), "code = {}, stderr:\n{}", ran.code, ran.stderr);

    assert_eq!(setup.fake.lock().env_value("DEMO_PASSWORD"), "s3cret-de-test", "the named replay did not configure the module");

    // The engine writes through the machine it was given, not through the file the CLI read.
    let written = setup.file(&setup.path("install.json")).unwrap_or_default();
    assert!(!written.contains(r#""defer""#), "install.json still defers tool.demo:\n{written}");
}
