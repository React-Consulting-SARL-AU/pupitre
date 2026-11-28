use contract::{FIELD_VERSIONS, Manifest, StepStatus};
use modtest::{FakeSys, Options, new_context};
use serde_json::json;

use super::*;
use crate::mise::{PATH, default, present};

const SAMPLE: Runtime = Runtime { tool: "node", options: &["24", "22", "20"], default: "24", prefix: "" };

fn manifest_of(runtime: Runtime) -> Manifest {
    Manifest {
        id: format!("runtime.{}", runtime.tool),
        category: "runtime".into(),
        name: runtime.tool.into(),
        summary: "test".into(),
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![runtime.field("Versions".into(), "help".into())],
        since: "0.1.0".into(),
        ..Manifest::default()
    }
}

fn context(fake: &FakeSys, runtime: Runtime, versions: Option<&[&str]>) -> Context {
    let values = versions.map(|versions| modtest::values(json!({ runtime.key(): versions }))).unwrap_or_default();

    new_context(fake, Options { manifest: manifest_of(runtime), values, ..Options::default() })
}

fn with_mise() -> FakeSys {
    let fake = FakeSys::new();
    fake.lock().files.insert(PATH.into(), b"mise\n".to_vec());

    fake
}

fn statuses(ctx: &Context) -> BTreeMap<String, StepStatus> {
    ctx.events().into_iter().map(|event| (event.step, event.status)).collect()
}

fn commands(fake: &FakeSys) -> String {
    fake.lock().commands().join("\n")
}

fn versions_of_tool(fake: &FakeSys, tool: &str) -> String {
    fake.lock().versions.get(tool).map(|held| held.join(",")).unwrap_or_default()
}

fn tool(fake: &FakeSys, tool: &str) -> String {
    fake.lock().tools.get(tool).cloned().unwrap_or_default()
}

#[test]
fn the_field_is_a_versions_field_the_contract_accepts() {
    contract::validate_value("Manifest", &manifest_of(SAMPLE)).unwrap();

    let field = SAMPLE.field("Node".into(), "help".into());
    assert!(field.key == "node_versions" && field.kind == FIELD_VERSIONS, "field = {field:?}");
}

#[test]
fn wanted_runs_newest_first_whatever_the_order_sent() {
    let fake = FakeSys::new();

    assert_eq!(SAMPLE.wanted(&context(&fake, SAMPLE, Some(&["20", "24", "24", "18"]))), ["24", "20"]);
    assert_eq!(SAMPLE.wanted(&context(&fake, SAMPLE, None)), ["24"], "nothing sent must read as the manifest's default");
}

#[test]
fn install_puts_every_major_and_makes_the_newest_the_default() {
    let fake = with_mise();
    let ctx = context(&fake, SAMPLE, Some(&["22", "24"]));

    assert_eq!(SAMPLE.install(&ctx).unwrap(), ["24", "22"]);

    for want in ["(dev) mise install -y node@24", "(dev) mise install -y node@22", "(dev) mise use -g -y node@24"] {
        assert!(commands(&fake).contains(want), "command {want:?} not run:\n{}", commands(&fake));
    }

    assert!(tool(&fake, "node") == "24" && versions_of_tool(&fake, "node") == "24,22", "tools = {:?}", fake.lock().tools);

    let steps = statuses(&ctx);
    for (step, want) in [
        ("install-node-24", StepStatus::Ok),
        ("install-node-22", StepStatus::Ok),
        ("use-node", StepStatus::Ok),
        ("prune-node", StepStatus::Skip),
    ] {
        assert_eq!(steps[step], want, "{step}");
    }

    assert_eq!(SAMPLE.held(&ctx), ["24", "22"]);
    assert_eq!(SAMPLE.describe(&ctx), "node 22 · 24");
}

#[test]
fn replay_changes_nothing() {
    let fake = with_mise();
    SAMPLE.install(&context(&fake, SAMPLE, Some(&["22", "24"]))).unwrap();

    let mutations = fake.lock().mutations.len();
    let ctx = context(&fake, SAMPLE, Some(&["22", "24"]));

    let added = SAMPLE.install(&ctx).unwrap();

    assert!(
        added.is_empty() && fake.lock().mutations.len() == mutations,
        "replay added {added:?} and wrote {:?}",
        &fake.lock().mutations[mutations..]
    );

    for (step, status) in statuses(&ctx) {
        assert_eq!(status, StepStatus::Skip, "replay: {step}");
    }
}

