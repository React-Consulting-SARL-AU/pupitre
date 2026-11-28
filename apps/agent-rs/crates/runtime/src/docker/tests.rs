use std::collections::BTreeMap;
use std::sync::Arc;

use contract::StepStatus;
use gocompat::json::Value;
use modtest::{FakeSys, Options, new_context};
use modules::{Context, Module as _};
use serde_json::json;
use sys::Command;

use super::manifest::manifest;
use super::module::{CONFIG_PATH, SOURCE_PATH};
use super::{ID, Module, UNIT};
use crate::shell;

const KEYRING_PATH: &str = "/etc/apt/keyrings/docker.asc";
const KEY_URL: &str = "https://download.docker.com/linux/ubuntu/gpg";

fn values() -> Value {
    json!({"compose": true})
}

fn context(fake: &FakeSys, chosen: Value) -> Context {
    fake.lock().users.insert(shell::USER.into(), "/home/dev".into());

    new_context(fake, Options { manifest: manifest(), values: modtest::values(chosen), ..Options::default() })
}

fn run(ctx: &Context) {
    Module.install(ctx).unwrap();
    Module.configure(ctx).unwrap();
}

fn statuses(ctx: &Context) -> BTreeMap<String, StepStatus> {
    ctx.events().into_iter().map(|event| (event.step, event.status)).collect()
}

fn text(fake: &FakeSys, path: &str) -> String {
    fake.lock().files.get(path).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
}

fn installed(fake: &FakeSys, pkg: &str) -> bool {
    fake.lock().packages.get(pkg).is_some_and(|version| !version.is_empty())
}

fn restarts(fake: &FakeSys) -> usize {
    fake.lock().restarts.get(UNIT).copied().unwrap_or_default()
}

fn preflight(ctx: &Context) -> Vec<contract::FieldProblem> {
    Module.preflighter().unwrap().preflight(ctx)
}

