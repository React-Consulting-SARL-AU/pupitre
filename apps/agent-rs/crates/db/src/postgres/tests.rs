use std::collections::BTreeMap;

use contract::{ServiceState, StepStatus};
use modtest::{FakeSys, Options, UnitState, new_context, secrets};
use modules::{Context, Module as _, Preflighter as _};
use serde_json::{Value, json};
use sys::env;

use super::manifest::manifest;
use super::module::{
    APP_PASSWORD_KEY, DEFAULT_APP_ROLE, DEFAULT_PORT, DEFAULT_VERSION, EXTENSIONS, HBA_LINE, KEYRING_PATH, LIST_PATH, Module,
    REMOTE_PASSWORD_KEY, UNIT, app_role, dump, query, quote, render_config, repository, shell, url,
};
use crate::dumps;

const APP_PASSWORD: &str = "s3cret-de-test-app";
const REMOTE_PASSWORD: &str = "s3cret-de-test-remote";

fn default_pkg() -> String {
    format!("postgresql-{DEFAULT_VERSION}")
}

fn default_conf() -> String {
    format!("/etc/postgresql/{DEFAULT_VERSION}/main/conf.d/99-pupitre.conf")
}

fn default_hba() -> String {
    format!("/etc/postgresql/{DEFAULT_VERSION}/main/pg_hba.conf")
}

fn context(fake: &FakeSys) -> Context {
    new_context(
        fake,
        Options {
            manifest: manifest(),
            secrets: secrets(&[("app_password", APP_PASSWORD), ("remote_password", REMOTE_PASSWORD)]),
            ..Options::default()
        },
    )
}

fn new_fake_sys() -> FakeSys {
    let fake = FakeSys::new();

    {
        let mut state = fake.lock();
        state.files.insert("/proc/meminfo".into(), b"MemTotal:       4015000 kB\n".to_vec());
        state.files.insert("/etc/os-release".into(), b"ID=ubuntu\nVERSION_CODENAME=noble\n".to_vec());
        state.answer("FROM pg_roles", "2\n");
        state.answer("FROM pg_extension", "3\n");
        state.answer("FROM pg_database", "1\n");
    }

    fake
}

fn installed_sys() -> FakeSys {
    let fake = new_fake_sys();

    {
        let mut state = fake.lock();
        state.packages.insert(default_pkg(), "17.2-1.pgdg24.04+1".into());
        state.units.insert(UNIT.into(), UnitState::Active);
        state.files.insert(KEYRING_PATH.into(), b"-----BEGIN PGP PUBLIC KEY BLOCK-----\n".to_vec());
        state.files.insert(LIST_PATH.into(), repository("noble").into_bytes());
        state.files.insert(default_conf(), render_config(DEFAULT_PORT, "980MB").into_bytes());
        state.files.insert(
            default_hba(),
            format!("local   all             postgres                                peer\n{HBA_LINE}\n").into_bytes(),
        );
        state
            .files
            .insert(env::PATH.into(), format!("{APP_PASSWORD_KEY}={APP_PASSWORD}\n{REMOTE_PASSWORD_KEY}={REMOTE_PASSWORD}\n").into_bytes());
    }

    fake
}

fn install(ctx: &Context) {
    Module.install(ctx).unwrap();
    Module.configure(ctx).unwrap();
}

fn file(fake: &FakeSys, path: &str) -> String {
    fake.lock().files.get(path).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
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
    assert_eq!(state.restarts.get(UNIT).copied().unwrap_or_default(), 0, "postgres restarted on an installed machine");
}

