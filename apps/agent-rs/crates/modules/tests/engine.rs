mod support;

use std::sync::{Arc, Mutex};

use contract::{ErrorCode, Field, FieldProblem, License, Manifest, ModuleReport, ModuleStatus, REMEDY_INVALID_FIELDS, StepStatus};
use gocompat::json::Value;
use modtest::{DEFAULT_VERSION, Failing, FakeSys, OTHER_VERSION, Passing, UnitState, VERSION_FIELD};
use modules::{Context, Module, Preflighter, Registry, Request, Result, Status};
use serde_json::json;
use support::*;
use time::Duration;

fn demo(id: &str) -> Passing {
    Passing::new(id)
}

fn tool_demo() -> Passing {
    Passing { requires: ids(&["core.system"]), unit: "demo".into(), env_key: "DEMO_PASSWORD".into(), ..Passing::new("tool.demo") }
}

fn installed(fake: &FakeSys, pkg: &str) -> bool {
    fake.lock().packages.contains_key(pkg)
}

#[test]
fn failed_module_does_not_stop_the_next() {
    let fake = FakeSys::new();
    let engine = new_engine(
        &fake,
        registry![
            Failing {
                id: "db.broken".into(),
                fail_at: "install-package".into(),
                message: "E: Unable to locate package db-broken".into(),
                ..Failing::default()
            },
            Passing { unit: "demo".into(), env_key: "DEMO_PASSWORD".into(), ..demo("tool.demo") },
        ],
        Some(License::Valid),
    );

    let (sink, collected) = collect();
    let result = engine
        .install(Request { secrets: secrets("tool.demo", "password", SECRET), ..request(&["tool.demo", "db.broken"]) }, Some(sink))
        .unwrap();

    contract::validate_value("InstallResult", &result).unwrap();
    assert_eq!(result.failed, Some(ids(&["db.broken"])));

    let events = events(&collected);
    let broken = events.iter().find(|event| event.module == "db.broken" && event.status == StepStatus::Fail).unwrap();
    assert!(
        broken.message == "E: Unable to locate package db-broken" && broken.replay == "sudo pupitred install --only=db.broken",
        "the fail event must carry the message and the replay: {broken:?}"
    );

    assert!(
        installed(&fake, "tool-demo") && fake.lock().units["demo"] == UnitState::Active,
        "tool.demo must be installed after db.broken failed"
    );

    let demo_steps: Vec<String> = events
        .iter()
        .filter(|event| event.module == "tool.demo" && event.status != StepStatus::Start)
        .map(|event| format!("{}={}", event.step, gocompat::json::marshal_string(&event.status).trim_matches('"')))
        .collect();
    assert_eq!(demo_steps, ["install-package=ok", "write-config=ok", "store-password=ok", "enable-service=ok"]);

    let report = read_report(&engine);
    assert!(
        report.modules.len() == 2
            && report.modules[0].id == "db.broken"
            && report.modules[0].status == ModuleStatus::Fail
            && report.modules[1].status == ModuleStatus::Ok,
        "unexpected module reports: {:?}",
        report.modules
    );

    let failed = &report.modules[0].steps[1];
    assert!(
        failed.status == StepStatus::Fail
            && failed.replay == "sudo pupitred install --only=db.broken"
            && failed.message == "E: Unable to locate package db-broken",
        "unexpected failed step: {failed:?}"
    );

    assert!(report.failed == ids(&["db.broken"]) && report.report_path == engine.report_path, "report accounting mismatch: {report:?}");
}

