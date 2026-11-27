use std::collections::BTreeMap;
use std::time::Duration;

use contract::{PROBLEM_OPTIONS, ServiceState, StepStatus};
use modtest::{FakeSys, Options, UnitState, new_context, secrets};
use modules::{Context, Module as _, Preflighter as _};
use serde_json::{Value, json};
use sys::env;

use super::manifest::manifest;
use super::module::{
    APP_PASSWORD_KEY, CONF_PATH, DEFAULT_APP_USER, DEFAULT_PORT, DEFAULT_VERSION, MARKER_PATH, Module, PKG, PUBLISHED, QUERY_PASSWORD_KEY,
    START_POLL, START_WAIT, TOOLS_CONFIG_PATH, UNIT, USER_READY, app_user, dump, keyring_path_of, query, render_config, repository, shell,
    url,
};
use crate::dumps;

const APP_PASSWORD: &str = "s3cret-de-test-app";

/// A quarter of the 3.83 GB the fake machine reports.
const MEMORY_SIZED_CACHE: &str = "0.96";

fn default_keyring() -> String {
    keyring_path_of(DEFAULT_VERSION)
}

fn default_list() -> String {
    format!("/etc/apt/sources.list.d/mongodb-org-{DEFAULT_VERSION}.list")
}

fn context(fake: &FakeSys) -> Context {
    context_with(fake, Value::Null)
}

fn context_with(fake: &FakeSys, values: Value) -> Context {
    new_context(
        fake,
        Options {
            manifest: manifest(),
            values: modtest::values(values),
            secrets: secrets(&[("app_password", APP_PASSWORD)]),
            ..Options::default()
        },
    )
}

fn new_fake_sys() -> FakeSys {
    let fake = FakeSys::new();

    {
        let mut state = fake.lock();
        state.files.insert("/etc/os-release".into(), b"ID=ubuntu\nVERSION_CODENAME=noble\n".to_vec());
        state.files.insert("/proc/meminfo".into(), b"MemTotal:       4015000 kB\n".to_vec());
        state.answers.insert("mongosh".into(), format!("{USER_READY}\n"));
    }

    fake
}

fn installed_sys() -> FakeSys {
    let fake = new_fake_sys();

    {
        let mut state = fake.lock();
        state.packages.insert(PKG.into(), "8.0.4".into());
        state.units.insert(UNIT.into(), UnitState::Active);
        state.files.insert(default_keyring(), b"-----BEGIN PGP PUBLIC KEY BLOCK-----\n".to_vec());
        state.files.insert(default_list(), repository(DEFAULT_VERSION, "noble").into_bytes());
        state.files.insert(CONF_PATH.into(), render_config(DEFAULT_PORT, MEMORY_SIZED_CACHE).into_bytes());
        state.files.insert(MARKER_PATH.into(), format!("{DEFAULT_APP_USER}\n").into_bytes());
        state.files.insert(env::PATH.into(), format!("{APP_PASSWORD_KEY}={APP_PASSWORD}\n").into_bytes());
    }

    fake
}

fn install(ctx: &Context) {
    Module.install(ctx).unwrap();
    Module.configure(ctx).unwrap();
}

fn statuses(ctx: &Context) -> BTreeMap<String, StepStatus> {
    ctx.events().into_iter().map(|event| (event.step, event.status)).collect()
}

fn file(fake: &FakeSys, path: &str) -> String {
    fake.lock().files.get(path).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
}

fn sent_script(fake: &FakeSys) -> String {
    fake.lock()
        .calls
        .iter()
        .rfind(|call| !call.stdin.is_empty())
        .map(|call| String::from_utf8_lossy(&call.stdin).into_owned())
        .unwrap_or_default()
}

fn jammy(fake: &FakeSys) {
    fake.lock().files.insert("/etc/os-release".into(), b"ID=ubuntu\nVERSION_CODENAME=jammy\n".to_vec());
}

#[test]
fn a_user_script_that_does_not_report_ready_is_a_refusal() {
    let fake = new_fake_sys();
    fake.lock()
        .answers
        .insert("mongosh".into(), "test> Uncaught MongoServerError[Unauthorized]: not authorized on admin to execute command\n".into());
    let ctx = context(&fake);

    let refused = Module.configure(&ctx);

    assert!(
        refused.is_err() && statuses(&ctx)["create-app-user"] == StepStatus::Fail,
        "the step must fail on a script that did not finish"
    );
    assert!(!fake.lock().files.contains_key(MARKER_PATH), "no marker may claim a user that was never created");
}