#[test]
fn postgres_listens_on_the_loopback_only() {
    let fake = new_fake_sys();
    fake.lock().files.insert(default_hba(), b"local   all             postgres                                peer\n".to_vec());
    let ctx = context(&fake);

    install(&ctx);

    let written = file(&fake, &default_conf());
    assert!(written.contains("listen_addresses = '127.0.0.1'"), "the configuration must bind the loopback:\n{written}");
    assert!(!written.contains("0.0.0.0") && !written.contains("'*'"), "no address but the loopback may appear:\n{written}");
    assert!(written.contains("shared_buffers = 980MB"), "shared_buffers follows the memory:\n{written}");

    let hba = file(&fake, &default_hba());
    assert!(
        hba.contains("host    all             all             127.0.0.1/32            scram-sha-256"),
        "pg_hba must let the loopback in:\n{hba}"
    );
}

#[test]
fn postgres_17_comes_from_its_own_repository() {
    let fake = new_fake_sys();
    let ctx = context(&fake);

    install(&ctx);

    assert_eq!(file(&fake, LIST_PATH), repository("noble"));

    let commands = fake.lock().commands();
    let fetched = commands.iter().rfind(|call| call.starts_with("curl")).cloned().unwrap_or_default();
    assert!(
        fetched.contains(KEYRING_PATH) && fetched.contains("https://www.postgresql.org/media/keys/"),
        "the repository key is fetched over https into the keyring: {fetched:?}"
    );
    assert!(fake.lock().packages.contains_key(&default_pkg()), "{} must be installed", default_pkg());
}

#[test]
fn no_generated_password_reaches_the_journal_or_the_events() {
    let fake = new_fake_sys();
    let ctx = context(&fake);

    install(&ctx);

    for line in ctx.output() {
        assert!(!line.contains(APP_PASSWORD) && !line.contains(REMOTE_PASSWORD), "secret in the journal: {line}");
    }

    for event in ctx.events() {
        let seen = format!("{}{}", event.step, event.replay);
        assert!(!seen.contains(APP_PASSWORD) && !seen.contains(REMOTE_PASSWORD), "secret in an event: {event:?}");
    }

    for call in fake.lock().commands() {
        assert!(!call.contains(APP_PASSWORD) && !call.contains(REMOTE_PASSWORD), "a password must never reach an argv: {call}");
    }

    let state = fake.lock();
    assert_eq!(
        (state.env_value(APP_PASSWORD_KEY), state.env_value(REMOTE_PASSWORD_KEY)),
        (APP_PASSWORD.to_string(), REMOTE_PASSWORD.to_string())
    );
    drop(state);

    assert!(!file(&fake, &default_conf()).contains(APP_PASSWORD), "the configuration carries no password");
}

fn context_with(fake: &FakeSys, values: Value) -> Context {
    new_context(
        fake,
        Options {
            manifest: manifest(),
            values: modtest::values(values),
            secrets: secrets(&[("app_password", APP_PASSWORD), ("remote_password", REMOTE_PASSWORD)]),
            ..Options::default()
        },
    )
}

fn statuses(ctx: &Context) -> BTreeMap<String, StepStatus> {
    ctx.events().into_iter().map(|event| (event.step, event.status)).collect()
}

fn stdin(fake: &FakeSys) -> String {
    fake.lock().calls.iter().map(|call| String::from_utf8_lossy(&call.stdin).into_owned()).collect()
}

fn commands(fake: &FakeSys) -> String {
    fake.lock().commands().join("\n")
}

