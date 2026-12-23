use std::collections::BTreeMap;

use contract::{CONNECTION_CLOUDFLARE, FIELD_SECRET, FORMAT_DOMAIN, PROBLEM_PATTERN, PROBLEM_REQUIRED, StepStatus};
use gocompat::json::Value;
use modtest::{FakeSys, Options, UnitState, new_context};
use modules::{Context, Module as _};
use registry::{DEFAULT_CONF, DEFAULT_LOCAL};
use serde_json::json;
use sys::env;

use super::manifest::{ID, manifest};
use super::module::UNIT;
use super::{Module, status, sync};
use crate::cloudflared;
use crate::routes::{self, MODE_PATH};

const ACCOUNT: &str = "0123456789abcdef0123456789abcdef";
const TUNNEL: &str = "6f1d2c3b-4a5e-4f60-8a7b-9c0d1e2f3a4b";
const SECRET: &str = "s3cret-de-test";
const DOMAIN: &str = "pupitre.sh";
const LABEL: &str = "hibou-tranquille-4821";

fn projects() -> String {
    format!(
        "web|flyleaf/apps/web|-|bun|web.localhost|3000|{LABEL}|bun run dev\napi|flyleaf/apps/api|-|bun|api.localhost|3001|-|bun run api\n"
    )
}

fn context(fake: &FakeSys, secrets: &[(&str, &str)]) -> Context {
    new_context(
        fake,
        Options {
            manifest: manifest(),
            values: modtest::values(json!({"account_tag": ACCOUNT, "tunnel_id": TUNNEL, "domain": DOMAIN})),
            secrets: modtest::secrets(secrets),
            ..Options::default()
        },
    )
}

fn bare_machine() -> FakeSys {
    let fake = FakeSys::new();
    fake.lock().files.insert(DEFAULT_CONF.into(), projects().into_bytes());

    fake
}

fn run(ctx: &Context) {
    Module.install(ctx).unwrap();
    Module.configure(ctx).unwrap();
}

fn equipped() -> FakeSys {
    let fake = bare_machine();
    run(&context(&fake, &[("tunnel_secret", SECRET)]));

    fake
}

fn file(fake: &FakeSys, path: &str) -> String {
    fake.lock().files.get(path).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
}

fn commands(fake: &FakeSys) -> Vec<String> {
    fake.lock().commands()
}

fn shop_local(domain: &str) -> Vec<u8> {
    format!(
        r#"{{"projects":[{{"name":"shop","dir":"shop","processes":[{{"id":"shop","pkgmgr":"bun","host":"127.0.0.1","port":3100,"routes":[{{"label":"web","port":3100,"hostname":"shop.{domain}"}},{{"label":"api","port":3101,"hostname":"api-shop.{domain}"}},{{"label":"docs","port":3102}}],"cmd":"bunx turbo run dev"}}]}}]}}"#
    )
    .into_bytes()
}

#[test]
fn the_ingress_carries_every_route_of_a_project() {
    let fake = bare_machine();
    fake.lock().files.insert(DEFAULT_LOCAL.into(), shop_local(DOMAIN));
    let ctx = context(&fake, &[("tunnel_secret", SECRET)]);

    run(&ctx);

    let ingress = file(&fake, cloudflared::CONFIG_PATH);
    for want in [format!("hostname: shop.{DOMAIN}"), format!("hostname: api-shop.{DOMAIN}"), format!("service: http://{}", gate::ADDRESS)] {
        assert!(ingress.contains(&want), "ingress lacks {want:?}:\n{ingress}");
    }

    let gated = file(&fake, gate::ROUTES_PATH);
    for want in [r#""upstream": "127.0.0.1:3100""#, r#""upstream": "127.0.0.1:3101""#] {
        assert!(gated.contains(want), "gate routes lack {want:?}:\n{gated}");
    }

    assert!(
        !ingress.contains("127.0.0.1:3102") && !gated.contains("127.0.0.1:3102"),
        "a port without a name on the web is not exposed:\n{gated}"
    );

    let report = status(&ctx).unwrap();
    assert_eq!(report.routes.len(), 3, "report = {report:?}");
}