#[test]
fn the_user_is_created_once_the_engine_listens() {
    START_WAIT.set(Duration::from_secs(1));
    START_POLL.set(Duration::from_millis(10));

    let fake = new_fake_sys();
    fake.lock().fail_once("mongosh", "MongoNetworkError: connect ECONNREFUSED 127.0.0.1:27017");

    let ctx = context(&fake);
    install(&ctx);

    let shells = fake.lock().calls.iter().filter(|call| call.argv[0] == "mongosh").count();
    assert!(
        statuses(&ctx)["create-app-user"] == StepStatus::Ok && shells == 2,
        "the shell must be asked again once the door opens: {shells} shell(s)"
    );
}

#[test]
fn install_and_configure_are_idempotent() {
    let fake = installed_sys();
    let ctx = context(&fake);

    install(&ctx);

    for event in ctx.events().iter().filter(|event| event.status != StepStatus::Start) {
        assert_eq!(event.status, StepStatus::Skip, "step {}", event.step);
    }

    let state = fake.lock();
    assert!(state.mutations.is_empty(), "a replay must change nothing: {:?}", state.mutations);
    assert_eq!(state.restarts.get(UNIT).copied().unwrap_or_default(), 0, "mongod restarted on an installed machine");
}

#[test]
fn mongodb_listens_on_the_loopback_with_authorization_on() {
    let fake = new_fake_sys();

    install(&context(&fake));

    let written = file(&fake, CONF_PATH);
    for want in ["bindIp: 127.0.0.1", "port: 27017", "authorization: enabled"] {
        assert!(written.contains(want), "{want} missing from the configuration:\n{written}");
    }

    assert!(!written.contains("0.0.0.0"), "no address but the loopback may appear:\n{written}");
    assert_eq!(fake.lock().units.get(UNIT).copied(), Some(UnitState::Active), "the unit must be enabled");
}

#[test]
fn mongodb_8_comes_from_its_own_repository() {
    let fake = new_fake_sys();

    install(&context(&fake));

    let list = file(&fake, &default_list());
    assert!(list.contains("https://repo.mongodb.org/apt/ubuntu noble/mongodb-org/8.0 multiverse"), "list = {list:?}");

    let fetched = fake.lock().commands().into_iter().rfind(|call| call.starts_with("curl")).unwrap_or_default();
    assert!(
        fetched.contains(&default_keyring()) && fetched.contains("https://www.mongodb.org/static/pgp/"),
        "the repository key is fetched over https into the keyring: {fetched:?}"
    );
    assert!(fake.lock().packages.contains_key(PKG), "{PKG} must be installed");
}

