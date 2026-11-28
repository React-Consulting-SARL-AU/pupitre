use std::sync::{Arc, Mutex};

use contract::{Login, LoginState, StepStatus};
use gocompat::json::Value;
use modtest::{FakeSys, JOINED, Options, TailscalePrefs, UnitState, new_context};
use modules::{Context, Module as _, StepError};
use serde_json::json;

use super::manifest::{ID, manifest};
use super::module::{AUTH_KEY_PATH, DEVICE, KEYRING_PATH, Module, PKG, PROGRAM, SOURCE_PATH, UNIT, repository};

const AUTH_KEY: &str = "tskey-auth-s3cret-de-test";

fn context(fake: &FakeSys, values: Value) -> Context {
    new_context(
        fake,
        Options {
            manifest: manifest(),
            values: modtest::values(values),
            secrets: modtest::secrets(&[("auth_key", AUTH_KEY)]),
            ..Options::default()
        },
    )
}

fn machine() -> FakeSys {
    let fake = FakeSys::new();
    fake.lock().files.insert("/etc/os-release".into(), b"VERSION_CODENAME=noble\n".to_vec());

    fake
}

fn joined_machine() -> FakeSys {
    let fake = machine();
    {
        let mut state = fake.lock();
        state.packages.insert(PKG.into(), "1.90.0".into());
        state.files.insert(KEYRING_PATH.into(), b"key".to_vec());
        state.files.insert(SOURCE_PATH.into(), repository("noble"));
        state.units.insert(UNIT.into(), UnitState::Active);
        state.firewall.rules = vec![format!("Anywhere on {DEVICE}")];
        state.tailnet = true;
    }

    fake
}

fn commands(fake: &FakeSys) -> Vec<String> {
    fake.lock().commands()
}

#[test]
fn first_install_adds_the_repository_joins_and_opens_the_firewall() {
    let fake = machine();
    let ctx = context(&fake, json!({"hostname": "atelier", "ssh": true}));

    let key_file: Arc<Mutex<(String, u32)>> = Arc::default();
    {
        let (seen, observed) = (key_file.clone(), fake.clone());
        fake.lock().observe = Some(Arc::new(move |cmd| {
            if cmd.argv.len() > 1 && cmd.argv[0] == PROGRAM && cmd.argv[1] == "up" {
                let state = observed.lock();
                let content = state.files.get(AUTH_KEY_PATH).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default();
                *seen.lock().unwrap() = (content, state.modes.get(AUTH_KEY_PATH).copied().unwrap_or_default());
            }
        }));
    }

    Module.install(&ctx).unwrap();

    {
        let state = fake.lock();
        let source = state.files.get(SOURCE_PATH).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default();
        assert!(
            state.files.get(KEYRING_PATH).is_some_and(|key| !key.is_empty())
                && source.contains("pkgs.tailscale.com/stable/ubuntu noble main"),
            "the vendor repository must be added, key first: {source:?}"
        );
        assert!(state.packages.get(PKG).is_some_and(|version| !version.is_empty()), "the package must be installed");
    }

    Module.configure(&ctx).unwrap();

    let joined_with = commands(&fake).into_iter().rfind(|line| line.contains("tailscale up")).unwrap_or_default();
    assert!(
        joined_with.contains(&format!("--auth-key=file:{AUTH_KEY_PATH}"))
            && joined_with.contains("--hostname=atelier")
            && joined_with.contains("--ssh"),
        "tailscale up must read the key from a file and carry the name and the ssh switch: {joined_with}"
    );
    assert!(!joined_with.contains(AUTH_KEY), "the auth key must not reach an argv ps shows: {joined_with}");

    assert!(!fake.lock().files.contains_key(AUTH_KEY_PATH), "the key file lives for the one command");
    assert_eq!(
        *key_file.lock().unwrap(),
        (format!("{AUTH_KEY}\n"), 0o600),
        "while tailscale up ran the key file must hold the key for root alone"
    );

    for line in ctx.output() {
        assert!(!line.contains(AUTH_KEY), "the auth key leaked into the journal: {line}");
    }

    let rules = fake.lock().firewall.rules.clone();
    assert!(rules.contains(&format!("Anywhere on {DEVICE}")), "the tailnet interface must be let in: {rules:?}");
    assert_eq!(fake.lock().units.get(UNIT), Some(&UnitState::Active), "tailscaled must be enabled");

    let status = Module.status(&ctx).unwrap();
    assert!(status.installed && status.configured && status.unit == UNIT, "status = {status:?}");
}