#[test]
fn replay_on_installed_machine_changes_nothing() {
    let fake = FakeSys::new();
    let engine = new_engine(&fake, registry![demo("core.system"), tool_demo()], Some(License::Valid));
    let replayed = || Request {
        config: config(json!({"tool.demo": {"port": 9000}})),
        secrets: secrets("tool.demo", "password", SECRET),
        persist: true,
        ..request(&["tool.demo"])
    };

    engine.install(replayed(), None).unwrap();

    let mutations = fake.lock().mutations.len();
    assert!(mutations > 0, "first install must change the machine");

    let (sink, collected) = collect();
    let result = engine.install(replayed(), Some(sink)).unwrap();

    assert!(result.failed == Some(vec![]) && result.warned == Some(vec![]), "replay reported problems: {result:?}");

    let events = events(&collected);
    assert!(!events.is_empty(), "replay emitted no step at all");

    for event in &events {
        assert!(
            matches!(event.status, StepStatus::Start | StepStatus::Skip),
            "replay: {} · {} = {:?}, want skip",
            event.module,
            event.step,
            event.status
        );
    }

    assert_eq!(fake.lock().mutations.len(), mutations, "replay wrote to the machine: {:?}", &fake.lock().mutations[mutations..]);

    for module in read_report(&engine).modules {
        assert_eq!(module.status, ModuleStatus::Skip, "{}", module.id);
    }

    let state = fake.lock();
    let remembered = String::from_utf8_lossy(&state.files["/etc/pupitre/install.json"]).into_owned();
    assert!(
        state.modes["/etc/pupitre/install.json"] == 0o600 && remembered.contains(r#""port": 9000"#),
        "install.json must keep the request in 0600: {remembered}"
    );
}

#[test]
fn install_refuses_without_license() {
    let fake = FakeSys::new();
    let engine = new_engine(&fake, registry![demo("tool.demo")], Some(License::Restricted));

    let (sink, collected) = collect();
    let refused = engine.install(request(&["tool.demo"]), Some(sink)).unwrap_err();
    assert_eq!(protocol_code(&refused), ErrorCode::LicenseRequired);

    assert_eq!(
        protocol_code(&engine.uninstall(&ids(&["tool.demo"]), None).unwrap_err()),
        ErrorCode::LicenseRequired,
        "uninstall must refuse too"
    );
    assert_eq!(
        protocol_code(&engine.upgrade(Request::default(), None).unwrap_err()),
        ErrorCode::LicenseRequired,
        "upgrade must refuse too"
    );

    assert!(events(&collected).is_empty() && fake.lock().calls.is_empty(), "nothing must run without license");
    assert!(std::fs::metadata(&engine.report_path).is_err(), "no report must be written without license");

    for granted in [License::Valid, License::Grace, License::Dev] {
        let engine = new_engine(&FakeSys::new(), registry![demo("tool.demo")], Some(granted));

        let result = engine.install(request(&["tool.demo"]), None).unwrap();
        assert_eq!(result.failed, Some(vec![]), "license {granted:?}");
    }
}

#[test]
fn default_license_is_the_build() {
    let engine = new_engine(&FakeSys::new(), registry![demo("tool.demo")], None);

    let result = engine.install(request(&["tool.demo"]), None);

    if license::current() == License::Dev {
        result.expect("dev build must install");
        return;
    }

    assert_eq!(protocol_code(&result.unwrap_err()), ErrorCode::LicenseRequired, "release build must refuse");
}

#[test]
fn resolve_expands_requires_and_orders_by_dependency_then_category() {
    let registry = registry![
        demo("tool.github"),
        Passing { requires: ids(&["runtime.node"]), ..demo("ai.claude") },
        Passing { requires: ids(&["core.system"]), ..demo("runtime.node") },
        demo("core.system"),
        Passing { requires: ids(&["core.system"]), ..demo("core.hardening") },
        Passing { requires: ids(&["core.system"]), ..demo("db.mysql") },
    ];

    let ordered = registry.resolve(&ids(&["ai.claude", "tool.github", "db.mysql", "core.hardening"])).unwrap();
    let names: Vec<String> = ordered.iter().map(|module| module.manifest().id).collect();

    assert_eq!(names, ["core.system", "core.hardening", "runtime.node", "db.mysql", "ai.claude", "tool.github"]);
}

#[test]
fn resolve_refuses_conflicts_unknown_modules_and_cycles() {
    i18n::isolated(|| {
        let registry = registry![
            Passing { conflicts: ids(&["db.mariadb"]), ..demo("db.mysql") },
            demo("db.mariadb"),
            Passing { requires: ids(&["tool.back"]), ..demo("tool.loop") },
            Passing { requires: ids(&["tool.loop"]), ..demo("tool.back") },
        ];

        let conflict = registry.resolve(&ids(&["db.mariadb", "db.mysql"])).err().unwrap();
        assert!(conflict.code == ErrorCode::BadRequest && conflict.message.contains("db.mariadb and db.mysql"), "conflict: {conflict}");

        assert_eq!(registry.resolve(&ids(&["db.nope"])).err().unwrap().code, ErrorCode::ModuleNotFound);

        let cycle = registry.resolve(&ids(&["tool.loop"])).err().unwrap();
        assert!(cycle.code == ErrorCode::Internal && cycle.message.contains("circular"), "cycle: {cycle}");
    });
}

#[test]
fn install_refuses_a_conflict_with_an_installed_module() {
    i18n::isolated(|| {
        let fake = FakeSys::new();
        fake.lock().packages.insert("db-mariadb".into(), "10.11".into());
        let engine = new_engine(
            &fake,
            registry![Passing { conflicts: ids(&["db.mariadb"]), ..demo("db.mysql") }, demo("db.mariadb")],
            Some(License::Valid),
        );

        let refused = engine.install(request(&["db.mysql"]), None).unwrap_err();

        assert!(protocol_code(&refused) == ErrorCode::BadRequest && refused.to_string().contains("already installed"), "got {refused}");
    });
}

#[test]
fn panic_and_bare_errors_are_failures_of_the_module_only() {
    let fake = FakeSys::new();
    let engine = new_engine(
        &fake,
        registry![Failing { id: "ai.panic".into(), fail_at: "write-config".into(), panics: true, ..Failing::default() }, demo("tool.demo")],
        Some(License::Dev),
    );

    let result = engine.install(request(&["ai.panic", "tool.demo"]), None).unwrap();
    assert_eq!(result.failed, Some(ids(&["ai.panic"])));

    let report = read_report(&engine);
    let panicked = report.modules[0].steps.iter().find(|step| step.status == StepStatus::Fail);
    assert!(panicked.is_some_and(|step| step.message.contains("panique")), "the report must keep the panic: {panicked:?}");

    assert!(installed(&fake, "tool-demo"), "tool.demo must still be installed");
}

#[test]
fn warnings_are_accounted_without_failing() {
    let engine = new_engine(
        &FakeSys::new(),
        registry![Failing { id: "tool.noisy".into(), warn_with: "port 8080 is already taken".into(), ..Failing::default() }],
        Some(License::Dev),
    );

    let result = engine.install(request(&["tool.noisy"]), None).unwrap();
    assert!(result.failed == Some(vec![]) && result.warned == Some(ids(&["tool.noisy"])), "result = {result:?}");

    let report = read_report(&engine);
    assert_eq!(report.modules[0].status, ModuleStatus::Warn);

    let said: Vec<&str> =
        report.modules[0].steps.iter().filter(|step| !step.message.is_empty()).map(|step| step.message.as_str()).collect();
    assert_eq!(said, ["port 8080 is already taken"], "the warning must ride on a step of the report");
}

#[test]
fn uninstall_runs_in_reverse_order_and_forgets_the_request() {
    let fake = FakeSys::new();
    let engine = new_engine(&fake, registry![demo("core.system"), tool_demo()], Some(License::Valid));

    engine.install(Request { secrets: secrets("tool.demo", "password", SECRET), persist: true, ..request(&["tool.demo"]) }, None).unwrap();

    let (sink, collected) = collect();
    let result = engine.uninstall(&ids(&["core.system", "tool.demo"]), Some(sink)).unwrap();

    contract::validate_value("UninstallResult", &result).unwrap();

    let events = events(&collected);
    assert!(
        result.failed == Some(vec![]) && events[0].module == "tool.demo" && events.last().unwrap().module == "core.system",
        "uninstall order or result wrong: {result:?} / {events:?}"
    );

    let state = fake.lock();
    assert!(
        !state.packages.contains_key("tool-demo")
            && state.units["demo"] == UnitState::Inactive
            && state.env_value("DEMO_PASSWORD").is_empty(),
        "tool.demo leftovers after uninstall"
    );

    let remembered = String::from_utf8_lossy(&state.files["/etc/pupitre/install.json"]).into_owned();
    assert!(!remembered.contains("tool.demo"), "install.json still remembers tool.demo: {remembered}");
}

#[test]
fn upgrade_only_touches_installed_modules_and_keeps_their_values() {
    let fake = FakeSys::new();
    fake.lock().upgrades.insert("tool-demo".into(), "2.0".into());
    let engine = new_engine(&fake, registry![demo("core.system"), tool_demo(), demo("tool.absent")], Some(License::Valid));

    let first = Request {
        config: config(json!({"tool.demo": {"port": 9000}})),
        secrets: secrets("tool.demo", "password", SECRET),
        persist: true,
        ..request(&["tool.demo"])
    };
    engine.install(first, None).unwrap();

    let (sink, collected) = collect();
    let result = engine.upgrade(Request::default(), Some(sink)).unwrap();

    contract::validate_value("UpgradeResult", &result).unwrap();

    let touched: Vec<String> = events(&collected).into_iter().map(|event| event.module).collect();
    assert!(
        !touched.contains(&"tool.absent".into()) && touched.contains(&"tool.demo".into()) && touched.contains(&"core.system".into()),
        "upgrade touched {touched:?}"
    );

    let state = fake.lock();
    assert!(
        state.packages["tool-demo"] == "2.0"
            && state.env_value("DEMO_PASSWORD") == SECRET
            && state.files["/etc/pupitre/demo/tool.demo.conf"] == b"port=9000\n",
        "upgrade lost the chosen values"
    );
}

const OPEN_REPORT: &str = r#"{"started_at":"2026-09-17T10:00:00Z","agent_version":"0.0.0-test","modules":[{"id":"core.system","status":"ok","steps":[{"step":"install-package","status":"ok","ms":3}]},{"id":"tool.demo","status":"ok","steps":[{"step":"install-package","status":"ok","ms":2},{"step":"write-config","status":"start"}]}],"failed":[],"warned":[],"report_path":"%s"}
"#;

fn open_report(engine: &mut Harness) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    engine.lock_path = dir.path().join("install.lock").to_string_lossy().into_owned();

    std::fs::write(&engine.report_path, OPEN_REPORT.replace("%s", &engine.report_path)).unwrap();

    dir
}

