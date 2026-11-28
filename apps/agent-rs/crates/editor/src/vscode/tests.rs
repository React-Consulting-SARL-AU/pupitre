use contract::{Login, LoginState, StepStatus};
use gocompat::json::Value;
use modtest::{DOWNLOADED, FakeSys, Options, UnitState, digest, new_context};
use modules::download::DIR;
use modules::{Context, Module as _, StepError};
use runtime::home_path;
use serde_json::json;

use super::manifest::manifest;
use super::module::{BIN_ROOT, CLI_ARCHIVE, CLI_PATH, CLI_SERVERS, HOSTNAME_PATH, POINTER_PATH, SERVER_ARCHIVE, UNIT_PATH, tunnel_name};
use super::{ID, Module, UNIT};

const COMMIT: &str = "a44adf7f53e00964ab890f9f8758a334f1fc15bc";
const NEWER_COMMIT: &str = "b55bef8064f11a75bc9a1a0a9869a445a2fd26cd";
const PRODUCT: &str = "1.136.1";
const EXTENSIONS_DIR: &str = home_path!("/.vscode-server/extensions");

/// The fake serves modtest's DOWNLOADED, so the update answer must name that body's digest.
fn update() -> String {
    format!(
        r#"{{"url":"https://vscode.download.prss.microsoft.com/stable/code.tar.gz","name":"1.136.1","version":"{COMMIT}","productVersion":"{PRODUCT}","sha256hash":"{}"}}"#,
        digest(DOWNLOADED)
    )
}

fn server_dir() -> String {
    format!("{BIN_ROOT}/{COMMIT}")
}

fn context(fake: &FakeSys, values: Value) -> Context {
    new_context(fake, Options { manifest: manifest(), values: modtest::values(values), ..Options::default() })
}

fn machine() -> FakeSys {
    let fake = FakeSys::new();
    let mut state = fake.lock();
    state.users.insert("dev".into(), "/home/dev".into());
    state.answer("update.code.visualstudio.com/api/update", &update());
    state.archives.insert(format!("{DIR}/{SERVER_ARCHIVE}"), vec!["bin/code-server".into(), "product.json".into()]);
    state.archives.insert(format!("{DIR}/{CLI_ARCHIVE}"), vec!["code".into()]);
    drop(state);

    fake
}

fn install(fake: &FakeSys, values: Value) -> Context {
    let ctx = context(fake, values);

    Module.install(&ctx).unwrap();
    Module.configure(&ctx).unwrap();

    for event in ctx.events() {
        assert_ne!(event.status, StepStatus::Fail, "step {} failed", event.step);
    }

    ctx
}

fn present(fake: &FakeSys, path: &str) -> bool {
    fake.lock().files.get(path).is_some_and(|content| !content.is_empty())
}

fn text(fake: &FakeSys, path: &str) -> String {
    fake.lock().files.get(path).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
}

fn commands(fake: &FakeSys) -> String {
    fake.lock().commands().join("\n")
}

fn skipped(ctx: &Context, step: &str) -> bool {
    ctx.events().into_iter().find(|event| event.step == step).is_some_and(|event| event.status == StepStatus::Skip)
}

#[test]
fn first_install_lays_the_cli_and_the_server_of_the_current_commit() {
    let fake = machine();

    install(&fake, json!({"extensions": ["esbenp.prettier-vscode"], "tunnel": false}));

    assert!(present(&fake, CLI_PATH), "the code CLI must land in {CLI_PATH}");
    assert!(present(&fake, &format!("{}/bin/code-server", server_dir())), "the remote server must be extracted into {}", server_dir());

    let state = fake.lock();
    assert_eq!(
        state.links.get(&format!("{CLI_SERVERS}/Stable-{COMMIT}/server")),
        Some(&server_dir()),
        "Remote SSH also looks under cli/servers, links: {:?}",
        state.links
    );
    drop(state);

    assert!(text(&fake, POINTER_PATH).contains(PRODUCT), "the installed release must be recorded: {:?}", text(&fake, POINTER_PATH));

    let state = fake.lock();
    assert!(
        state.extensions.get("esbenp.prettier-vscode").is_some_and(|version| !version.is_empty()),
        "the listed extensions must be installed: {:?}",
        state.extensions
    );
}