#[test]
fn a_major_unchecked_is_removed_and_the_default_moves() {
    let fake = with_mise();
    SAMPLE.install(&context(&fake, SAMPLE, Some(&["24", "22"]))).unwrap();

    let ctx = context(&fake, SAMPLE, Some(&["22"]));
    SAMPLE.install(&ctx).unwrap();

    assert!(
        commands(&fake).contains("(dev) mise uninstall node@24") && commands(&fake).contains("(dev) mise use -g -y node@22"),
        "commands:\n{}",
        commands(&fake)
    );
    assert!(tool(&fake, "node") == "22" && versions_of_tool(&fake, "node") == "22", "tools = {:?}", fake.lock().tools);

    let steps = statuses(&ctx);
    assert!(
        steps["prune-node"] == StepStatus::Ok && steps["use-node"] == StepStatus::Ok && steps["install-node-22"] == StepStatus::Skip,
        "steps = {steps:?}"
    );
}

#[test]
fn silent_mise_fails_the_install_step() {
    let fake = with_mise();
    fake.lock().fail_program("mise", "");

    let refused = SAMPLE.install(&context(&fake, SAMPLE, Some(&["24"]))).unwrap_err();
    assert!(refused.to_string().contains("install-node-24"), "unexpected error: {refused}");
}

#[test]
fn upgrade_follows_each_major() {
    let fake = with_mise();
    SAMPLE.install(&context(&fake, SAMPLE, Some(&["24", "22"]))).unwrap();

    fake.lock().upgrades.insert("mise:node@22".into(), "22.14.0".into());

    let ctx = context(&fake, SAMPLE, Some(&["24", "22"]));
    SAMPLE.upgrade(&ctx).unwrap();

    assert_eq!(statuses(&ctx)["upgrade-node"], StepStatus::Ok);
    assert_eq!(versions_of_tool(&fake, "node"), "24,22.14.0");

    let ctx = context(&fake, SAMPLE, Some(&["24", "22"]));
    SAMPLE.upgrade(&ctx).unwrap();

    assert_eq!(statuses(&ctx)["upgrade-node"], StepStatus::Skip, "a second upgrade with nothing new must skip");
}

#[test]
fn uninstall_drops_every_version_and_keeps_mise() {
    let fake = with_mise();
    SAMPLE.install(&context(&fake, SAMPLE, Some(&["24", "22"]))).unwrap();

    fake.lock().tools.insert("java".into(), "temurin-21".into());

    let ctx = context(&fake, SAMPLE, Some(&["24", "22"]));
    SAMPLE.uninstall(&ctx).unwrap();

    assert!(
        !fake.lock().tools.contains_key("node")
            && versions_of_tool(&fake, "node").is_empty()
            && tool(&fake, "java") == "temurin-21"
            && present(&ctx),
        "tools = {:?}, versions = {:?}",
        fake.lock().tools,
        fake.lock().versions
    );

    let ctx = context(&fake, SAMPLE, Some(&["24", "22"]));
    SAMPLE.uninstall(&ctx).unwrap();
    assert_eq!(statuses(&ctx)["remove-node"], StepStatus::Skip, "a second uninstall must skip");
}

#[test]
fn a_distribution_prefix_is_carried_and_read_back() {
    let fake = with_mise();
    fake.lock().upgrades.insert("mise:java@temurin-21".into(), "temurin-21.0.4+7.0.LTS".into());
    let ctx = context(&fake, JAVA, Some(&["21"]));

    JAVA.install(&ctx).unwrap();

    assert!(
        tool(&fake, "java") == "temurin-21" && versions_of_tool(&fake, "java") == "temurin-21.0.4+7.0.LTS",
        "tools = {:?}",
        fake.lock().tools
    );
    assert_eq!(JAVA.held(&ctx), ["21"]);
    assert!(commands(&fake).contains("(dev) mise install -y java@temurin-21"), "the distribution must prefix what mise is asked for");
}

#[test]
fn default_follows_the_global_request() {
    let fake = with_mise();
    fake.lock().upgrades.insert("mise:node@22".into(), "22.19.0".into());
    fake.lock().upgrades.insert("mise:node@24".into(), "24.8.0".into());
    let ctx = context(&fake, SAMPLE, Some(&["24", "22"]));

    SAMPLE.install(&ctx).unwrap();
    assert_eq!(default(&ctx, "node"), "24.8.0");

    SAMPLE.install(&context(&fake, SAMPLE, Some(&["22"]))).unwrap();
    assert_eq!(default(&ctx, "node"), "22.19.0", "default after the move");

    assert_eq!(default(&ctx, "deno"), "", "a tool mise does not hold has no default");
}

#[test]
fn every_runtime_is_named_once_and_found_by_tool() {
    let mut seen = Vec::new();

    for runtime in runtimes() {
        assert!(!seen.contains(&runtime.tool), "{} listed twice", runtime.tool);
        seen.push(runtime.tool);

        assert_eq!(runtime_of(runtime.tool).map(|found| found.tool), Some(runtime.tool), "{} not found by tool", runtime.tool);
        assert!(runtime.options.contains(&runtime.default), "{}: default {} is not an option", runtime.tool, runtime.default);

        for pair in runtime.options.windows(2) {
            assert!(newer_than(pair[0], pair[1]), "{}: option {} is not newer than {}", runtime.tool, pair[0], pair[1]);
        }
    }

    assert!(runtime_of("deno").is_none(), "deno is not a runtime");
}