#[test]
fn an_open_report_with_no_lock_holder_is_answered_interrupted() {
    let mut engine = new_engine(&FakeSys::new(), Registry::new(), Some(License::Valid));
    let _dir = open_report(&mut engine);

    let report = engine.report().unwrap();
    assert!(!report.finished_at.is_empty() && report.failed == ids(&["tool.demo"]), "report = {report:?}");

    let demo = &report.modules[1];
    assert!(
        demo.status == ModuleStatus::Fail
            && demo.steps[1].status == StepStatus::Fail
            && !demo.steps[1].message.is_empty()
            && report.modules[0].status == ModuleStatus::Ok,
        "the open step must fail with a reason, the finished module stay: {:?}",
        report.modules
    );

    contract::validate_value("ReportResult", &report).unwrap();
}

#[test]
fn an_open_report_while_the_lock_is_held_stays_open() {
    let mut engine = new_engine(&FakeSys::new(), Registry::new(), Some(License::Valid));
    let _dir = open_report(&mut engine);

    let _held = sys::lock::acquire(&engine.lock_path).unwrap().unwrap();

    let report = engine.report().unwrap();
    assert!(
        report.finished_at.is_empty() && report.modules[1].steps[1].status == StepStatus::Start,
        "a run under way must read as under way: {report:?}"
    );
}