#[test]
fn an_empty_extension_list_installs_nothing() {
    let fake = machine();

    let ctx = install(&fake, json!({"extensions": [], "tunnel": false}));

    assert!(fake.lock().extensions.is_empty(), "no extension was asked for, {:?} were installed", fake.lock().extensions);

    for line in fake.lock().commands() {
        assert!(
            !line.contains("--install-extension") && !line.contains("--list-extensions"),
            "without extensions the server CLI is never called: {line}"
        );
    }

    assert!(skipped(&ctx, "install-extensions"), "the extension step must skip rather than run empty");
}

#[test]
fn tunnel_off_leaves_no_service() {
    let fake = machine();

    install(&fake, json!({"tunnel": false}));

    assert!(!present(&fake, UNIT_PATH), "no tunnel means no unit file: {:?}", text(&fake, UNIT_PATH));

    let state = fake.lock().units.get(UNIT).copied().unwrap_or_default();
    assert_eq!(state, UnitState::Absent, "no tunnel means no unit at all");

    for line in fake.lock().commands() {
        assert!(!line.contains("systemctl enable"), "nothing to enable without a tunnel: {line}");
    }
}

#[test]
fn tunnel_on_writes_the_service_and_asks_for_the_login() {
    let fake = machine();

    let ctx = install(&fake, json!({"tunnel": true}));

    let unit = text(&fake, UNIT_PATH);
    assert!(unit.contains("User=dev") && unit.contains(&format!("{CLI_PATH} tunnel")), "the tunnel runs as dev through the CLI:\n{unit}");

    assert_eq!(fake.lock().units.get(UNIT).copied(), Some(UnitState::Active), "the unit must be active");

    let joined = ctx.output().join("\n");
    assert!(joined.contains("tunnel user login"), "the client has to authenticate the tunnel once:\n{joined}");
}

#[test]
fn replay_mutates_nothing() {
    let fake = machine();
    let values = json!({"extensions": ["esbenp.prettier-vscode"], "tunnel": true});
    install(&fake, values.clone());

    fake.lock().mutations.clear();
    let ctx = install(&fake, values);

    let mutations = fake.lock().mutations.clone();
    assert!(mutations.is_empty(), "a replay must not touch the machine:\n  {}", mutations.join("\n  "));

    for event in ctx.events() {
        assert_eq!(event.status, StepStatus::Skip, "step {}", event.step);
    }
}

#[test]
fn a_replay_keeps_the_installed_build_and_upgrade_moves_it() {
    let fake = machine();
    install(&fake, json!({"tunnel": false}));

    let newer = update().replacen(COMMIT, NEWER_COMMIT, 1).replace(PRODUCT, "1.137.0");
    fake.lock().answer("update.code.visualstudio.com/api/update", &newer);
    fake.lock().mutations.clear();

    let ctx = install(&fake, json!({"tunnel": true}));

    let newer_server = format!("{BIN_ROOT}/{NEWER_COMMIT}/bin/code-server");
    assert!(
        !present(&fake, &newer_server) && skipped(&ctx, "install-server"),
        "a replay must not fetch a newer server: {:?}",
        fake.lock().mutations
    );
    assert!(text(&fake, POINTER_PATH).contains(PRODUCT), "the record must still name the installed build: {:?}", text(&fake, POINTER_PATH));

    Module.upgrade(&context(&fake, json!({"tunnel": true}))).unwrap();

    assert!(
        present(&fake, &newer_server) && text(&fake, POINTER_PATH).contains("1.137.0"),
        "upgrade must lay the newer server and record it: {:?}",
        text(&fake, POINTER_PATH)
    );

    let state = fake.lock();
    assert!(
        !state.files.get(&format!("{}/bin/code-server", server_dir())).is_some_and(|content| !content.is_empty())
            && !state.dirs.contains(&server_dir()),
        "the previous server stayed: {:?}",
        state.dirs
    );
    assert!(!state.links.contains_key(&format!("{CLI_SERVERS}/Stable-{COMMIT}/server")), "the previous server link stayed");
}