#[test]
fn install_adds_the_repository_then_the_engine() {
    let fake = FakeSys::new();
    let ctx = context(&fake, values());

    run(&ctx);

    let source = text(&fake, SOURCE_PATH);
    assert!(source.contains("https://download.docker.com/linux/ubuntu") && source.contains(KEYRING_PATH), "apt source = {source:?}");

    for pkg in ["docker-ce", "docker-compose-plugin", "docker-buildx-plugin"] {
        assert!(installed(&fake, pkg), "{pkg} not installed");
    }

    let config = text(&fake, CONFIG_PATH);
    assert!(
        config.contains(r#""max-size": "10m""#) && config.contains(r#""live-restore": true"#) && !config.contains("data-root"),
        "daemon.json = {config}"
    );

    let status = Module.status(&ctx).unwrap();
    assert!(status.installed && status.configured && status.unit == UNIT, "status = {status:?}");

    contract::validate_value("ServiceStatusResult", &status.service(&manifest())).unwrap();
}

#[test]
fn dev_joins_the_docker_group_once() {
    let fake = FakeSys::new();
    run(&context(&fake, values()));

    let groups = fake.lock().groups.get(shell::USER).cloned().unwrap_or_default();
    assert!(groups.iter().any(|joined| joined == "docker"), "dev groups = {groups:?}");

    let ctx = context(&fake, values());
    run(&ctx);

    assert_eq!(statuses(&ctx)["join-docker-group"], StepStatus::Skip, "steps = {:?}", statuses(&ctx));
}

#[test]
fn chosen_data_root_and_log_size_reach_the_daemon() {
    let fake = FakeSys::new();
    run(&context(&fake, json!({"compose": false, "data_root": "/srv/docker", "log_max_size": "50m"})));

    let config = text(&fake, CONFIG_PATH);
    assert!(config.contains(r#""data-root": "/srv/docker""#) && config.contains(r#""max-size": "50m""#), "daemon.json = {config}");
    assert!(!installed(&fake, "docker-compose-plugin"), "compose was not asked for");
}

#[test]
fn replay_on_an_installed_machine_changes_nothing() {
    let fake = FakeSys::new();
    run(&context(&fake, values()));

    let mutations = fake.lock().mutations.len();
    let ctx = context(&fake, values());
    run(&ctx);

    for (step, status) in statuses(&ctx) {
        assert_eq!(status, StepStatus::Skip, "replay: {step}");
    }

    let state = fake.lock();
    assert_eq!(state.mutations.len(), mutations, "replay wrote to the machine: {:?}", &state.mutations[mutations..]);
}

#[test]
fn failed_step_reports_its_replay_command() {
    let fake = FakeSys::new();
    fake.lock().fail_package("docker-ce", "E: Unable to locate package docker-ce");
    let ctx = context(&fake, values());

    Module.install(&ctx).unwrap_err();

    let last = ctx.events().pop().unwrap();
    assert!(last.status == StepStatus::Fail && last.replay == format!("sudo pupitred install --only={ID}"), "unexpected event: {last:?}");
}

#[test]
fn preflight_refuses_to_move_the_data_root_under_running_containers() {
    let fake = FakeSys::new();
    run(&context(&fake, values()));
    fake.lock().answer("docker ps", "3f2a9c1d\n");

    let ctx = new_context(
        &fake,
        Options {
            manifest: manifest(),
            values: modtest::values(json!({"compose": true, "data_root": "/srv/docker"})),
            held: modtest::values(json!({"compose": true, "data_root": ""})),
            ..Options::default()
        },
    );

    let problems = preflight(&ctx);
    assert!(
        problems.len() == 1 && problems[0].field == "data_root" && problems[0].message.contains("docker stop"),
        "problems = {problems:?}"
    );

    fake.lock().answer("docker ps", "\n");
    assert!(preflight(&ctx).is_empty(), "nothing runs, the root may move");
}

#[test]
fn joining_the_docker_group_warns_that_terminals_must_be_reopened() {
    let fake = FakeSys::new();
    let ctx = context(&fake, values());

    run(&ctx);

    let output = ctx.output().join("\n");
    assert!(output.contains("! dev just joined the docker group"), "no warning about the open terminals:\n{output}");
}

#[test]
fn published_ports_bind_to_loopback_on_every_bridge() {
    let fake = FakeSys::new();
    run(&context(&fake, values()));

    let config: serde_json::Value = serde_json::from_str(&text(&fake, CONFIG_PATH)).unwrap();
    assert!(
        config["ip"] == "127.0.0.1"
            && config["default-network-opts"]["bridge"]["com.docker.network.bridge.host_binding_ipv4"] == "127.0.0.1",
        "daemon.json = {config}"
    );
}

const NETWORKS_BEFORE_LOOPBACK: &str = r#"[
  {"Name": "bridge", "Driver": "bridge", "Options": {"com.docker.network.bridge.host_binding_ipv4": "0.0.0.0", "com.docker.network.bridge.name": "docker0"}},
  {"Name": "shop_default", "Driver": "bridge", "Options": {}},
  {"Name": "safe", "Driver": "bridge", "Options": {"com.docker.network.bridge.host_binding_ipv4": "127.0.0.1"}}
]"#;

const BRIDGE_BEFORE_LOOPBACK: &str = r#"[
  {"Name": "bridge", "Driver": "bridge", "Options": {"com.docker.network.bridge.host_binding_ipv4": "0.0.0.0"}}
]"#;

const NETWORKS_ON_LOOPBACK: &str = r#"[
  {"Name": "bridge", "Driver": "bridge", "Options": {"com.docker.network.bridge.host_binding_ipv4": "127.0.0.1"}}
]"#;

const CONTAINERS_BEFORE_LOOPBACK: &str = r#"[
  {"Name": "/web", "HostConfig": {"PortBindings": {"80/tcp": [{"HostIp": "", "HostPort": "8086"}]}},
   "NetworkSettings": {"Ports": {"80/tcp": [{"HostIp": "0.0.0.0", "HostPort": "8086"}, {"HostIp": "::", "HostPort": "8086"}]}}},
  {"Name": "/admin", "HostConfig": {"PortBindings": {"80/tcp": [{"HostIp": "0.0.0.0", "HostPort": "8090"}]}},
   "NetworkSettings": {"Ports": {"80/tcp": [{"HostIp": "0.0.0.0", "HostPort": "8090"}]}}},
  {"Name": "/db", "HostConfig": {"PortBindings": {"5432/tcp": [{"HostIp": "", "HostPort": "5432"}]}},
   "NetworkSettings": {"Ports": {"5432/tcp": [{"HostIp": "127.0.0.1", "HostPort": "5432"}]}}}
]"#;