#[test]
fn the_report_is_roots_alone() {
    use std::os::unix::fs::PermissionsExt;

    let engine = new_engine(&FakeSys::new(), registry![demo("tool.demo")], Some(License::Dev));
    std::fs::write(&engine.report_path, "{}\n").unwrap();
    std::fs::set_permissions(&engine.report_path, std::fs::Permissions::from_mode(0o644)).unwrap();

    engine.install(request(&["tool.demo"]), None).unwrap();

    let mode = std::fs::metadata(&engine.report_path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "report mode = {mode:o}, want 0600 even over one an older agent left readable");
}

#[test]
fn report_before_any_install() {
    let engine = new_engine(&FakeSys::new(), Registry::new(), Some(License::Valid));

    assert_eq!(protocol_code(&engine.report().unwrap_err()), ErrorCode::NoReport);
}

#[test]
fn secrets_never_leak() {
    let fake = FakeSys::new();
    fake.lock().fail_program("systemctl", &format!("Failed to enable unit: {SECRET} rejected"));
    let engine = new_engine(
        &fake,
        registry![Passing { unit: "demo".into(), env_key: "DEMO_PASSWORD".into(), ..demo("tool.demo") }],
        Some(License::Valid),
    );

    let (sink, collected) = collect();
    let result =
        engine.install(Request { secrets: secrets("tool.demo", "password", SECRET), ..request(&["tool.demo"]) }, Some(sink)).unwrap();

    assert_eq!(result.failed, Some(ids(&["tool.demo"])));

    for event in events(&collected).iter().filter(|event| event.status == StepStatus::Fail) {
        assert!(
            !event.message.contains(SECRET) && event.message.contains("[secret]"),
            "the fail event must carry the redacted stderr: {event:?}"
        );
    }

    for path in [&engine.report_path, &engine.log_path] {
        let raw = std::fs::read_to_string(path).unwrap();
        assert!(!raw.contains(SECRET), "secret leaked into {path}");
    }

    assert_eq!(fake.lock().env_value("DEMO_PASSWORD"), SECRET, "the secret must still reach /etc/pupitre/env");
}

#[test]
fn step_durations_come_from_the_clock() {
    let mut engine = new_engine(&FakeSys::new(), registry![demo("tool.demo")], Some(License::Dev));
    engine.now = Some(modtest::clock(Duration::seconds(1)));

    let (sink, collected) = collect();
    engine.install(request(&["tool.demo"]), Some(sink)).unwrap();

    for event in events(&collected) {
        if event.status == StepStatus::Start {
            assert_eq!(event.ms, 0, "start event carries a duration: {event:?}");
        } else {
            assert!(event.ms >= 1000, "terminal event without duration: {event:?}");
        }
    }

    let report = read_report(&engine);
    assert!(report.started_at < report.finished_at, "clock did not advance: {} → {}", report.started_at, report.finished_at);
}

#[test]
#[should_panic(expected = "violates the contract")]
fn register_refuses_invalid_manifests() {
    Registry::new().register(demo("Not An Id"));
}

fn demo_engine() -> (Harness, FakeSys) {
    let fake = FakeSys::new();

    (new_engine(&fake, registry![demo("core.system"), tool_demo()], Some(License::Dev)), fake)
}

#[test]
fn an_invalid_configuration_is_refused_before_anything_is_touched() {
    let (engine, fake) = demo_engine();

    let refused =
        engine.install(Request { config: config(json!({"tool.demo": {"port": "nope"}})), ..request(&["tool.demo"]) }, None).unwrap_err();

    let failure = refused.downcast_ref::<protocol::Error>().unwrap();
    assert_eq!(failure.code, ErrorCode::InvalidConfig);
    assert!(
        !failure.fix.is_empty() && failure.remedy.as_ref().is_some_and(|remedy| remedy.code == REMEDY_INVALID_FIELDS),
        "a refusal carries its remedy: {failure:?}"
    );

    assert!(fake.lock().mutations.is_empty(), "the machine was touched: {:?}", fake.lock().mutations);
}

#[test]
fn check_names_every_problem_and_changes_nothing() {
    let (engine, fake) = demo_engine();

    let answer = engine.check(Request { config: config(json!({"tool.demo": {"port": "nope"}})), ..request(&["tool.demo"]) }, None).unwrap();

    assert!(answer.problems.len() == 1 && answer.problems[0].field == "port", "problems = {:?}", answer.problems);
    assert!(answer.problems.iter().all(|problem| !problem.message.is_empty()), "a problem without a phrase: {:?}", answer.problems);
    assert!(fake.lock().mutations.is_empty(), "check touched the machine");
}