#[test]
fn upgrade_fetches_the_cli_only_when_its_build_moved() {
    let fake = machine();
    install(&fake, json!({"tunnel": false}));

    let marker = format!("-o {DIR}/{CLI_ARCHIVE}");
    let fetched = commands(&fake).matches(&marker).count();

    Module.upgrade(&context(&fake, json!({"tunnel": false}))).unwrap();
    assert_eq!(commands(&fake).matches(&marker).count(), fetched, "the CLI of the current build must not be fetched again");

    fake.lock().answer("update.code.visualstudio.com/api/update", &update().replacen(COMMIT, NEWER_COMMIT, 1));

    let ctx = context(&fake, json!({"tunnel": false}));
    Module.upgrade(&ctx).unwrap();

    assert!(
        commands(&fake).matches(&marker).count() == fetched + 1 && !skipped(&ctx, "upgrade-cli"),
        "a newer CLI build must be fetched once"
    );
}

#[test]
fn the_tunnel_name_is_derived_from_the_hostname() {
    for (hostname, want) in [
        ("v2202409123456789012.powersrv.de", "v2202409123456789012"),
        ("Atelier de Jordan", "atelier-de-jordan"),
        ("", "pupitre"),
        ("---", "pupitre"),
    ] {
        assert_eq!(tunnel_name(hostname), want, "tunnel_name({hostname:?})");
    }

    let fake = machine();
    fake.lock().files.insert(HOSTNAME_PATH.into(), b"v2202409123456789012.powersrv.de\n".to_vec());
    install(&fake, json!({"tunnel": true}));

    let unit = text(&fake, UNIT_PATH);
    assert!(unit.contains("--name v2202409123456789012\n"), "unit:\n{unit}");
}

#[test]
fn uninstall_keeps_what_belongs_to_the_client() {
    let fake = machine();
    install(&fake, json!({"extensions": ["esbenp.prettier-vscode"], "tunnel": true}));

    let package = format!("{EXTENSIONS_DIR}/esbenp.prettier-vscode/package.json");
    fake.lock().files.insert(package.clone(), b"{}".to_vec());

    Module.uninstall(&context(&fake, json!({"tunnel": true}))).unwrap();

    assert!(
        !present(&fake, CLI_PATH) && !present(&fake, POINTER_PATH) && !present(&fake, UNIT_PATH),
        "the CLI, the release record and the unit go with the module"
    );
    assert!(present(&fake, &package), "the extensions folder belongs to the client");
}

#[test]
fn an_unreachable_update_api_carries_its_replay_command() {
    let fake = machine();
    fake.lock().answers.clear();
    fake.lock().fail_program("curl", "curl: (6) Could not resolve host: update.code.visualstudio.com");

    let refused = Module.install(&context(&fake, json!({}))).unwrap_err();

    let step = refused.downcast_ref::<StepError>().unwrap_or_else(|| panic!("unexpected error: {refused:?}"));
    assert_eq!(step.replay, format!("sudo pupitred install --only={ID}"));
}

fn login(ctx: &Context) -> Option<Login> {
    Module.account().unwrap().login(ctx)
}

#[test]
fn login_speaks_for_the_tunnel_alone() {
    let bare = machine();
    assert_eq!(login(&context(&bare, json!({}))), None, "no tunnel, no login to report");

    let cases = [
        ("signed in", "logged in with provider github\n", false, Login { state: LoginState::SignedIn, account: "github".into(), ..Login::default() }),
        (
            "nobody",
            "not logged in\n",
            true,
            Login {
                state: LoginState::SignedOut,
                fix: "Open a terminal on this server and run code tunnel user login: the code it prints goes on the page it names.".into(),
                ..Login::default()
            },
        ),
        (
            "no answer",
            "",
            true,
            Login {
                state: LoginState::Unknown,
                fix: "VS Code did not answer its own check: read this service again in a moment, or run code tunnel user show in a terminal on this server.".into(),
                ..Login::default()
            },
        ),
    ];

    for (name, answer, refused, want) in cases {
        let fake = machine();
        fake.lock().files.insert(UNIT_PATH.into(), b"[Unit]\n".to_vec());

        if refused {
            fake.lock().refuse("tunnel user show", answer);
        } else {
            fake.lock().answer("tunnel user show", answer);
        }

        let ctx = context(&fake, json!({}));
        assert_eq!(login(&ctx), Some(want), "{name}");

        let journal = ctx.output().join("\n");
        assert!(answer.is_empty() || !journal.contains(answer.trim()), "{name}: the CLI's answer reached the journal:\n{journal}");
    }
}