const BEFORE_LOOPBACK: &str = r#"{
  "live-restore": true,
  "log-driver": "json-file",
  "log-opts": {
    "max-file": "3",
    "max-size": "10m"
  }
}
"#;

fn docker_answers(fake: &FakeSys, networks: &str, running: &str, containers: &str) {
    let mut state = fake.lock();
    state.answer("docker network ls", "n1\nn2\nn3\n");
    state.answer("docker network inspect", networks);
    state.answer("docker ps", running);
    state.answer("docker inspect", containers);
}

#[test]
fn upgrade_names_what_stays_published_everywhere_and_how_to_close_it() {
    let fake = FakeSys::new();
    run(&context(&fake, values()));
    fake.lock().files.insert(CONFIG_PATH.into(), BEFORE_LOOPBACK.as_bytes().to_vec());
    docker_answers(&fake, NETWORKS_BEFORE_LOOPBACK, "3f2a9c1d\n", CONTAINERS_BEFORE_LOOPBACK);
    let before = restarts(&fake);

    let ctx = context(&fake, values());
    Module.upgrade(&ctx).unwrap();

    let config = text(&fake, CONFIG_PATH);
    assert!(config.contains("host_binding_ipv4"), "daemon.json = {config}");
    assert_eq!(restarts(&fake), before + 1, "the daemon must restart once to read the new bind");

    let output = ctx.output().join("\n");
    for want in [
        "web (0.0.0.0:8086, [::]:8086)",
        "bridge, shop_default",
        "docker stop",
        "systemctl restart docker",
        "docker compose down",
        "docker compose up -d",
        "docker network rm",
    ] {
        assert!(output.contains(want), "the warning must say {want:?}:\n{output}");
    }

    for spared in ["admin", "8090", "safe", "5432"] {
        assert!(!output.contains(spared), "{spared} is published on purpose or on the loopback, and must not be named:\n{output}");
    }
}

#[test]
fn an_idle_daemon_still_bound_everywhere_is_restarted_onto_the_loopback() {
    let fake = FakeSys::new();
    run(&context(&fake, values()));
    docker_answers(&fake, BRIDGE_BEFORE_LOOPBACK, "", "[]");

    let inner = fake.clone();
    fake.lock().observe = Some(Arc::new(move |cmd: &Command| {
        if cmd.argv == ["systemctl", "restart", "docker"] {
            inner.lock().answer("docker network inspect", NETWORKS_ON_LOOPBACK);
        }
    }));

    let before = restarts(&fake);

    let ctx = context(&fake, values());
    run(&ctx);

    assert!(
        restarts(&fake) == before + 1 && statuses(&ctx)["check-published-ports"] == StepStatus::Ok,
        "restarts = {}, steps = {:?}",
        restarts(&fake) - before,
        statuses(&ctx)
    );

    let output = ctx.output().join("\n");
    assert!(!output.contains("docker network rm"), "nothing is left to warn about:\n{output}");

    fake.lock().observe = None;
}

#[test]
fn a_forged_repository_key_is_refused_and_not_kept() {
    let fake = FakeSys::new();
    fake.lock().signers.insert(KEY_URL.into(), vec!["1111111111111111111111111111111111111111".into()]);
    let ctx = context(&fake, values());

    let refused = Module.install(&ctx).unwrap_err();
    assert!(refused.to_string().contains("1111111111111111111111111111111111111111"), "install = {refused}, want the forged key named");

    assert!(!fake.lock().files.contains_key(KEYRING_PATH), "a refused key must not stay where apt reads it");
    assert!(!installed(&fake, "docker-ce"), "nothing is installed from a repository whose key was refused");
}