#[test]
fn check_never_calls_a_secret_missing() {
    let (engine, _) = demo_engine();
    let asked = || Request { config: config(json!({"tool.demo": {"port": 8080}})), ..request(&["tool.demo"]) };

    let answer = engine.check(asked(), None).unwrap();
    assert!(answer.problems.is_empty(), "problems = {:?}", answer.problems);

    // The install does judge it: there the secret line is either present or not.
    let refused = engine.install(asked(), None).unwrap_err();
    assert_eq!(protocol_code(&refused), ErrorCode::InvalidConfig, "want invalid_config on a missing password");
}

#[test]
fn a_deferred_module_waits_for_the_request_that_answers_for_it() {
    let fake = FakeSys::new();
    let engine = new_engine(&fake, registry![demo("core.system"), tool_demo()], Some(License::Valid));

    let (sink, collected) = collect();
    engine.install(Request { defer: ids(&["tool.demo"]), persist: true, ..request(&["tool.demo"]) }, Some(sink)).unwrap();

    assert!(
        !events(&collected).iter().any(|event| event.module == "tool.demo" && event.step == "write-config"),
        "the configure step ran on a module put off for later"
    );
    assert!(
        fake.lock().env_value("DEMO_PASSWORD").is_empty() && !fake.lock().units.contains_key("demo"),
        "a deferred module must be put on the machine and no further"
    );
    assert_eq!(engine.deferred(), ids(&["tool.demo"]), "the engine must remember what it left unconfigured");

    fake.lock().upgrades.insert("tool-demo".into(), "2.0".into());
    let (sink, collected) = collect();
    engine.upgrade(Request::default(), Some(sink)).unwrap();

    assert!(!events(&collected).iter().any(|event| event.module == "tool.demo"), "an upgrade must leave a module nobody configured alone");
    assert_ne!(fake.lock().packages["tool-demo"], "2.0", "the deferred module was upgraded");

    // A replay from the machine names it without answering: refused before its first step.
    let refused = engine.install(Request { persist: true, ..request(&["tool.demo"]) }, None).unwrap_err();
    assert_eq!(protocol_code(&refused), ErrorCode::InvalidConfig);
    assert_eq!(engine.deferred(), ids(&["tool.demo"]), "a refused request must not change what is deferred");

    engine.install(Request { secrets: secrets("tool.demo", "password", SECRET), persist: true, ..request(&["tool.demo"]) }, None).unwrap();

    assert!(engine.deferred().is_empty(), "an answered module is deferred no more, got {:?}", engine.deferred());
    assert!(
        fake.lock().env_value("DEMO_PASSWORD") == SECRET && fake.lock().units["demo"] == UnitState::Active,
        "the answering request did not configure the module"
    );
}

#[test]
fn deferring_a_mandatory_module_is_refused() {
    let fake = FakeSys::new();
    let engine = new_engine(&fake, registry![Passing { mandatory: true, ..demo("core.system") }], Some(License::Valid));
    let deferring = || Request { defer: ids(&["core.system"]), persist: true, ..request(&["core.system"]) };

    assert_eq!(protocol_code(&engine.install(deferring(), None).unwrap_err()), ErrorCode::BadRequest);
    assert_eq!(protocol_code(&engine.check(deferring(), None).unwrap_err()), ErrorCode::BadRequest);
    assert!(!installed(&fake, "core-system"), "a refused request must not touch the machine");
}

#[test]
fn uninstall_forgets_that_a_module_was_deferred() {
    let fake = FakeSys::new();
    let engine = new_engine(
        &fake,
        registry![Passing { unit: "demo".into(), env_key: "DEMO_PASSWORD".into(), ..demo("tool.demo") }],
        Some(License::Valid),
    );

    engine.install(Request { defer: ids(&["tool.demo"]), persist: true, ..request(&["tool.demo"]) }, None).unwrap();
    engine.uninstall(&ids(&["tool.demo"]), None).unwrap();

    assert!(engine.deferred().is_empty(), "got {:?}", engine.deferred());
}

#[test]
fn adding_a_module_keeps_what_its_requirement_was_told_before() {
    let fake = FakeSys::new();
    let identity = Field {
        key: "git_name".into(),
        kind: contract::FIELD_TEXT.into(),
        label: "Nom git".into(),
        required: true,
        min_length: 2,
        ..Field::default()
    };
    let engine = new_engine(
        &fake,
        registry![
            Passing { mandatory: true, asks: vec![identity], ..demo("core.system") },
            Passing { requires: ids(&["core.system"]), unit: "demo".into(), ..demo("tool.demo") },
        ],
        Some(License::Valid),
    );

    let first = Request { config: config(json!({"core.system": {"git_name": "Ada"}})), persist: true, ..request(&["core.system"]) };
    engine.install(first, None).unwrap();

    let later = || Request { config: config(json!({"tool.demo": {"port": 9000}})), persist: true, ..request(&["tool.demo"]) };
    engine.check(later(), None).expect("weighing the addition must not ask the core's questions again");
    engine.install(later(), None).expect("adding a module must not ask the core's questions again");

    let kept = engine.config("core.system").unwrap();
    assert_eq!(kept.values["git_name"], json!("Ada"), "the core's answers were lost");
    assert_eq!(fake.lock().files["/etc/pupitre/demo/tool.demo.conf"], b"port=9000\n", "the added module did not get its own values");

    // Naming the core again replaces its configuration whole, as the contract says.
    let again = Request { config: config(json!({"core.system": {"git_name": "Grace"}})), persist: true, ..request(&["core.system"]) };
    engine.install(again, None).unwrap();

    assert_eq!(engine.config("core.system").unwrap().values["git_name"], json!("Grace"));
}