#[test]
fn application_user_is_created_on_the_standard_input() {
    let fake = new_fake_sys();

    install(&context(&fake));

    let script = sent_script(&fake);
    for want in [
        r#"admin.createUser({ user: "app""#.to_string(),
        format!(r#"const password = "{APP_PASSWORD}";"#),
        r#"role: "root""#.to_string(),
        r#"admin.auth("app""#.to_string(),
    ] {
        assert!(script.contains(&want), "the mongosh script lacks {want:?}:\n{script}");
    }

    for call in fake.lock().commands() {
        assert!(!call.contains(APP_PASSWORD), "the password must not reach the argv of mongosh: {call}");
    }

    assert!(fake.lock().files.contains_key(MARKER_PATH), "a created user leaves a marker so the next install skips the step");
}

#[test]
fn no_generated_password_reaches_the_journal_or_the_events() {
    let fake = new_fake_sys();
    let ctx = context(&fake);

    install(&ctx);

    for line in ctx.output() {
        assert!(!line.contains(APP_PASSWORD), "secret in the journal: {line}");
    }

    for event in ctx.events() {
        assert!(!format!("{}{}", event.step, event.replay).contains(APP_PASSWORD), "secret in an event: {event:?}");
    }

    assert_eq!(fake.lock().env_value(APP_PASSWORD_KEY), APP_PASSWORD);
    assert!(!file(&fake, CONF_PATH).contains(APP_PASSWORD), "the configuration carries no password");
}

#[test]
fn mongodump_archives_are_imported_and_named_in_the_report() {
    let fake = installed_sys();

    {
        let mut state = fake.lock();
        state.dirs.insert(dumps::DIR.into());
        state.replies.insert("find".into(), format!("{}/dump_shop_20260101.archive.gz\0", dumps::DIR));
    }

    let ctx = context(&fake);
    install(&ctx);

    assert_eq!(statuses(&ctx)["import-shop"], StepStatus::Ok, "the report must name the imported database");

    let (restore, fed) = fake
        .lock()
        .calls
        .iter()
        .rfind(|call| call.argv[0] == "mongorestore")
        .map(|call| (call.argv.join(" "), call.stdin_path.clone()))
        .unwrap_or_default();

    assert_eq!(
        fed,
        format!("{}/dump_shop_20260101.archive.gz", dumps::DIR),
        "the archive reaches mongorestore on a standard input root opened"
    );

    for want in ["--archive".to_string(), "--gzip".to_string(), "--username=app".to_string(), format!("--config={TOOLS_CONFIG_PATH}")] {
        assert!(restore.contains(&want), "mongorestore lacks {want:?}: {restore:?}");
    }

    assert!(
        !restore.contains(APP_PASSWORD) && !restore.contains("--password"),
        "the password reaches mongorestore through its config file: {restore:?}"
    );
    assert!(!fake.lock().files.contains_key(TOOLS_CONFIG_PATH), "the config file carrying the password must not outlive the command");

    let mutations = fake.lock().mutations.join("\n");
    assert!(
        mutations.contains(&format!("write {TOOLS_CONFIG_PATH}\nremove {TOOLS_CONFIG_PATH}")),
        "the config file is written for the command and removed right after:\n{mutations}"
    );

    for line in ctx.output() {
        assert!(!line.contains(APP_PASSWORD), "the journal must not carry the password: {line}");
    }
}

#[test]
fn url_opens_the_application_user_through_ssh_forward() {
    let ctx = context(&installed_sys());

    assert_eq!(url(&ctx, "shop").unwrap(), "mongodb://app@127.0.0.1:27017/shop?authSource=admin");
    assert_eq!(url(&ctx, "").unwrap(), "mongodb://app@127.0.0.1:27017/admin?authSource=admin");
    url(&context(&new_fake_sys()), "shop").expect_err("an engine that is not installed must say so");
}

#[test]
fn shell_prompts_for_the_password_and_dump_writes_an_archive() {
    let fake = installed_sys();
    let ctx = context(&fake);

    assert_eq!(shell(&ctx, "shop").unwrap(), "mongosh mongodb://app@127.0.0.1:27017/shop?authSource=admin");

    let (path, size) = dump(&ctx, "shop").unwrap();
    assert_eq!((path.as_str(), size), (format!("{}/shop_20260904-1200.archive.gz", dumps::DIR).as_str(), "dump".len() as i64));
    assert_eq!(file(&fake, &path), "dump");
}

#[test]
fn failed_step_reports_its_replay_command() {
    let fake = new_fake_sys();
    fake.lock().fail_package(PKG, "E: Unable to locate package mongodb-org");
    let ctx = context(&fake);

    Module.install(&ctx).expect_err("expected the install to fail");

    let last = ctx.events().pop().unwrap();
    assert_eq!((last.status, last.replay.as_str()), (StepStatus::Fail, "sudo pupitred install --only=db.mongodb"));
}

#[test]
fn uninstall_leaves_the_data_alone() {
    let fake = installed_sys();

    Module.uninstall(&context(&fake)).unwrap();

    let state = fake.lock();
    assert!(!state.packages.contains_key(PKG), "the package the module installed must go");
    assert!(!state.files.contains_key(CONF_PATH), "the configuration the module wrote must go");
    assert!(state.env_value(APP_PASSWORD_KEY).is_empty(), "the key of the module must leave the env");

    for mutation in &state.mutations {
        assert!(!mutation.contains("/var/lib/mongodb"), "the client's data is never touched: {mutation}");
    }
}

#[test]
fn status_names_the_key_not_the_secret() {
    let status = Module.status(&context(&installed_sys())).unwrap();

    assert!(
        status.installed && status.state == ServiceState::Running && status.port == DEFAULT_PORT && status.unit == UNIT,
        "status = {status:?}"
    );
    assert!(status.credentials.values().all(|value| value == APP_PASSWORD_KEY), "credentials must name the key of the env");
}

#[test]
fn the_cache_follows_the_machine_until_the_client_sizes_it() {
    let fake = new_fake_sys();
    install(&context(&fake));
    assert!(file(&fake, CONF_PATH).contains(&format!("cacheSizeGB: {MEMORY_SIZED_CACHE}")), "an unsized cache follows the memory");

    let chosen = new_fake_sys();
    install(&context_with(&chosen, json!({"cache_mb": 2048})));
    assert!(
        file(&chosen, CONF_PATH).contains("cacheSizeGB: 2\n"),
        "the chosen size must reach the configuration:\n{}",
        file(&chosen, CONF_PATH)
    );

    let floored = new_fake_sys();
    install(&context_with(&floored, json!({"cache_mb": 64})));
    assert!(file(&floored, CONF_PATH).contains("cacheSizeGB: 0.25"), "WiredTiger refuses less than a quarter of a gigabyte");
}

#[test]
fn the_chosen_version_port_and_user_reach_the_server() {
    let fake = new_fake_sys();
    jammy(&fake);
    let ctx = context_with(&fake, json!({"version": "7.0", "port": 27018, "app_user": "flyleaf"}));

    install(&ctx);

    assert!(
        file(&fake, "/etc/apt/sources.list.d/mongodb-org-7.0.list").contains("mongodb-org/7.0"),
        "the chosen major must be the repository added"
    );
    assert!(file(&fake, CONF_PATH).contains("port: 27018"), "the chosen port must reach the configuration");
    assert!(sent_script(&fake).contains(r#""flyleaf""#), "the chosen user must be the one created");
    assert_eq!(url(&ctx, "shop").unwrap(), "mongodb://flyleaf@127.0.0.1:27018/shop?authSource=admin");
}

#[test]
fn a_user_name_that_is_not_an_identifier_falls_back_on_the_default() {
    let ctx = context_with(&new_fake_sys(), json!({"app_user": r#"app"); db.dropDatabase(); //"#}));

    assert_eq!(app_user(&ctx), DEFAULT_APP_USER);
}

#[test]
fn rotation_signs_in_with_the_previous_password_and_stores_last() {
    let fake = installed_sys();

    {
        let mut state = fake.lock();
        state.files.insert(env::PATH.into(), format!("{APP_PASSWORD_KEY}=former-password\n").into_bytes());
        state.fail_program("mongosh", "MongoServerError: Authentication failed.");
    }

    Module.configure(&context(&fake)).expect_err("configure must fail when the password cannot be changed");

    assert_eq!(
        fake.lock().env_value(APP_PASSWORD_KEY),
        "former-password",
        "the previous password must stay until the user holds the new one"
    );

    let script = sent_script(&fake);
    let previous = script.find(r#"admin.auth("app", "former-password")"#);
    let next = script.find(r#"changeUserPassword("app", password)"#);
    assert!(
        previous.is_some() && next.is_some() && previous < next,
        "the script must sign in with the previous password before changing it:\n{script}"
    );

    fake.lock().failures.remove("mongosh");
    let again = context(&fake);
    install(&again);

    let steps = statuses(&again);
    assert!(
        steps["create-app-user"] == StepStatus::Ok
            && steps["store-password"] == StepStatus::Ok
            && fake.lock().env_value(APP_PASSWORD_KEY) == APP_PASSWORD,
        "the replay must change the password then store it: {steps:?}"
    );
}

#[test]
fn preflight_refuses_a_version_change_while_installed() {
    let fake = installed_sys();
    jammy(&fake);

    let ctx = new_context(
        &fake,
        Options {
            manifest: manifest(),
            values: modtest::values(json!({"version": "7.0"})),
            held: modtest::values(json!({"version": DEFAULT_VERSION})),
            ..Options::default()
        },
    );

    let problems = Module.preflight(&ctx);
    assert!(
        problems.len() == 1 && problems[0].field == "version" && problems[0].message.contains("setFeatureCompatibilityVersion"),
        "problems = {problems:?}"
    );
}

#[test]
fn a_major_mongodb_does_not_publish_for_this_release_is_refused() {
    let fake = new_fake_sys();
    let chosen = || json!({"version": "7.0"});

    let problems = Module.preflight(&context_with(&fake, chosen()));
    assert!(
        problems.len() == 1
            && problems[0].field == "version"
            && problems[0].code == PROBLEM_OPTIONS
            && problems[0].expected == "8.0"
            && problems[0].message.contains("noble"),
        "problems = {problems:?}"
    );

    let ctx = context_with(&fake, chosen());
    let refused = Module.install(&ctx).expect_err("7.0 is not published for noble").to_string();
    assert!(refused.contains("8.0") && statuses(&ctx)["add-repository"] == StepStatus::Fail, "install = {refused}");
    assert!(fake.lock().mutations.is_empty(), "a refused major must leave the machine untouched");

    jammy(&fake);
    assert!(Module.preflight(&context_with(&fake, chosen())).is_empty(), "7.0 is published for jammy");
}

#[test]
fn every_offered_major_is_published_for_some_release() {
    let offered: Vec<String> =
        manifest().fields.into_iter().filter(|field| field.key == "version").flat_map(|field| field.options.unwrap_or_default()).collect();
    for major in offered {
        assert!(
            PUBLISHED.iter().any(|(served, releases)| *served == major && !releases.is_empty()),
            "{major} is offered and published for no release"
        );
    }
}

#[test]
fn a_repository_apt_cannot_read_is_taken_back_out() {
    let fake = new_fake_sys();
    fake.lock().fail_line(
        "update -qq",
        "E: The repository 'https://repo.mongodb.org/apt/ubuntu noble/mongodb-org/8.0 Release' does not have a Release file.",
    );

    Module.install(&context(&fake)).expect_err("expected the install to fail");

    for path in [default_list(), default_keyring()] {
        assert!(!fake.lock().files.contains_key(&path), "{path} must not stay where apt reads it");
    }
}

#[test]
fn uninstall_takes_back_the_packages_and_the_repository() {
    let fake = installed_sys();

    {
        let mut state = fake.lock();
        for part in [
            "mongodb-org-server",
            "mongodb-org-mongos",
            "mongodb-org-database",
            "mongodb-org-tools",
            "mongodb-mongosh",
            "mongodb-database-tools",
        ] {
            state.packages.insert(part.into(), "8.0.4".into());
        }

        state.packages.insert("mongodb-clients".into(), "1:3.6".into());
        state.answers.remove("mongosh");
    }

    Module.uninstall(&context(&fake)).unwrap();

    let state = fake.lock();
    for name in state.packages.keys() {
        assert!(
            !(name.starts_with("mongodb-org") || name == "mongodb-mongosh" || name == "mongodb-database-tools"),
            "{name} stayed behind"
        );
    }

    assert!(state.packages.contains_key("mongodb-clients"), "a package the module never installed is not its to remove");

    for path in [default_list(), default_keyring()] {
        assert!(!state.files.contains_key(&path), "{path} stayed behind");
    }
}

#[test]
fn installing_one_version_drops_the_list_of_another() {
    let fake = new_fake_sys();
    fake.lock().files.insert("/etc/apt/sources.list.d/mongodb-org-7.0.list".into(), repository("7.0", "noble").into_bytes());
    fake.lock().files.insert(keyring_path_of("7.0"), b"-----BEGIN PGP PUBLIC KEY BLOCK-----\n".to_vec());

    install(&context(&fake));

    let state = fake.lock();
    assert!(
        !state.files.contains_key("/etc/apt/sources.list.d/mongodb-org-7.0.list"),
        "the list of the previous version would take the next upgrade across a major"
    );
    assert!(state.files.contains_key(&default_list()), "the list of the chosen version must be there");
}

#[test]
fn a_dump_belongs_to_dev() {
    let fake = installed_sys();

    let (path, _) = dump(&context(&fake), "shop").unwrap();

    let state = fake.lock();
    assert_eq!(
        (state.owners[dumps::DIR].as_str(), state.owners[&path].as_str()),
        ("dev:dev", "dev:dev"),
        "~/dumps and the dump must belong to dev"
    );
}

#[test]
fn a_query_signs_in_from_the_environment_never_from_argv() {
    let fake = installed_sys();
    fake.lock().answer("mongodb://127.0.0.1:27017/shop", "[ { name: 'Ada' } ]\n");

    let result = query(&context(&fake), "shop", "db.users.find().toArray()").unwrap();
    assert!(!result.failed && result.output.contains("Ada"), "result {result:?}");

    let state = fake.lock();
    let call = state.calls.last().unwrap();
    assert!(call.user == "dev" && !call.argv.join(" ").contains(APP_PASSWORD), "user {:?}, argv {:?}", call.user, call.argv);

    let evals = &call.argv[call.argv.len() - 4..];
    let sign_in = format!(r#"db.getSiblingDB("admin").auth("app", process.env.{QUERY_PASSWORD_KEY});"#);
    assert_eq!(evals, ["--eval", sign_in.as_str(), "--eval", "db.users.find().toArray()"], "the statement keeps an --eval of its own");
    assert!(call.env.contains(&format!("{QUERY_PASSWORD_KEY}={APP_PASSWORD}")), "env: {:?}", call.env);
}