fn newer_than(a: &str, b: &str) -> bool {
    let (left, right): (Vec<i64>, Vec<i64>) = (
        a.split('.').map(|part| part.parse().unwrap_or_default()).collect(),
        b.split('.').map(|part| part.parse().unwrap_or_default()).collect(),
    );

    match left.iter().zip(&right).find(|(l, r)| l != r) {
        Some((l, r)) => l > r,
        None => left.len() > right.len(),
    }
}

fn pinned(fake: &FakeSys, project: &str, tool: &str, major: &str) {
    let local = json!({"projects": [{
        "name": project,
        "dir": project,
        "processes": [{"id": "web", "pkgmgr": "bun", "host": "127.0.0.1", "port": 3000, "cmd": "bun run dev"}],
        "runtimes": {tool: major},
    }]});

    fake.lock().files.insert(registry::DEFAULT_LOCAL.into(), local.to_string().into_bytes());
}

fn warnings(ctx: &Context) -> String {
    ctx.output().into_iter().filter(|line| line.contains("] ! ")).collect::<Vec<_>>().join("\n")
}

#[test]
fn prune_keeps_a_major_a_project_pins() {
    let fake = with_mise();
    SAMPLE.install(&context(&fake, SAMPLE, Some(&["24", "22"]))).unwrap();

    pinned(&fake, "shop", "node", "22");

    let ctx = context(&fake, SAMPLE, Some(&["24"]));
    SAMPLE.install(&ctx).unwrap();

    assert!(
        versions_of_tool(&fake, "node") == "24,22" && !commands(&fake).contains("mise uninstall node@22"),
        "node 22 must stay for shop: versions {}",
        versions_of_tool(&fake, "node")
    );

    let warned = warnings(&ctx);
    assert!(
        statuses(&ctx)["prune-node"] == StepStatus::Ok && warned.contains("22") && warned.contains("shop"),
        "prune must warn naming the version and the project: {warned}"
    );
}

#[test]
fn prune_keeps_a_version_installed_by_hand() {
    let fake = with_mise();
    fake.lock().versions.insert("node".into(), vec!["18.20.4".into()]);
    let ctx = context(&fake, SAMPLE, Some(&["24"]));

    SAMPLE.install(&ctx).unwrap();

    assert!(
        fake.lock().versions["node"].contains(&"18.20.4".to_string()),
        "node 18 was the client's own: versions {}",
        versions_of_tool(&fake, "node")
    );
    assert!(warnings(&ctx).contains("18.20.4"), "the version kept must be named: {}", warnings(&ctx));
}

#[test]
fn upgrade_warns_about_the_replaced_patch_and_the_projects_on_it() {
    let fake = with_mise();
    SAMPLE.install(&context(&fake, SAMPLE, Some(&["24", "22"]))).unwrap();

    pinned(&fake, "shop", "node", "22");
    fake.lock().upgrades.insert("mise:node@22".into(), "22.14.0".into());

    let ctx = context(&fake, SAMPLE, Some(&["24", "22"]));
    SAMPLE.upgrade(&ctx).unwrap();

    let warned = warnings(&ctx);
    assert!(
        (warned.contains("22 ") || warned.contains("node 22")) && warned.contains("22.14.0") && warned.contains("shop"),
        "the upgrade must name the patch removed, its replacement and the projects on it: {warned}"
    );
}

#[test]
fn install_with_no_offered_major_falls_back_on_the_default() {
    let fake = with_mise();
    let ctx = context(&fake, SAMPLE, Some(&["18"]));

    SAMPLE.install(&ctx).unwrap();

    assert!(tool(&fake, "node") == "24" && warnings(&ctx).contains("18"), "tools = {:?}, warnings = {}", fake.lock().tools, warnings(&ctx));
}

#[test]
fn a_failed_listing_is_an_error_not_an_empty_machine() {
    let fake = with_mise();
    SAMPLE.install(&context(&fake, SAMPLE, Some(&["24"]))).unwrap();

    fake.lock().fail_program("mise", "mise ERROR failed to read config");
    let mutations = fake.lock().mutations.len();

    let refusals = [
        ("install", SAMPLE.install(&context(&fake, SAMPLE, Some(&["24"]))).map(drop)),
        ("upgrade", SAMPLE.upgrade(&context(&fake, SAMPLE, Some(&["24"]))).map(drop)),
        ("remove", SAMPLE.uninstall(&context(&fake, SAMPLE, Some(&["24"])))),
    ];

    for (name, refused) in refusals {
        let refused = refused.unwrap_err();
        assert!(refused.to_string().contains("failed to read config"), "{name} = {refused}, want the mise error");
    }

    assert_eq!(fake.lock().mutations.len(), mutations, "nothing may move on a machine mise cannot describe");
}