#[test]
fn a_requirement_left_for_later_stays_for_later() {
    let fake = FakeSys::new();
    let engine = new_engine(
        &fake,
        registry![
            Passing { unit: "base".into(), env_key: "BASE_PASSWORD".into(), ..demo("tool.base") },
            Passing { requires: ids(&["tool.base"]), ..demo("tool.top") },
        ],
        Some(License::Valid),
    );

    engine.install(Request { defer: ids(&["tool.base"]), persist: true, ..request(&["tool.base"]) }, None).unwrap();

    let (sink, collected) = collect();
    engine
        .install(Request { persist: true, ..request(&["tool.top"]) }, Some(sink))
        .expect("the requirement's unanswered questions must not refuse the addition");

    assert!(
        !events(&collected).iter().any(|event| event.module == "tool.base" && event.step == "write-config"),
        "a requirement left for later was configured on the way"
    );
    assert_eq!(engine.deferred(), ids(&["tool.base"]));
}

#[test]
fn the_report_is_on_disk_before_every_step_event() {
    let engine = Arc::new(new_engine(&FakeSys::new(), registry![demo("tool.demo"), demo("tool.other")], Some(License::Dev)));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let problems = Arc::new(Mutex::new(Vec::new()));

    let (reader, kept, wrong) = (engine.clone(), seen.clone(), problems.clone());
    let sink: modules::Sink = Arc::new(move |event| {
        let report = read_report(&reader);
        let mut wrong = wrong.lock().unwrap();

        if !report.finished_at.is_empty() {
            wrong.push(format!("{} {}: the report says finished while the run goes on", event.module, event.step));
        }

        let last = report.modules.last().unwrap();
        if last.id != event.module {
            wrong.push(format!("{} {}: the report ends on {}", event.module, event.step, last.id));
        }

        let step = last.steps.last().unwrap();
        if step.step != event.step || step.status != event.status {
            wrong.push(format!("{} {}: the report's last step is {} {:?}", event.module, event.step, step.step, step.status));
        }

        kept.lock().unwrap().push(format!("{} {}", event.module, event.step));
    });

    engine.install(request(&["tool.demo", "tool.other"]), Some(sink)).unwrap();

    assert!(problems.lock().unwrap().is_empty(), "{:?}", problems.lock().unwrap());
    assert!(!seen.lock().unwrap().is_empty(), "no step event");

    let report = read_report(&engine);
    assert!(!report.finished_at.is_empty() && report.modules.len() == 2, "the finished report is not whole: {report:?}");

    for module in &report.modules {
        for step in &module.steps {
            assert_ne!(step.status, StepStatus::Start, "{}: a finished report keeps an open step {}", module.id, step.step);
        }
    }
}

#[test]
fn uninstall_refuses_a_module_another_installed_one_still_requires() {
    let fake = FakeSys::new();
    let engine = new_engine(&fake, registry![demo("core.system"), tool_demo()], Some(License::Valid));

    engine.install(Request { secrets: secrets("tool.demo", "password", SECRET), persist: true, ..request(&["tool.demo"]) }, None).unwrap();

    let mutations = fake.lock().mutations.len();
    let refused = engine.uninstall(&ids(&["core.system"]), None).unwrap_err();

    let refusal = refused.downcast_ref::<protocol::Error>().unwrap();
    assert!(
        refusal.code == ErrorCode::BadRequest && refusal.message.contains("tool.demo") && refusal.fix.contains("tool.demo"),
        "uninstall of a requirement got {refusal:?}, want a refusal naming tool.demo"
    );

    assert!(fake.lock().mutations.len() == mutations && installed(&fake, "core-system"), "a refused uninstall must touch nothing");

    engine.uninstall(&ids(&["core.system", "tool.demo"]), None).expect("removing both together must pass");
}

#[test]
fn inspect_answers_while_another_process_holds_the_lock() {
    let fake = FakeSys::new();
    fake.lock().packages.insert("tool-demo".into(), "1.0".into());
    let mut engine = new_engine(&fake, registry![demo("tool.demo")], Some(License::Valid));
    let dir = tempfile::tempdir().unwrap();
    engine.lock_path = dir.path().join("install.lock").to_string_lossy().into_owned();

    let _held = sys::lock::acquire(&engine.lock_path).unwrap().unwrap();

    let refused = engine.command("tool.demo", None, |_| Ok(())).unwrap_err();
    assert_eq!(protocol_code(&refused), ErrorCode::Busy, "a command under a held lock must be told busy");

    let module = engine.registry.get("tool.demo").unwrap();
    let installed = engine.inspect("tool.demo", |ctx| Ok(module.check(ctx)?.installed)).unwrap();

    assert!(installed, "a read under a held lock must still answer");
}