#[test]
fn roles_are_created_for_the_app_and_for_the_laptop() {
    let fake = new_fake_sys();
    fake.lock().answer("FROM pg_roles", "0\n");
    let ctx = context(&fake);

    install(&ctx);

    let sql = stdin(&fake);

    for want in [
        r#"CREATE ROLE "app" LOGIN CREATEDB"#.to_string(),
        r#"CREATE ROLE "dev" LOGIN CREATEDB"#.to_string(),
        format!(r#"ALTER ROLE "app" WITH LOGIN CREATEDB PASSWORD '{APP_PASSWORD}'"#),
        format!(r#"ALTER ROLE "dev" WITH LOGIN CREATEDB PASSWORD '{REMOTE_PASSWORD}'"#),
    ] {
        assert!(sql.contains(&want), "the roles SQL lacks {want:?}:\n{sql}");
    }

    assert!(!sql.contains("SUPERUSER"), "neither role is a superuser:\n{sql}");

    for call in fake.lock().calls.iter().filter(|call| !call.stdin.is_empty()) {
        assert_eq!(call.user, "postgres", "psql speaks as postgres on the socket");
    }
}

#[test]
fn quotes_in_a_password_are_escaped_for_postgres() {
    assert_eq!(quote("a'b\\c"), "a''b\\c");
}

#[test]
fn common_extensions_are_installed_once() {
    let fake = new_fake_sys();
    fake.lock().answer("FROM pg_extension", "0\n");
    let ctx = context(&fake);

    install(&ctx);

    let joined = commands(&fake);
    for extension in EXTENSIONS {
        assert!(
            joined.contains(&format!(r#"CREATE EXTENSION IF NOT EXISTS "{extension}""#)),
            "{extension} must be created in template1:\n{joined}"
        );
    }

    assert_eq!(statuses(&ctx)["install-extensions"], StepStatus::Ok);

    let ready = context(&new_fake_sys());
    install(&ready);
    assert_eq!(statuses(&ready)["install-extensions"], StepStatus::Skip, "extensions already there are not created again");
}

#[test]
fn dumps_left_before_the_install_are_imported_and_named_in_the_report() {
    let fake = new_fake_sys();

    {
        let mut state = fake.lock();
        state.dirs.insert(dumps::DIR.into());
        state.answer("FROM pg_database", "\n");
        state.replies.insert("find".into(), format!("{0}/fulldump_shop_20260101.sql\0{0}/intranet.dump\0", dumps::DIR));
    }

    let ctx = context(&fake);

    install(&ctx);

    let steps = statuses(&ctx);
    assert_eq!(
        (steps["import-shop"], steps["import-intranet"]),
        (StepStatus::Ok, StepStatus::Ok),
        "the report must name each imported database"
    );

    let joined = commands(&fake);
    for want in [
        "createdb --owner=app shop".to_string(),
        format!("(postgres) psql -v ON_ERROR_STOP=1 --dbname=shop < {}/fulldump_shop_20260101.sql", dumps::DIR),
        format!("(postgres) pg_restore --no-owner --dbname=intranet < {}/intranet.dump", dumps::DIR),
    ] {
        assert!(joined.contains(&want), "{want:?} missing from:\n{joined}");
    }

    assert!(
        !joined.contains("--file=") && !joined.contains(&format!("--dbname=intranet {}", dumps::DIR)),
        "a dump path must never reach the argv of the postgres account:\n{joined}"
    );
}

#[test]
fn url_opens_the_remote_role_through_ssh_forward() {
    let ctx = context(&installed_sys());

    assert_eq!(url(&ctx, "shop").unwrap(), "postgresql://dev@127.0.0.1:5432/shop");
    assert_eq!(url(&ctx, "").unwrap(), "postgresql://dev@127.0.0.1:5432/postgres");
    url(&context(&new_fake_sys()), "shop").expect_err("an engine that is not installed must say so");
}

#[test]
fn shell_and_dump_stay_on_the_socket_account() {
    let fake = installed_sys();
    let ctx = context(&fake);

    assert_eq!(shell(&ctx, "shop").unwrap(), "sudo -u postgres psql shop");

    let (path, size) = dump(&ctx, "shop").unwrap();
    assert_eq!((path.as_str(), size), (format!("{}/shop_20260904-1200.dump", dumps::DIR).as_str(), "dump".len() as i64));
    assert_eq!(file(&fake, &path), "dump");

    let dumped = fake.lock().calls.iter().rfind(|call| call.argv[0] == "pg_dump").map(|call| call.argv.join(" ")).unwrap_or_default();
    for want in ["--format=custom", "--username=app", "--host=127.0.0.1", "shop"] {
        assert!(dumped.contains(want), "pg_dump lacks {want:?}: {dumped:?}");
    }

    assert!(!dumped.contains("--file"), "pg_dump prints the dump, root writes it where no link of dev's leads: {dumped:?}");
    assert!(!dumped.contains(APP_PASSWORD), "the password of a dump goes through the environment, never through an argv");
}

#[test]
fn failed_step_reports_its_replay_command() {
    let fake = new_fake_sys();
    fake.lock().fail_package(&default_pkg(), "E: Unable to locate package postgresql-17");
    let ctx = context(&fake);

    Module.install(&ctx).expect_err("expected the install to fail");

    let last = ctx.events().pop().unwrap();
    assert_eq!((last.status, last.replay.as_str()), (StepStatus::Fail, "sudo pupitred install --only=db.postgres"));
}

#[test]
fn uninstall_leaves_the_data_alone() {
    let fake = installed_sys();

    Module.uninstall(&context(&fake)).unwrap();

    let state = fake.lock();
    assert!(!state.packages.contains_key(&default_pkg()), "the package the module installed must go");
    assert!(!state.files.contains_key(&default_conf()), "the configuration the module wrote must go");
    assert!(
        state.env_value(APP_PASSWORD_KEY).is_empty() && state.env_value(REMOTE_PASSWORD_KEY).is_empty(),
        "the keys of the module must leave the env"
    );

    for mutation in &state.mutations {
        assert!(!mutation.contains("/var/lib/postgresql"), "the client's data is never touched: {mutation}");
    }
}

#[test]
fn status_names_the_keys_not_the_secrets() {
    let status = Module.status(&context(&installed_sys())).unwrap();

    assert!(
        status.installed && status.state == ServiceState::Running && status.port == DEFAULT_PORT && status.unit == UNIT,
        "status = {status:?}"
    );

    for value in status.credentials.values() {
        assert!(value == APP_PASSWORD_KEY || value == REMOTE_PASSWORD_KEY, "credentials must name the keys of the env, got {value:?}");
    }
}

#[test]
fn the_chosen_version_port_and_roles_reach_the_cluster() {
    let fake = new_fake_sys();
    fake.lock().answer("FROM pg_roles", "0\n");
    let ctx = context_with(&fake, json!({"version": "16", "port": 5433, "app_role": "flyleaf", "remote_role": "laptop"}));

    install(&ctx);

    assert!(fake.lock().packages.contains_key("postgresql-16"), "the chosen major must be the package installed");

    let written = file(&fake, "/etc/postgresql/16/main/conf.d/99-pupitre.conf");
    assert!(written.contains("port = 5433"), "the chosen port must reach the configuration:\n{written}");
    assert!(commands(&fake).contains("psql"), "the roles must be created");
    assert_eq!(url(&ctx, "shop").unwrap(), "postgresql://laptop@127.0.0.1:5433/shop");
}

#[test]
fn the_chosen_shared_buffers_override_the_memory_sizing() {
    let fake = new_fake_sys();
    fake.lock().answer("FROM pg_roles", "0\n");
    let ctx = context_with(&fake, json!({"shared_buffers": "3GB"}));

    install(&ctx);

    let written = file(&fake, &default_conf());
    assert!(written.contains("shared_buffers = 3GB"), "the chosen size must reach the configuration:\n{written}");
}

#[test]
fn a_role_name_that_is_not_an_identifier_falls_back_on_the_default() {
    let ctx = context_with(&new_fake_sys(), json!({"app_role": r#"dev"; DROP DATABASE postgres; --"#}));

    assert_eq!(app_role(&ctx), DEFAULT_APP_ROLE);
}

#[test]
fn preflight_refuses_a_version_change_while_another_major_is_installed() {
    let fake = installed_sys();
    let held = || modtest::values(json!({"version": DEFAULT_VERSION}));

    let ctx = new_context(
        &fake,
        Options { manifest: manifest(), values: modtest::values(json!({"version": "18"})), held: held(), ..Options::default() },
    );
    let problems = Module.preflight(&ctx);
    assert!(
        problems.len() == 1 && problems[0].field == "version" && problems[0].message.contains("pg_upgradecluster"),
        "problems = {problems:?}"
    );

    let same = new_context(
        &fake,
        Options {
            manifest: manifest(),
            values: modtest::values(json!({"version": DEFAULT_VERSION, "port": 5433})),
            held: held(),
            ..Options::default()
        },
    );
    assert!(Module.preflight(&same).is_empty(), "the same major with another port is not a version change");
}

#[test]
fn passwords_are_stored_only_once_the_roles_hold_them() {
    let fake = installed_sys();

    {
        let mut state = fake.lock();
        state.files.insert(env::PATH.into(), format!("{APP_PASSWORD_KEY}=former-app\n{REMOTE_PASSWORD_KEY}=former-remote\n").into_bytes());
        state.fail_program("psql", "psql: error: connection to server on socket failed");
    }

    Module.configure(&context(&fake)).expect_err("configure must fail when the roles cannot be altered");

    {
        let state = fake.lock();
        assert_eq!(
            (state.env_value(APP_PASSWORD_KEY), state.env_value(REMOTE_PASSWORD_KEY)),
            ("former-app".into(), "former-remote".into())
        );
    }

    fake.lock().failures.remove("psql");
    let again = context(&fake);
    install(&again);

    let steps = statuses(&again);
    assert_eq!(
        (steps["create-roles"], steps["store-passwords"]),
        (StepStatus::Ok, StepStatus::Ok),
        "the replay must alter the roles then store"
    );
    assert!(stdin(&fake).contains(&format!("PASSWORD '{APP_PASSWORD}'")) && fake.lock().env_value(APP_PASSWORD_KEY) == APP_PASSWORD);
}

#[test]
fn a_query_runs_as_dev_with_the_app_role_and_a_server_side_timeout() {
    let fake = installed_sys();
    fake.lock().answer("--dbname=shop", "(1 row)\n");

    let result = query(&context(&fake), "shop", "SELECT 1").unwrap();
    assert!(!result.failed && result.output == "(1 row)\n", "result {result:?}");

    let state = fake.lock();
    let call = state.calls.last().unwrap();
    let line = call.argv.join(" ");

    for want in ["psql ", "--no-psqlrc", "--set=ON_ERROR_STOP=1", "--username=app", "--host=127.0.0.1", "--dbname=shop"] {
        assert!(line.contains(want), "{want:?} missing from {line:?}");
    }

    assert!(call.user == "dev" && call.stdin == b"SELECT 1" && !line.contains(APP_PASSWORD), "user {:?}, argv {line:?}", call.user);
    assert!(
        call.env.contains(&format!("PGPASSWORD={APP_PASSWORD}")) && call.env.contains(&"PGOPTIONS=-c statement_timeout=45000".to_string()),
        "env: {:?}",
        call.env
    );
}

#[test]
fn a_query_on_a_missing_cluster_is_refused_before_any_client() {
    let fake = new_fake_sys();

    query(&context(&fake), "", "SELECT 1").expect_err("a server without PostgreSQL must refuse");

    assert!(fake.lock().calls.iter().all(|call| call.argv[0] != "psql"), "psql ran");
}

#[test]
fn a_dump_belongs_to_dev() {
    let fake = installed_sys();
    fake.lock().answer("stat", "8192\n");

    let (path, _) = dump(&context(&fake), "shop").unwrap();

    let state = fake.lock();
    assert_eq!(
        (state.owners[dumps::DIR].as_str(), state.owners[&path].as_str()),
        ("dev:dev", "dev:dev"),
        "~/dumps and the dump must belong to dev"
    );
}
