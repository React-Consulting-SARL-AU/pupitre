use std::cell::RefCell;
use std::collections::BTreeMap;

use contract::{BACKUP_PROJECTS_ENV, BACKUP_PROJECTS_FULL, BACKUP_PROJECTS_NONE, PROBLEM_CONNECTION, ServiceState, StepStatus};
use gocompat::json::Value;
use modtest::{FakeSys, Options, new_context};
use modules::{Context, Module as _};
use s3::Client;
use s3::fake::{ACCESS_KEY, Fake, SECRET};
use serde_json::json;

use super::manifest::manifest;
use super::{DEFAULT_HOUR, DEFAULT_INTERVAL, DEFAULT_KEEP, ID, Module, Settings};

const ENDPOINT: &str = "https://s3.pupitre.test";

thread_local! {
    static AIMED: RefCell<Option<Client>> = const { RefCell::new(None) };
}

/// The seam Go's `reach` var is: the client keeps the settings' bucket and keys, and dials the test's fake bucket.
pub(super) fn reach(client: Client) -> Client {
    AIMED.with(|aimed| match aimed.borrow().as_ref() {
        Some(fake) => Client {
            endpoint: fake.endpoint.clone(),
            agent: fake.agent.clone(),
            now: fake.now.clone(),
            backoff: fake.backoff.clone(),
            ..client
        },
        None => client,
    })
}

fn aimed(bucket: &Fake) -> &'static str {
    AIMED.with(|aimed| *aimed.borrow_mut() = Some(bucket.client(true)));

    ENDPOINT
}

fn values(endpoint: &str) -> Value {
    json!({
        "endpoint": endpoint, "region": "auto", "bucket": "backups", "prefix": "pupitre", "path_style": true,
        "access_key_id": ACCESS_KEY, "recipient": "A10gydBSR5g4m/L8q8Msuz7sSJNSPyytp4QgelrXxEw=", "kdf_salt": "lneDgZnxLTb17pcdSfaKvA==",
    })
}

fn with_secret() -> BTreeMap<String, String> {
    modtest::secrets(&[("secret_access_key", SECRET)])
}

fn context(fake: &FakeSys, endpoint: &str, secrets: BTreeMap<String, String>) -> Context {
    new_context(fake, Options { manifest: manifest(), values: modtest::values(values(endpoint)), secrets, ..Options::default() })
}

fn plain(values: Value) -> Context {
    new_context(&FakeSys::new(), Options { manifest: manifest(), values: modtest::values(values), ..Options::default() })
}

#[test]
fn the_values_come_back_within_their_bounds() {
    let settings = Settings::read(&plain(
        json!({"interval_hours": -4, "hour": 31, "keep": 0, "prefix": "/pupitre/", "extra_paths": ["notes", "work/drafts/"]}),
    ));

    assert!(
        settings.interval_hours == DEFAULT_INTERVAL
            && settings.hour == DEFAULT_HOUR
            && settings.keep == DEFAULT_KEEP
            && settings.projects == BACKUP_PROJECTS_FULL
            && settings.prefix == "pupitre",
        "settings = {settings:?}"
    );
    assert!(
        settings.databases && settings.home && settings.path_style && settings.extra_paths.len() == 2 && !settings.configured(),
        "defaults = {settings:?}"
    );
}

#[test]
fn two_boxes_make_the_projects_mode() {
    for (carried, env_only, want) in [
        (Value::Null, Value::Null, BACKUP_PROJECTS_FULL),
        (json!(true), json!(true), BACKUP_PROJECTS_ENV),
        (json!(false), json!(true), BACKUP_PROJECTS_NONE),
    ] {
        let got = Settings::read(&plain(json!({"projects": carried, "projects_env_only": env_only}))).projects;

        assert_eq!(got, want, "projects {carried}, env only {env_only}");
    }
}

#[test]
fn the_install_proves_the_bucket_and_writes_nothing() {
    let bucket = Fake::new("backups");
    let fake = FakeSys::new();
    fake.lock().files.insert("/etc/pupitre/server.id".into(), b"srv_42\n".to_vec());
    let ctx = context(&fake, aimed(&bucket), with_secret());

    Module.install(&ctx).unwrap();
    Module.configure(&ctx).unwrap();

    assert!(
        bucket.calls("HeadBucket") == 1 && bucket.calls("PutObject") == 1 && bucket.calls("DeleteObject") == 1 && bucket.keys().is_empty(),
        "the probe must write under the server's prefix and leave nothing: {:?}",
        bucket.keys()
    );
    assert!(fake.lock().mutations.is_empty(), "the module writes nothing on the machine: {:?}", fake.lock().mutations);

    let status = Module.status(&ctx).unwrap();
    assert!(status.installed && status.configured && status.state == ServiceState::Running, "status = {status:?}");

    for line in ctx.output() {
        assert!(!line.contains(SECRET), "secret in output: {line}");
    }
}

#[test]
fn a_refusing_bucket_fails_the_step_with_its_remedy() {
    let bucket = Fake::new("backups");
    bucket.refuse("PutObject", 403, "AccessDenied");
    let ctx = context(&FakeSys::new(), aimed(&bucket), with_secret());

    assert!(Module.configure(&ctx).is_err(), "expected the step to fail");

    let last = ctx.events().pop().unwrap();
    assert!(
        last.status == StepStatus::Fail
            && last.step == "verify-bucket"
            && last.replay == format!("sudo pupitred install --only={ID}")
            && last.message.contains("AccessDenied"),
        "event = {last:?}"
    );
}

#[test]
fn the_preflight_judges_only_with_a_secret_the_server_holds() {
    let bucket = Fake::new("elsewhere");
    let endpoint = aimed(&bucket);
    let preflighter = Module.preflighter().unwrap();

    let problems = preflighter.preflight(&context(&FakeSys::new(), endpoint, BTreeMap::new()));
    assert!(problems.is_empty(), "no secret held, nothing to judge: {problems:?}");

    let problems = preflighter.preflight(&context(&FakeSys::new(), endpoint, with_secret()));
    assert!(
        problems.len() == 1 && problems[0].code == PROBLEM_CONNECTION && problems[0].module == ID,
        "an unknown bucket is the connection's problem: {problems:?}"
    );
}

#[test]
fn a_plain_http_endpoint_is_never_one_to_back_up_to() {
    let ctx = context(&FakeSys::new(), "http://s3.example.org", with_secret());

    assert!(!Settings::read(&ctx).configured(), "an http endpoint is not configured");
    assert!(Module.configure(&ctx).is_err(), "the install must refuse an http endpoint without reaching it");

    let held = |_: &str, _: &str| -> Vec<String> { vec![SECRET.to_string()] };

    for (field, value) in [("endpoint", "http://s3.example.org"), ("bucket", "Bad_Bucket"), ("region", "EU West")] {
        let mut given = values("https://s3.example.org");
        given[field] = Value::from(value);

        let problems = contract::validate_module(&manifest(), &modtest::values(given), &held);
        assert!(problems.len() == 1 && problems[0].field == field, "{field} = {value}: problems {problems:?}");
    }
}

#[test]
fn a_module_nobody_configured_is_not_installed() {
    let ctx = new_context(&FakeSys::new(), Options { manifest: manifest(), ..Options::default() });

    let status = Module.check(&ctx).unwrap();
    assert!(!status.installed, "status = {status:?}");

    Module.uninstall(&ctx).unwrap();
}