fn versioned_registry() -> Registry {
    registry![demo("core.system"), Passing { requires: ids(&["core.system"]), unit: "demo".into(), versioned: true, ..demo("db.demo") }]
}

fn install_versioned(engine: &Harness) {
    let chosen = Request { config: config(json!({"db.demo": {VERSION_FIELD: OTHER_VERSION}})), persist: true, ..request(&["db.demo"]) };

    engine.install(chosen, None).unwrap();
}

#[test]
fn upgrade_and_uninstall_read_the_module_on_the_remembered_values() {
    let fake = FakeSys::new();
    let engine = new_engine(&fake, versioned_registry(), Some(License::Valid));
    install_versioned(&engine);

    let pkg = demo("db.demo").package_at(OTHER_VERSION);
    assert_ne!(pkg, demo("db.demo").package_at(DEFAULT_VERSION));
    fake.lock().upgrades.insert(pkg.clone(), "2.1".into());

    let (sink, collected) = collect();
    engine.upgrade(Request::default(), Some(sink)).unwrap();

    assert!(
        events(&collected).iter().any(|event| event.module == "db.demo"),
        "upgrade {{}} must find the module installed on its remembered version"
    );

    let result = engine.uninstall(&ids(&["db.demo"]), None).unwrap();

    assert_eq!(result.failed, Some(vec![]), "uninstall failed");
    assert!(!installed(&fake, &pkg), "uninstall must remove the package of the remembered version");
}

#[test]
fn upgrade_and_uninstall_leave_a_package_the_client_installed_alone() {
    let fake = FakeSys::new();
    let engine = new_engine(
        &fake,
        registry![demo("core.system"), Passing { requires: ids(&["core.system"]), unit: "theirs".into(), ..demo("db.theirs") }],
        Some(License::Valid),
    );

    engine.install(Request { persist: true, ..request(&["core.system"]) }, None).unwrap();
    fake.lock().packages.insert("db-theirs".into(), "8.0".into());
    fake.lock().units.insert("theirs".into(), UnitState::Active);

    let (sink, collected) = collect();
    engine.upgrade(Request::default(), Some(sink)).unwrap();

    assert!(
        !events(&collected).iter().any(|event| event.module == "db.theirs"),
        "upgrade {{}} reconfigured a package the client installed"
    );
    assert!(
        !fake.lock().files.contains_key("/etc/pupitre/demo/db.theirs.conf"),
        "upgrade wrote a configuration for a package the client installed"
    );

    let refused = engine.uninstall(&ids(&["db.theirs"]), None).unwrap_err();
    assert_eq!(protocol_code(&refused), ErrorCode::BadRequest, "uninstall of a package the client installed must be refused");
    assert!(installed(&fake, "db-theirs"), "uninstall removed a package the client installed");
}

#[derive(Default)]
struct HeldRecorder {
    configured: Mutex<Option<Value>>,
    preflighted: Mutex<Option<Value>>,
    upgraded: Mutex<Option<Value>>,
}

impl HeldRecorder {
    fn demo() -> Passing {
        Passing::new("tool.held")
    }
}

impl Module for HeldRecorder {
    fn manifest(&self) -> Manifest {
        HeldRecorder::demo().manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        HeldRecorder::demo().check(ctx)
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        HeldRecorder::demo().install(ctx)
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        *self.configured.lock().unwrap() = Some(ctx.held("port"));

        HeldRecorder::demo().configure(ctx)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        *self.upgraded.lock().unwrap() = Some(ctx.held("port"));

        HeldRecorder::demo().upgrade(ctx)
    }

    fn uninstall(&self, ctx: &Context) -> Result<()> {
        HeldRecorder::demo().uninstall(ctx)
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        HeldRecorder::demo().status(ctx)
    }

    fn preflighter(&self) -> Option<&dyn Preflighter> {
        Some(self)
    }
}

impl Preflighter for HeldRecorder {
    fn preflight(&self, ctx: &Context) -> Vec<FieldProblem> {
        *self.preflighted.lock().unwrap() = Some(ctx.held("port"));

        Vec::new()
    }
}

fn recorded(slot: &Mutex<Option<Value>>) -> String {
    slot.lock().unwrap().as_ref().map(contract::string_of).unwrap_or_default()
}

#[test]
fn configure_and_preflight_see_what_the_machine_holds() {
    let holding = Arc::new(HeldRecorder::default());
    let engine = new_engine(&FakeSys::new(), registry![demo("core.system"), holding.clone()], Some(License::Valid));

    let first = Request { config: config(json!({"tool.held": {"port": 9000}})), persist: true, ..request(&["tool.held"]) };
    engine.install(first, None).unwrap();
    assert_eq!(recorded(&holding.configured), "", "nothing is held before the first install");

    let second = || Request { config: config(json!({"tool.held": {"port": 9001}})), persist: true, ..request(&["tool.held"]) };
    engine.check(second(), None).unwrap();
    assert_eq!(recorded(&holding.preflighted), "9000", "preflight must see the held port 9000");

    engine.install(second(), None).unwrap();
    assert_eq!(recorded(&holding.configured), "9000", "configure must see the held port 9000");

    engine.upgrade(request(&["tool.held"]), None).unwrap();
    assert_eq!(recorded(&holding.upgraded), "9001", "upgrade must see the held port 9001");
}

