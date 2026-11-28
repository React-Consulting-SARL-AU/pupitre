use std::collections::BTreeMap;

use contract::{ErrorCode, StepStatus};
use modtest::{FakeSys, Options, new_context, secrets};
use modules::{Context, Module as _};
use serde_json::{Value, json};

use super::manifest::manifest;
use super::module::{CONF_PATH, DEFAULT_PORT, DROP_IN, Module, PASSWORD_KEY, PKG, UNIT};
use super::query::query;

const PASSWORD: &str = "s3cret-de-test";

fn values() -> Value {
    json!({"port": DEFAULT_PORT, "persistence": true, "maxmemory_mb": 0})
}

fn context(fake: &FakeSys, chosen: Value) -> Context {
    fake.lock().replies.insert("redis-cli".into(), "PONG\n".into());

    new_context(
        fake,
        Options {
            manifest: manifest(),
            values: modtest::values(chosen),
            secrets: secrets(&[("password", PASSWORD)]),
            ..Options::default()
        },
    )
}

fn run(ctx: &Context) {
    Module.install(ctx).unwrap();
    Module.configure(ctx).unwrap();
}

fn file(fake: &FakeSys, path: &str) -> String {
    fake.lock().files.get(path).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
}

#[test]
fn configure_binds_locally_and_requires_the_password() {
    let fake = FakeSys::new();
    let ctx = context(&fake, values());

    run(&ctx);

    let config = file(&fake, DROP_IN);
    for want in
        ["bind 127.0.0.1 ::1".to_string(), "port 6379".to_string(), format!(r#"requirepass "{PASSWORD}""#), "appendonly yes".to_string()]
    {
        assert!(config.contains(&want), "configuration lacks {want:?}:\n{config}");
    }

    assert!(file(&fake, CONF_PATH).contains(&format!("include {DROP_IN}")), "redis.conf does not include ours");

    let status = Module.status(&ctx).unwrap();
    assert!(
        status.port == DEFAULT_PORT && status.credentials.get("Password").map(String::as_str) == Some(PASSWORD_KEY),
        "status = {status:?}"
    );
    contract::validate_value("ServiceStatusResult", &status.service(&manifest())).unwrap();
}

#[test]
fn chosen_port_persistence_and_memory_reach_the_configuration() {
    let fake = FakeSys::new();
    let ctx = context(&fake, json!({"port": 6380, "persistence": false, "maxmemory_mb": 512}));

    run(&ctx);

    let config = file(&fake, DROP_IN);
    for want in ["port 6380", "appendonly no", "maxmemory 512mb", "maxmemory-policy allkeys-lru"] {
        assert!(config.contains(want), "configuration lacks {want:?}:\n{config}");
    }

    assert_eq!(Module.status(&ctx).unwrap().port, 6380);
}

#[test]
fn the_chosen_policy_only_applies_under_a_cap() {
    let fake = FakeSys::new();
    run(&context(&fake, json!({"port": DEFAULT_PORT, "persistence": true, "maxmemory_mb": 256, "maxmemory_policy": "volatile-ttl"})));
    assert!(file(&fake, DROP_IN).contains("maxmemory-policy volatile-ttl"), "configuration lacks the chosen policy");

    let uncapped = FakeSys::new();
    run(&context(&uncapped, json!({"port": DEFAULT_PORT, "persistence": true, "maxmemory_mb": 0, "maxmemory_policy": "volatile-ttl"})));

    let config = file(&uncapped, DROP_IN);
    assert!(
        config.contains("maxmemory-policy noeviction") && !config.contains("maxmemory "),
        "without a cap nothing is evicted:\n{config}"
    );
}

#[test]
fn secret_never_leaves() {
    let fake = FakeSys::new();
    let ctx = context(&fake, values());

    run(&ctx);

    for line in ctx.output() {
        assert!(!line.contains(PASSWORD), "secret in output: {line}");
    }

    assert_eq!(fake.lock().env_value(PASSWORD_KEY), PASSWORD, "the password must be stored in /etc/pupitre/env");
}

fn statuses(ctx: &Context) -> BTreeMap<String, StepStatus> {
    ctx.events().into_iter().map(|event| (event.step, event.status)).collect()
}

fn restarts(fake: &FakeSys) -> usize {
    fake.lock().restarts.get(UNIT).copied().unwrap_or_default()
}

fn reconfigure(fake: &FakeSys, chosen: Value, secret: &str) -> Context {
    let ctx = new_context(
        fake,
        Options { manifest: manifest(), values: modtest::values(chosen), secrets: secrets(&[("password", secret)]), ..Options::default() },
    );
    Module.configure(&ctx).unwrap();

    ctx
}

fn config_sets(fake: &FakeSys) -> (String, Vec<String>) {
    fake.lock()
        .calls
        .iter()
        .find(|call| call.argv[0] == "redis-cli" && !call.stdin.is_empty())
        .map(|call| (String::from_utf8_lossy(&call.stdin).into_owned(), call.env.clone()))
        .unwrap_or_default()
}

#[test]
fn replay_on_an_installed_machine_changes_nothing() {
    let fake = FakeSys::new();
    run(&context(&fake, values()));
    let before = restarts(&fake);

    let ctx = context(&fake, values());
    run(&ctx);

    for (step, status) in statuses(&ctx) {
        assert_eq!(status, StepStatus::Skip, "replay: {step}");
    }

    assert_eq!(restarts(&fake), before, "redis restarted on an installed machine");
}

#[test]
fn a_new_password_is_set_on_the_running_server_without_a_restart() {
    let fake = FakeSys::new();
    run(&context(&fake, json!({"port": DEFAULT_PORT, "persistence": false, "maxmemory_mb": 256})));
    let before = restarts(&fake);

    let ctx = reconfigure(&fake, json!({"port": DEFAULT_PORT, "persistence": false, "maxmemory_mb": 512}), "n3w-secret");

    let steps = statuses(&ctx);
    assert!(
        steps["apply-config"] == StepStatus::Ok && steps["enable-service"] == StepStatus::Skip && restarts(&fake) == before,
        "the settings must be applied live: {steps:?}"
    );

    let (stdin, auth) = config_sets(&fake);
    for want in [
        r#"CONFIG SET requirepass "n3w-secret""#,
        "CONFIG SET maxmemory 512mb",
        "CONFIG SET maxmemory-policy allkeys-lru",
        r#"CONFIG SET save """#,
    ] {
        assert!(stdin.contains(want), "redis-cli must be told {want:?} on its standard input:\n{stdin}");
    }

    assert!(
        auth.contains(&format!("REDISCLI_AUTH={PASSWORD}")),
        "the old password opens the connection that sets the new one, env = {auth:?}"
    );
    assert!(
        file(&fake, DROP_IN).contains(r#"requirepass "n3w-secret""#) && fake.lock().env_value(PASSWORD_KEY) == "n3w-secret",
        "the drop-in and /etc/pupitre/env must carry the new password all the same"
    );

    for line in ctx.output() {
        assert!(!line.contains("n3w-secret") && !line.contains(PASSWORD), "secret in output: {line}");
    }
}

#[test]
fn a_new_port_still_restarts_the_server() {
    let fake = FakeSys::new();
    run(&context(&fake, values()));
    let before = restarts(&fake);

    let ctx = reconfigure(&fake, json!({"port": 6380, "persistence": true, "maxmemory_mb": 0}), PASSWORD);

    assert!(statuses(&ctx)["apply-config"] == StepStatus::Skip && restarts(&fake) == before + 1, "a new port needs the restart");
}

#[test]
fn a_refused_live_apply_falls_back_on_the_restart() {
    let fake = FakeSys::new();
    run(&context(&fake, values()));
    let before = restarts(&fake);
    fake.lock().replies.insert("redis-cli -p 6379 --no-auth-warning".into(), "OK\n(error) ERR Unsupported CONFIG parameter\n".into());

    let ctx = reconfigure(&fake, values(), "n3w-secret");

    assert!(statuses(&ctx)["apply-config"] == StepStatus::Skip && restarts(&fake) == before + 1, "the restart must follow a refusal");
}

#[test]
fn failed_step_reports_its_replay_command() {
    let fake = FakeSys::new();
    fake.lock().fail_package(PKG, "E: Unable to locate package redis-server");
    let ctx = context(&fake, values());

    Module.install(&ctx).expect_err("expected install to fail");

    let last = ctx.events().pop().unwrap();
    assert_eq!((last.status, last.replay.as_str()), (StepStatus::Fail, "sudo pupitred install --only=db.redis"));
}

#[test]
fn verify_auth_keeps_the_password_out_of_the_argv() {
    let fake = FakeSys::new();
    fake.lock().packages.insert(PKG.into(), "7.0.15".into());
    let ctx = context(&fake, Value::Null);

    Module.configure(&ctx).unwrap();

    let state = fake.lock();
    let ping = state.calls.iter().rfind(|call| call.argv[0] == "redis-cli").expect("redis-cli was never run");
    assert!(
        !ping.argv.join(" ").contains(PASSWORD) && !ping.argv.iter().any(|word| word == "-a"),
        "the password must not reach the argv ps shows: {:?}",
        ping.argv
    );
    assert!(
        ping.env.contains(&format!("REDISCLI_AUTH={PASSWORD}")),
        "redis-cli reads its password from REDISCLI_AUTH, env = {:?}",
        ping.env
    );
}

#[test]
fn the_password_is_quoted_in_the_drop_in_and_on_the_live_server() {
    let typed = r#"pass "with" space #hash \slash"#;
    let fake = FakeSys::new();
    run(&context(&fake, values()));

    reconfigure(&fake, values(), typed);

    let want = r#"requirepass "pass \"with\" space #hash \\slash""#;
    assert!(file(&fake, DROP_IN).contains(&format!("{want}\n")), "drop-in:\n{}\nwant {want}", file(&fake, DROP_IN));

    let (stdin, _) = config_sets(&fake);
    assert!(stdin.contains(r#"CONFIG SET requirepass "pass \"with\" space #hash \\slash""#), "CONFIG SET:\n{stdin}");
}

fn installed() -> FakeSys {
    let fake = FakeSys::new();
    fake.lock().packages.insert(PKG.into(), "5:7.0.15-1build2".into());

    fake
}

#[test]
fn a_query_runs_as_dev_with_the_password_in_the_environment() {
    let fake = installed();
    let ctx = context(&fake, Value::Null);
    fake.lock().answer("redis-cli", "\"Ada\"\n");

    let result = query(&ctx, "3", "GET user:1").unwrap();
    assert!(!result.failed && result.output == "\"Ada\"\n", "result {result:?}");

    let state = fake.lock();
    let call = state.calls.last().unwrap();
    assert_eq!(call.argv.join(" "), "redis-cli --no-auth-warning --no-raw -h 127.0.0.1 -p 6379 -n 3");
    assert!(call.user == "dev" && call.stdin == b"GET user:1" && call.env.contains(&format!("REDISCLI_AUTH={PASSWORD}")), "call {call:?}");
}

#[test]
fn a_query_without_a_database_reads_the_first() {
    let fake = installed();

    query(&context(&fake, Value::Null), "", "DBSIZE").unwrap();

    let line = fake.lock().calls.last().unwrap().argv.join(" ");
    assert!(!line.contains(" -n "), "argv: {line:?}");
}

#[test]
fn a_database_is_an_index_redis_holds() {
    for name in ["shop", "16", "-1", "007x"] {
        let error = query(&context(&installed(), Value::Null), name, "DBSIZE").expect_err(name);
        let refusal = error.downcast_ref::<protocol::Error>();

        assert!(refusal.is_some_and(|refusal| refusal.code == ErrorCode::BadRequest && !refusal.fix.is_empty()), "{name:?}: {error}");
    }
}

#[test]
fn an_error_reply_fails_the_query() {
    let fake = installed();
    let ctx = context(&fake, Value::Null);
    fake.lock().answer("redis-cli", "OK\n(error) WRONGTYPE Operation against a key holding the wrong kind of value\n");

    let result = query(&ctx, "", "SET k v\nLPUSH k x").unwrap();
    assert!(result.failed && result.output.contains("WRONGTYPE"), "result {result:?}");
}

#[test]
fn a_query_on_a_missing_redis_is_refused() {
    query(&context(&FakeSys::new(), Value::Null), "", "PING").expect_err("a server without Redis must refuse");
}