#[test]
fn another_domain_moves_every_name_the_projects_answer_to() {
    let fake = bare_machine();
    fake.lock().files.insert(env::PATH.into(), format!("{}=old.example\n", env::DOMAIN_KEY).into_bytes());
    fake.lock().files.insert(DEFAULT_LOCAL.into(), shop_local("old.example"));
    let ctx = context(&fake, &[("tunnel_secret", SECRET)]);

    run(&ctx);

    let local = file(&fake, DEFAULT_LOCAL);
    for want in [format!(r#""hostname": "shop.{DOMAIN}""#), format!(r#""hostname": "api-shop.{DOMAIN}""#)] {
        assert!(local.contains(&want), "registry lacks {want}:\n{local}");
    }
    assert!(!local.contains("old.example"), "a name under the old domain stayed:\n{local}");

    let ingress = file(&fake, cloudflared::CONFIG_PATH);
    assert!(
        ingress.contains(&format!("hostname: shop.{DOMAIN}")) && !ingress.contains("old.example"),
        "the ingress must carry the new names only:\n{ingress}"
    );

    assert_eq!(fake.lock().env_value(env::DOMAIN_KEY), DOMAIN);

    let moved = ctx.events().into_iter().rfind(|event| event.step == "move-routes").is_some_and(|event| event.status == StepStatus::Ok);
    assert!(moved, "the move is a step of its own, so the report says it happened");
}

#[test]
fn the_tunnel_of_the_platform_is_run_not_created() {
    let fake = equipped();

    let credentials = file(&fake, cloudflared::CREDENTIALS_PATH);
    assert!(credentials.contains(TUNNEL) && credentials.contains(ACCOUNT), "credentials = {credentials}");

    let ingress = file(&fake, cloudflared::CONFIG_PATH);
    assert!(
        ingress.contains(&format!("{LABEL}.{DOMAIN}")) && ingress.contains(&format!("service: http://{}", gate::ADDRESS)),
        "ingress = {ingress}"
    );

    let gated = file(&fake, gate::ROUTES_PATH);
    assert!(
        gated.contains(r#""upstream": "web.localhost:3000""#) && gated.contains(r#""protected": true"#),
        "the gate must know where the name goes, and that it is protected: {gated}"
    );

    assert!(!ingress.contains("api.localhost"), "a project without a subdomain has no public route");
    assert_eq!(fake.lock().env_value(env::DOMAIN_KEY), DOMAIN);
    assert_eq!(fake.lock().units.get(UNIT), Some(&UnitState::Active));
}

#[test]
fn no_step_calls_the_cloudflare_api() {
    let fake = equipped();

    for command in commands(&fake) {
        assert!(!command.contains("api.cloudflare.com"), "the module called the Cloudflare API: {command}");
    }
}

#[test]
fn install_and_configure_are_idempotent() {
    let fake = equipped();
    let before = fake.lock().restarts.get(UNIT).copied();

    let ctx = context(&fake, &[("tunnel_secret", SECRET)]);
    run(&ctx);

    // verify-tunnel runs on every pass: a tunnel Cloudflare dropped since is exactly what a replay must find.
    for event in ctx.events() {
        assert!(
            event.step == "verify-tunnel" || event.status == StepStatus::Skip,
            "step {}: want skip, got {:?}",
            event.step,
            event.status
        );
    }

    assert_eq!(fake.lock().restarts.get(UNIT).copied(), before, "cloudflared restarted on a configured machine");
}

#[test]
fn sync_follows_the_registry() {
    let fake = equipped();
    fake.lock().files.insert(
        DEFAULT_CONF.into(),
        (projects() + "docs|flyleaf/apps/docs|-|bun|docs.localhost|3002|renard-calme-1122|bun run docs\n").into_bytes(),
    );

    let report = sync(&context(&fake, &[])).unwrap();

    assert!(report.routes.len() == 2 && report.routes[1].hostname == format!("renard-calme-1122.{DOMAIN}"), "routes = {:?}", report.routes);
    assert!(file(&fake, cloudflared::CONFIG_PATH).contains(&format!("renard-calme-1122.{DOMAIN}")), "the new route must reach the ingress");
}

#[test]
fn uninstall_gives_back_the_machine_only() {
    let fake = equipped();

    Module.uninstall(&context(&fake, &[])).unwrap();

    for path in [
        cloudflared::CONFIG_PATH,
        cloudflared::CREDENTIALS_PATH,
        cloudflared::UNIT_PATH,
        cloudflared::SOURCE_PATH,
        cloudflared::KEYRING_PATH,
        MODE_PATH,
    ] {
        assert!(!fake.lock().files.contains_key(path), "{path} survived the uninstall");
    }

    assert_eq!(fake.lock().env_value(env::DOMAIN_KEY), "", "the domain must be forgotten with the module");

    for command in commands(&fake) {
        assert!(!command.contains("api.cloudflare.com"), "the uninstall must not touch the account: {command}");
    }
}

#[test]
fn uninstall_keeps_the_domain_of_the_exposure_that_holds_the_machine() {
    let fake = equipped();
    fake.lock().files.insert(MODE_PATH.into(), routes::marker("caddy"));
    fake.lock().files.insert(env::PATH.into(), format!("{}=caddy.example.org\n", env::DOMAIN_KEY).into_bytes());

    Module.uninstall(&context(&fake, &[])).unwrap();

    let domain = fake.lock().env_value(env::DOMAIN_KEY);
    assert_eq!(domain, "caddy.example.org", "the domain Caddy holds must stay, env:\n{}", file(&fake, env::PATH));
    assert_eq!(file(&fake, MODE_PATH), "caddy\n", "the marker belongs to caddy");
}

#[test]
fn a_machine_of_the_other_exposure_is_not_ours() {
    let fake = bare_machine();
    fake.lock().packages.insert(cloudflared::PKG.into(), "2026.6.1".into());

    let status = Module.status(&context(&fake, &[])).unwrap();
    assert!(!status.installed, "status = {status:?}");
}

#[test]
fn the_manifest_separates_what_is_derived_from_what_is_chosen() {
    assert_eq!(manifest().connection, CONNECTION_CLOUDFLARE);

    let mut managed = Vec::new();

    for field in manifest().fields {
        if field.managed {
            managed.push(field.key);
            continue;
        }

        if !field.required {
            assert!(field.key.starts_with("name_"), "{} is neither derived nor about the names", field.key);
            continue;
        }

        assert_eq!(field.key, "domain", "{} is neither derived nor the domain", field.key);
        assert!(
            field.format == FORMAT_DOMAIN && field.required,
            "the domain is a required domain, got format {:?} required {}",
            field.format,
            field.required
        );
    }

    assert_eq!(managed, ["account_tag", "tunnel_id", "tunnel_secret"]);
}

#[test]
fn the_missing_tunnel_secret_is_refused_by_the_contract() {
    let held = |_: &str, _: &str| Vec::new();

    for field in manifest().fields.iter().filter(|field| field.kind == FIELD_SECRET) {
        let problem = contract::validate_field(ID, field, &Value::Null, &held);
        assert!(problem.as_ref().is_some_and(|problem| problem.code == PROBLEM_REQUIRED), "{}: problem = {problem:?}", field.key);
    }
}

#[test]
fn the_secret_never_leaves() {
    let fake = bare_machine();
    let ctx = context(&fake, &[("tunnel_secret", SECRET)]);

    run(&ctx);

    for line in ctx.output() {
        assert!(!line.contains(SECRET), "secret in output: {line}");
    }
}

#[test]
fn a_start_that_never_comes_up_names_what_the_daemon_said() {
    let fake = equipped();
    fake.lock()
        .files
        .insert(DEFAULT_CONF.into(), (projects() + "shop|flyleaf/apps/shop|-|bun|shop.localhost|3002|-|bun run shop\n").into_bytes());
    for line in ["systemctl is-active cloudflared", "systemctl restart cloudflared", "systemctl enable --now cloudflared"] {
        fake.lock().fail_line(line, "Job for cloudflared.service failed because a timeout was exceeded.");
    }
    fake.lock().answer("journalctl", r#"ERR Register tunnel error from server side error="Unauthorized: Tunnel not found""#);
    let ctx = context(&fake, &[("tunnel_secret", SECRET)]);

    let error = Module.configure(&ctx).expect_err("a unit that will not come up must fail the step");
    assert!(error.to_string().contains(&i18n::t!("cloudflared.tunnel.unknown")), "the step must name the cause: {error}");

    let last = ctx.events().pop().unwrap();
    assert!(last.step == "enable-service" && last.status == StepStatus::Fail, "unexpected event: {last:?}");
}

#[test]
fn a_tunnel_cloudflare_dropped_is_refused() {
    let fake = equipped();
    fake.lock().units.insert(UNIT.into(), UnitState::Inactive);
    fake.lock().answer("journalctl", r#"ERR Register tunnel error from server side error="Unauthorized: Tunnel not found""#);

    let error = cloudflared::registered(&context(&fake, &[])).expect_err("a tunnel the account no longer holds must be refused");
    assert!(error.to_string().contains(&i18n::t!("cloudflared.tunnel.unknown")), "and say so: {error}");
}

#[test]
fn a_tunnel_that_registered_after_the_refusal_is_accepted() {
    let fake = equipped();
    fake.lock().units.insert(UNIT.into(), UnitState::Inactive);
    fake.lock().answer(
        "journalctl",
        "ERR Register tunnel error from server side error=\"Unauthorized: Tunnel not found\"\nINF Registered tunnel connection connIndex=0 location=mrs04 protocol=quic",
    );

    cloudflared::registered(&context(&fake, &[]))
        .unwrap_or_else(|error| panic!("a tunnel that registered after the refusal must be accepted: {error}"));
}

#[test]
fn a_tunnel_refused_after_it_registered_is_still_refused() {
    let fake = equipped();
    fake.lock().units.insert(UNIT.into(), UnitState::Inactive);
    fake.lock().answer(
        "journalctl",
        "INF Registered tunnel connection connIndex=0 location=mrs04 protocol=quic\nERR Register tunnel error from server side error=\"Unauthorized: Tunnel not found\"",
    );

    let error = cloudflared::registered(&context(&fake, &[])).expect_err("a tunnel refused after it registered must still be refused");
    assert!(error.to_string().contains(&i18n::t!("cloudflared.tunnel.unknown")), "{error}");
}

#[test]
fn the_unit_lets_the_tunnel_reach_an_edge_that_does_not_know_it_yet() {
    assert!(cloudflared::UNIT_FILE.contains("TimeoutStartSec=150"), "unit = {}", cloudflared::UNIT_FILE);
}

#[test]
fn a_tunnel_the_edge_took_is_accepted_whatever_it_said_first() {
    let fake = equipped();
    fake.lock().units.insert(UNIT.into(), UnitState::Active);
    fake.lock().answer(
        "journalctl",
        "INF Registered tunnel connection connIndex=0 location=mrs07 protocol=quic\nERR Register tunnel error from server side error=\"Unauthorized: Tunnel not found\" connIndex=1",
    );

    cloudflared::registered(&context(&fake, &[])).unwrap_or_else(|error| panic!("a unit systemd calls active carries the tunnel: {error}"));
}

#[test]
fn credentials_rewritten_on_a_running_daemon_restart_it() {
    let fake = equipped();
    fake.lock().files.insert(cloudflared::CREDENTIALS_PATH.into(), b"{}\n".to_vec());
    let ctx = context(&fake, &[("tunnel_secret", SECRET)]);

    Module.configure(&ctx).unwrap();

    let restarted =
        ctx.events().into_iter().find(|event| event.step == "enable-service").is_some_and(|event| event.status != StepStatus::Skip);
    assert!(restarted, "the daemon must be restarted on credentials it has not read");
}

#[test]
fn a_tunnel_that_has_not_connected_yet_only_warns() {
    let fake = equipped();
    fake.lock().units.insert(UNIT.into(), UnitState::Inactive);
    fake.lock().answer("journalctl", "INF Retrying connection in up to 16s connIndex=0");
    let ctx = context(&fake, &[("tunnel_secret", SECRET)]);

    let (serving, said) = cloudflared::serving(&ctx);
    assert!(!serving && said.contains("Retrying connection"), "serving = {serving}, said = {said:?}");

    cloudflared::registered(&ctx).unwrap_or_else(|error| panic!("only a tunnel Cloudflare dropped is refused: {error}"));
}

#[test]
fn a_tunnel_that_opened_a_connection_is_serving() {
    let fake = equipped();
    fake.lock().units.insert(UNIT.into(), UnitState::Inactive);
    fake.lock().answer("journalctl", "INF Registered tunnel connection connIndex=0 location=cdg07");

    let (serving, _) = cloudflared::serving(&context(&fake, &[("tunnel_secret", SECRET)]));
    assert!(serving, "a tunnel that registered a connection carries something");
}

#[test]
fn a_tunnel_that_serves_is_accepted() {
    let fake = equipped();

    cloudflared::registered(&context(&fake, &[])).unwrap_or_else(|error| panic!("an active unit must pass: {error}"));
}

#[test]
fn the_tunnel_and_the_account_are_refused_unless_they_are_what_cloudflare_issues() {
    let held = |_: &str, _: &str| vec![SECRET.to_string()];
    let config = |field: Option<(&str, &str)>| {
        let mut values: BTreeMap<String, Value> =
            BTreeMap::from([("account_tag".into(), json!(ACCOUNT)), ("tunnel_id".into(), json!(TUNNEL)), ("domain".into(), json!(DOMAIN))]);
        if let Some((key, value)) = field {
            values.insert(key.into(), json!(value));
        }

        values
    };

    let problems = contract::validate_module(&manifest(), &config(None), &held);
    assert!(problems.is_empty(), "what Cloudflare issues must pass: {problems:?}");

    let tampered = format!("{TUNNEL}\ncredentials-file: /etc/shadow");
    for (field, value) in [("account_tag", "acc-1234"), ("tunnel_id", tampered.as_str())] {
        let problems = contract::validate_module(&manifest(), &config(Some((field, value))), &held);
        assert!(
            problems.len() == 1 && problems[0].field == field && problems[0].code == PROBLEM_PATTERN,
            "{field} = {value:?}: problems = {problems:?}"
        );
    }
}

#[test]
fn the_exposure_marker_is_roots_alone() {
    let fake = equipped();
    assert_eq!(fake.lock().modes[MODE_PATH], 0o600);

    fake.lock().modes.insert(MODE_PATH.into(), 0o644);
    Module.configure(&context(&fake, &[("tunnel_secret", SECRET)])).unwrap();

    assert_eq!(fake.lock().modes[MODE_PATH], 0o600, "a marker left readable by an older agent must be closed on the next pass");
}

#[test]
fn affixes_reach_the_registry_without_moving_a_name_nor_restarting_the_tunnel() {
    let fake = bare_machine();
    fake.lock().files.insert(DEFAULT_LOCAL.into(), shop_local(DOMAIN));
    run(&context(&fake, &[("tunnel_secret", SECRET)]));

    let before = (file(&fake, DEFAULT_LOCAL), file(&fake, cloudflared::CONFIG_PATH), fake.lock().restarts.get(UNIT).copied());

    let mut values = modtest::values(json!({"account_tag": ACCOUNT, "tunnel_id": TUNNEL, "domain": DOMAIN}));
    values.insert("name_suffix".into(), json!("-dev"));
    let ctx = new_context(
        &fake,
        Options {
            manifest: manifest(),
            values: values.clone(),
            secrets: modtest::secrets(&[("tunnel_secret", SECRET)]),
            ..Options::default()
        },
    );
    run(&ctx);

    assert_eq!(registry::Naming::of_server(&ctx), registry::Naming::new("", "dev"));
    assert_eq!(fake.lock().env_value(env::NAME_SUFFIX_KEY), "dev", "the dash is the registry's to put");
    let after = (file(&fake, DEFAULT_LOCAL), file(&fake, cloudflared::CONFIG_PATH), fake.lock().restarts.get(UNIT).copied());
    assert_eq!(after, before);

    run(&context(&fake, &[("tunnel_secret", SECRET)]));
    assert!(registry::Naming::of_server(&ctx).is_empty(), "an emptied field is forgotten");

    fake.lock().files.insert(env::PATH.into(), format!("{}=a\n{}=b\n", env::NAME_PREFIX_KEY, env::NAME_SUFFIX_KEY).into_bytes());
    Module.uninstall(&context(&fake, &[])).unwrap();
    assert!(registry::Naming::of_server(&ctx).is_empty(), "they go with the module");
}

#[test]
fn an_affix_is_one_short_dns_label() {
    let field = manifest().fields.into_iter().find(|field| field.key == "name_suffix").unwrap();
    let refused = |value: &str| contract::validate_field(ID, &field, &json!(value), &|_, _| Vec::new()).map(|problem| problem.code);

    for fit in ["", "dev", "-dev", "by-dev"] {
        assert_eq!(refused(fit), None, "{fit:?}");
    }

    for unfit in ["p.pt", "PPT", "-", "a b"] {
        assert_eq!(refused(unfit).as_deref(), Some(PROBLEM_PATTERN), "{unfit:?}");
    }

    assert_eq!(refused(&"a".repeat(31)).as_deref(), Some(contract::PROBLEM_MAX_LENGTH));
}
