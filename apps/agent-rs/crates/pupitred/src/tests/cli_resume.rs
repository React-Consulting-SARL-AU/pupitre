use super::Setup;

const RECORD: &str = "{\n  \"windows\": [\n    \"web/web\"\n  ]\n}\n";

fn ahead_of_this_binary(setup: &Setup) {
    setup.set_env("PUPITRE_LEDGER_PATH", &setup.path("migrations.json"));
    setup.set_env("PUPITRE_BACKUPS_PATH", &setup.path("backups"));
}

fn declare_web(setup: &Setup) {
    setup.put(registry::DEFAULT_CONF, b"web|web|-|bun|127.0.0.1|3000|web|bun run dev --port 3000\n");
    setup.fake.lock().dirs.insert("/home/dev/projects/web".to_string());
}

#[test]
fn resume_leaves_the_record_alone_when_the_configuration_is_not_current() {
    let setup = Setup::new();
    ahead_of_this_binary(&setup);
    setup.put("/etc/pupitre/install.json", br#"{"modules":[]}"#);
    setup.put(&setup.path("migrations.json"), br#"{"revision": 99, "applied": []}"#);
    declare_web(&setup);
    setup.put(registry::DEFAULT_RUNNING, RECORD.as_bytes());

    let ran = setup.run(&["resume"]);
    assert!(ran.code == 0 && ran.stdout.is_empty(), "code = {}, stdout = {}", ran.code, ran.stdout);

    assert_eq!(setup.file(registry::DEFAULT_RUNNING).as_deref(), Some(RECORD), "the record was rewritten");
    assert!(!setup.fake.lock().windows.contains_key("web/web"), "nothing must start on a configuration this binary does not read");
}

#[test]
fn resume_brings_the_recorded_windows_back() {
    let setup = Setup::new();
    declare_web(&setup);
    setup.put(registry::DEFAULT_RUNNING, br#"{"windows": ["web/web"]}"#);

    let ran = setup.run(&["resume"]);
    assert!(ran.code == 0 && ran.stdout.trim() == "web/web", "code = {}, stdout = {}", ran.code, ran.stdout);
}

#[test]
fn install_refuses_when_the_configuration_is_not_current() {
    let setup = Setup::new();
    ahead_of_this_binary(&setup);
    setup.put("/etc/pupitre/install.json", br#"{"modules":["tool.demo"],"config":{}}"#);
    setup.put(&setup.path("migrations.json"), br#"{"revision": 99, "applied": []}"#);

    let ran = setup.run(&["install", "--only=tool.demo"]);
    assert!(ran.code == 1 && ran.stderr.contains("migration_required"), "code = {}, stderr = {}", ran.code, ran.stderr);

    assert!(!setup.fake.lock().mutations.join("\n").contains("tool.demo"), "nothing must be installed");
}

#[test]
fn install_migrates_before_reading_the_configuration() {
    let setup = Setup::new();
    ahead_of_this_binary(&setup);
    setup.put("/etc/pupitre/install.json", br#"{"modules":["db.broken"],"config":{}}"#);

    let ran = setup.run(&["install", "--only=db.broken"]);
    assert!(
        ran.code == 1 && ran.stderr.contains("install-package"),
        "the install must have run: code = {}, stderr = {}",
        ran.code,
        ran.stderr
    );

    assert!(setup.file(&setup.path("migrations.json")).is_some(), "the ledger must have been brought to the revision this binary reads");
}

#[test]
fn report_says_a_run_nobody_finished_was_interrupted() {
    let setup = Setup::new();
    let running = format!(
        r#"{{"started_at":"2026-09-04T12:00:00Z","finished_at":"","agent_version":"dev","modules":[{{"id":"db.postgres","status":"ok","steps":[{{"step":"apt","status":"ok","ms":3}},{{"step":"cluster","status":"start","ms":0,"replay":"pupitred install --only=db.postgres"}}]}}],"failed":[],"warned":[],"report_path":"{}"}}"#,
        setup.path("report.json")
    );

    std::fs::write(setup.path("report.json"), running).unwrap();

    let held = sys::lock::acquire(&setup.path("install.lock")).unwrap().expect("the install lock");

    let ran = setup.run(&["report"]);
    assert!(
        ran.code == 0 && ran.stdout.contains(r#""finished_at": """#) && ran.stdout.contains(r#""status": "start""#),
        "while the lock is held the run is under way: code = {}, stdout = {}, stderr = {}",
        ran.code,
        ran.stdout,
        ran.stderr
    );

    drop(held);

    let ran = setup.run(&["report"]);
    assert!(
        ran.code == 0
            && !ran.stdout.contains(r#""finished_at": """#)
            && ran.stdout.contains(r#""status": "fail""#)
            && ran.stdout.contains(r#""db.postgres""#),
        "once the lock is free the run is over: code = {}, stdout = {}, stderr = {}",
        ran.code,
        ran.stdout,
        ran.stderr
    );
}