struct DomainRecorder {
    demo: Passing,
    configured: Mutex<String>,
}

impl Module for DomainRecorder {
    fn manifest(&self) -> Manifest {
        self.demo.manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        self.demo.check(ctx)
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        self.demo.install(ctx)
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        *self.configured.lock().unwrap() = ctx.string("domain");

        self.demo.configure(ctx)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        self.demo.upgrade(ctx)
    }

    fn uninstall(&self, ctx: &Context) -> Result<()> {
        self.demo.uninstall(ctx)
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        self.demo.status(ctx)
    }
}

#[test]
fn a_module_is_configured_with_the_value_that_was_judged() {
    let domain = Field {
        key: "domain".into(),
        kind: contract::FIELD_TEXT.into(),
        label: "Domaine".into(),
        format: contract::FORMAT_DOMAIN.into(),
        required: true,
        ..Field::default()
    };
    let recorder = Arc::new(DomainRecorder { demo: Passing { asks: vec![domain], ..demo("tool.domain") }, configured: Mutex::default() });
    let engine = new_engine(&FakeSys::new(), registry![recorder.clone()], Some(License::Valid));

    let judged =
        Request { config: config(json!({"tool.domain": {"domain": "  Flyleaf.DEV\n"}})), persist: true, ..request(&["tool.domain"]) };
    let result = engine.install(judged, None).unwrap();

    assert_eq!(result.failed, Some(vec![]));
    assert_eq!(*recorder.configured.lock().unwrap(), "flyleaf.dev", "configure must read the value judged");
}

struct Shipped(Passing);

impl Module for Shipped {
    fn manifest(&self) -> Manifest {
        self.0.manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        self.0.check(ctx)
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        self.0.install(ctx)
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        self.0.configure(ctx)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        self.0.upgrade(ctx)
    }

    fn uninstall(&self, ctx: &Context) -> Result<()> {
        self.0.uninstall(ctx)
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        self.0.status(ctx)
    }

    fn refreshed_on_start(&self) -> bool {
        true
    }
}

fn configured(fake: &FakeSys, id: &str) -> bool {
    fake.lock().files.contains_key(&format!("/etc/pupitre/demo/{id}.conf"))
}

fn report_ids(reports: &[ModuleReport]) -> Vec<String> {
    reports.iter().map(|report| report.id.clone()).collect()
}

#[test]
fn refresh_configures_only_the_shipped_modules_an_upgrade_left_behind() {
    let fake = FakeSys::new();
    let engine =
        new_engine(&fake, registry![Shipped(demo("ai.behind")), Shipped(demo("ai.current")), demo("tool.demo")], Some(License::Valid));

    engine.install(Request { persist: true, ..request(&["ai.behind", "ai.current", "tool.demo"]) }, None).unwrap();
    fake.lock().files.remove("/etc/pupitre/demo/ai.behind.conf");
    fake.lock().files.remove("/etc/pupitre/demo/tool.demo.conf");

    let (sink, collected) = collect();
    let result = engine.refresh(Some(sink)).unwrap();

    assert!(
        result.failed == Some(vec![]) && configured(&fake, "ai.behind"),
        "the shipped module left behind must be configured again: {result:?}"
    );
    assert!(!configured(&fake, "tool.demo"), "refresh configured a module that ships nothing of the binary's");

    for event in events(&collected) {
        assert_eq!(event.module, "ai.behind", "refresh touched a module that was current or not shipped");
    }

    assert_eq!(report_ids(&read_report(&engine).modules), ids(&["ai.behind"]));
}

#[test]
fn refresh_on_a_current_machine_runs_nothing_and_keeps_the_last_report() {
    let fake = FakeSys::new();
    let engine = new_engine(&fake, registry![Shipped(demo("ai.current")), Shipped(demo("ai.deferred"))], Some(License::Valid));

    engine.install(Request { defer: ids(&["ai.deferred"]), persist: true, ..request(&["ai.current", "ai.deferred"]) }, None).unwrap();

    let before = std::fs::read(&engine.report_path).unwrap();

    let (sink, collected) = collect();
    engine.refresh(Some(sink)).unwrap();

    assert!(
        events(&collected).is_empty() && !configured(&fake, "ai.deferred"),
        "refresh ran on a current machine or answered for a deferred module"
    );
    assert_eq!(std::fs::read(&engine.report_path).unwrap(), before, "refresh with nothing to do replaced the last report");
}

#[test]
fn refresh_waits_for_a_licence() {
    let engine = new_engine(&FakeSys::new(), registry![Shipped(demo("ai.behind"))], Some(License::Restricted));

    assert_eq!(protocol_code(&engine.refresh(None).unwrap_err()), ErrorCode::LicenseRequired);
}