#[test]
fn changed_settings_are_set_on_the_joined_node() {
    let fake = joined_machine();
    fake.lock().prefs = TailscalePrefs { hostname: "old-name".into(), ..TailscalePrefs::default() };
    fake.lock().mutations.clear();

    Module.configure(&context(&fake, json!({"hostname": "new-name", "ssh": true}))).unwrap();

    let state = fake.lock();
    assert_eq!(state.mutations.join("\n"), "tailscale set --hostname=new-name --ssh=true", "only set must run, once");
    assert_eq!(state.prefs, TailscalePrefs { hostname: "new-name".into(), ssh: true }, "the node must carry the new settings");
}

#[test]
fn replay_mutates_nothing_once_joined() {
    let fake = joined_machine();
    fake.lock().mutations.clear();
    let ctx = context(&fake, json!({}));

    Module.install(&ctx).unwrap();
    Module.configure(&ctx).unwrap();

    let mutations = fake.lock().mutations.clone();
    assert!(mutations.is_empty(), "a replay must not touch the machine:\n  {}", mutations.join("\n  "));

    for event in ctx.events() {
        assert_eq!(event.status, StepStatus::Skip, "step {}", event.step);
    }

    assert!(!commands(&fake).iter().any(|line| line.contains("tailscale up")), "a node already on the tailnet is not joined again");
}

#[test]
fn a_key_the_tailnet_refuses_fails_the_join() {
    let fake = machine();
    fake.lock().packages.insert(PKG.into(), "1.90.0".into());
    fake.lock().refuse("tailscale up", "backend error: invalid key: unable to validate API key\n");

    let error = Module.configure(&context(&fake, json!({}))).expect_err("a refused key must fail the step");
    let step = error.downcast_ref::<StepError>();

    assert!(step.is_some_and(|step| step.replay == format!("sudo pupitred install --only={ID}")), "unexpected error: {error:?}");
}

#[test]
fn uninstall_leaves_the_tailnet_and_takes_everything_back() {
    let fake = joined_machine();

    Module.uninstall(&context(&fake, json!({}))).unwrap();

    let left = commands(&fake).iter().any(|line| line.contains("tailscale logout"));
    let state = fake.lock();
    assert!(
        left && !state.tailnet
            && state.packages.get(PKG).is_none_or(String::is_empty)
            && !state.firewall.rules.contains(&format!("Anywhere on {DEVICE}"))
            && state.units.get(UNIT) != Some(&UnitState::Active),
        "the node must leave, the package, the rule and the unit must go: {:?} {:?} {:?}",
        state.packages,
        state.firewall.rules,
        state.units
    );

    for path in [SOURCE_PATH, KEYRING_PATH] {
        assert!(!state.files.contains_key(path), "{path} must go");
    }
}

#[test]
fn login_reads_what_tailscale_status_says() {
    let cases = [
        ("on the tailnet", JOINED.to_string(), Login { state: LoginState::SignedIn, account: "jordan@example.org".into(), ..Login::default() }),
        (
            "no user in the status",
            r#"{"BackendState":"Running","Self":{"DNSName":"pupitre-srv.tail1234.ts.net."}}"#.to_string(),
            Login { state: LoginState::SignedIn, account: "pupitre-srv.tail1234.ts.net".into(), ..Login::default() },
        ),
        (
            "needs login",
            r#"{"BackendState":"NeedsLogin"}"#.to_string(),
            Login {
                state: LoginState::SignedOut,
                fix: "The machine is on no tailnet: apply this service's configuration with a valid auth key, or run sudo tailscale up in a terminal on this server and open the URL it prints.".into(),
                ..Login::default()
            },
        ),
        (
            "no answer",
            String::new(),
            Login {
                state: LoginState::Unknown,
                fix: "Tailscale did not answer its own check: read this service again in a moment, or run tailscale status in a terminal on this server.".into(),
                ..Login::default()
            },
        ),
    ];

    for (name, answer, want) in cases {
        i18n::isolated(|| {
            let fake = machine();
            fake.lock().answer("tailscale status --json", &answer);

            let module = Module;
            let account = modules::Module::account(&module).expect("Tailscale has an account to sign in to");
            assert_eq!(account.login(&context(&fake, json!({}))), Some(want), "{name}");
        });
    }
}

/// Tailscale SSH answers before sshd, bypassing AllowUsers, PermitRootLogin and fail2ban.
#[test]
fn tailscale_ssh_stays_off_unless_asked_for() {
    let field = &manifest().fields[2];
    assert!(field.key == "ssh" && field.default == Some(Value::Bool(false)), "ssh field = {field:?}");

    let fake = machine();
    let ctx = context(&fake, json!({}));

    Module.install(&ctx).unwrap();
    Module.configure(&ctx).unwrap();

    for line in commands(&fake) {
        assert!(!(line.contains("tailscale up") && line.contains("--ssh")), "tailscale up must not open Tailscale SSH by default: {line}");
    }

    assert!(!fake.lock().prefs.ssh, "the node must not run Tailscale SSH by default");
}
