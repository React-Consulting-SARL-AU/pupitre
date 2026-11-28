use contract::StepStatus;
use modules::StepError;

use super::*;
use crate::{Failing, FakeSys, Options, UnitState, new_context, secrets};

const PASSWORD: &str = "s3cret-de-test";

fn demo() -> Passing {
    Passing { unit: "demo".into(), env_key: "DEMO_PASSWORD".into(), port: 8080, ..Passing::new("tool.demo") }
}

fn context(fake: &FakeSys, password: Option<&str>) -> Context {
    let secrets = password.map(|password| secrets(&[("password", password)])).unwrap_or_default();

    new_context(fake, Options { manifest: demo().manifest(), secrets, ..Options::default() })
}

#[test]
fn install_and_configure_are_idempotent() {
    let fake = FakeSys::new();
    {
        let mut state = fake.lock();
        state.packages.insert("tool-demo".into(), "1.0".into());
        state.files.insert("/etc/pupitre/demo/tool.demo.conf".into(), b"port=8080\n".to_vec());
        state.files.insert("/etc/pupitre/env".into(), format!("DEMO_PASSWORD={PASSWORD}\n").into_bytes());
        state.units.insert("demo".into(), UnitState::Active);
    }
    let ctx = context(&fake, Some(PASSWORD));

    demo().install(&ctx).unwrap();
    demo().configure(&ctx).unwrap();

    for event in ctx.events() {
        assert_eq!(event.status, StepStatus::Skip, "step {}", event.step);
    }

    let state = fake.lock();
    assert!(state.restarts.get("demo").is_none_or(|count| *count == 0) && state.mutations.is_empty(), "{:?}", state.mutations);
}

#[test]
fn secret_never_leaks() {
    let fake = FakeSys::new();
    fake.lock().packages.insert("tool-demo".into(), "1.0".into());
    let ctx = context(&fake, Some(PASSWORD));

    demo().configure(&ctx).unwrap();

    for line in ctx.output() {
        assert!(!line.contains(PASSWORD), "secret in output: {line}");
    }

    assert_eq!(fake.lock().env_value("DEMO_PASSWORD"), PASSWORD, "the password must be stored in /etc/pupitre/env");

    let status = demo().status(&ctx).unwrap();
    assert!(status.credentials["Mot de passe"] == "DEMO_PASSWORD" && status.state == ServiceState::Running, "{status:?}");

    contract::validate_value("ServiceStatusResult", &status.service(&demo().manifest())).unwrap();
}

#[test]
fn failed_step_reports_replay() {
    let fake = FakeSys::new();
    fake.lock().fail_package("tool-demo", "E: Unable to locate package tool-demo");
    let ctx = context(&fake, None);

    let error = demo().install(&ctx).unwrap_err();

    let events = ctx.events();
    let last = events.last().unwrap();
    assert!(
        last.status == StepStatus::Fail && last.replay == "sudo pupitred install --only=tool.demo" && last.ms != 0,
        "unexpected event: {last:?}"
    );

    let step = error.downcast_ref::<StepError>().unwrap();
    assert!(step.step == "install-package" && step.message.contains("Unable to locate package tool-demo"), "{step:?}");
}

#[test]
fn failing_module_fails_where_asked() {
    let broken = Failing { id: "db.broken".into(), fail_at: "write-config".into(), message: "disque plein".into(), ..Failing::default() };
    let ctx = new_context(&FakeSys::new(), Options { module: broken.id.clone(), ..Options::default() });

    broken.install(&ctx).expect("install must pass");

    let error = broken.configure(&ctx).unwrap_err();
    assert!(error.to_string().contains("db.broken · write-config : disque plein"), "{error}");

    let statuses: Vec<String> =
        ctx.events().iter().map(|event| format!("{}={}", event.step, gocompat::json::marshal_string(&event.status))).collect();
    assert_eq!(statuses.join(" "), r#"prepare="ok" install-package="ok" write-config="fail""#);
}
