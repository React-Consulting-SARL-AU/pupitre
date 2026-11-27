use std::collections::BTreeMap;

use contract::{ServiceState, StepStatus};
use modtest::{FakeSys, Options, UnitState, new_context, secrets};
use modules::{Context, Module as _, Preflighter as _};
use serde_json::{Value, json};
use sys::env;

use super::manifest::{ID, manifest};
use super::module::{
    APP_PASSWORD_KEY, CONF_PATH, DEFAULT_APP_ACCOUNT, DEFAULT_PORT, MARIADB_PACKAGE, MYSQL_ENGINE, MYSQL_PACKAGE, MYSQL_UNIT, Module,
    REMOTE_PASSWORD_KEY, app_account, dump, query, render_config, shell, url,
};
use crate::dumps;

const APP_PASSWORD: &str = "s3cret-de-test-app";
const REMOTE_PASSWORD: &str = "s3cret-de-test-remote";

fn context(fake: &FakeSys, values: Value) -> Context {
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

fn mysql() -> Value {
    json!({"engine": "mysql"})
}

fn new_fake_sys() -> FakeSys {
    let fake = FakeSys::new();

    {
        let mut state = fake.lock();
        state.files.insert("/proc/meminfo".into(), b"MemTotal:       4015000 kB\n".to_vec());
        state.replies.insert("mysql".into(), "2\n".into());
    }

    fake
}

fn installed_sys() -> FakeSys {
    let fake = new_fake_sys();

    {
        let mut state = fake.lock();
        state.packages.insert(MYSQL_PACKAGE.into(), "8.0.36-0ubuntu0.24.04.1".into());
        state.units.insert(MYSQL_UNIT.into(), UnitState::Active);
        state.files.insert(CONF_PATH.into(), render_config(MYSQL_ENGINE, DEFAULT_PORT, "980M").into_bytes());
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

fn statuses(ctx: &Context) -> BTreeMap<String, StepStatus> {
    ctx.events().into_iter().map(|event| (event.step, event.status)).collect()
}

fn conf(fake: &FakeSys) -> String {
    fake.lock().files.get(CONF_PATH).map(|raw| String::from_utf8_lossy(raw).into_owned()).unwrap_or_default()
}

#[test]
fn install_and_configure_are_idempotent() {
    let fake = installed_sys();
    let ctx = context(&fake, mysql());

    install(&ctx);

    for event in ctx.events().iter().filter(|event| event.status != StepStatus::Start) {
        assert_eq!(event.status, StepStatus::Skip, "step {}", event.step);
    }

    let state = fake.lock();
    assert!(state.mutations.is_empty(), "a replay must change nothing: {:?}", state.mutations);
    assert_eq!(state.restarts.get(MYSQL_UNIT).copied().unwrap_or_default(), 0);
}

#[test]
fn configuration_binds_to_loopback_only() {
    let fake = new_fake_sys();

    install(&context(&fake, mysql()));

    let written = conf(&fake);
    for want in ["bind-address                   = 127.0.0.1", "skip_name_resolve              = ON", "mysqlx                         = 0"]
    {
        assert!(written.contains(want), "{want} missing from the configuration:\n{written}");
    }

    assert!(!written.contains("0.0.0.0") && !written.contains("::"), "no address but the loopback may appear:\n{written}");
    assert_eq!(fake.lock().modes.get(CONF_PATH).copied(), Some(0o644));
}

#[test]
fn a_changed_configuration_restarts_the_engine_and_replays_the_accounts() {
    let fake = installed_sys();
    let ctx = context(&fake, json!({"engine": "mysql", "buffer_pool": "2G"}));

    install(&ctx);

    let steps = statuses(&ctx);
    assert_eq!((steps["write-config"], steps["enable-service"]), (StepStatus::Ok, StepStatus::Ok));
    assert_eq!(fake.lock().restarts.get(MYSQL_UNIT).copied(), Some(1));
}

#[test]
fn buffer_pool_follows_the_memory_unless_the_field_says_otherwise() {
    let fake = new_fake_sys();
    install(&context(&fake, mysql()));
    assert!(conf(&fake).contains("innodb_buffer_pool_size        = 980M"), "a 4 GB machine gets a quarter of its memory:\n{}", conf(&fake));

    let chosen = new_fake_sys();
    install(&context(&chosen, json!({"engine": "mysql", "buffer_pool": "2G"})));
    assert!(conf(&chosen).contains("innodb_buffer_pool_size        = 2G"), "the field wins over the memory:\n{}", conf(&chosen));
}

#[test]
fn mariadb_is_installed_and_configured_as_such() {
    let fake = new_fake_sys();

    install(&context(&fake, json!({"engine": "mariadb"})));

    assert!(fake.lock().packages.contains_key(MARIADB_PACKAGE), "mariadb-server must be the package installed");
    assert!(!conf(&fake).contains("mysqlx"), "mariadb has no mysqlx plugin:\n{}", conf(&fake));
    assert_eq!(fake.lock().units.get("mariadb").copied(), Some(UnitState::Active), "the mariadb unit must be the one enabled");
}

#[test]
fn url_opens_the_remote_account_through_ssh_forward() {
    let ctx = context(&installed_sys(), mysql());

    assert_eq!(url(&ctx, "shop").unwrap(), "mysql://dev@127.0.0.1:3306/shop");
    assert_eq!(url(&ctx, "").unwrap(), "mysql://dev@127.0.0.1:3306/mysql");
    url(&context(&new_fake_sys(), mysql()), "shop").expect_err("an engine that is not installed must say so");
}

fn sent_sql(fake: &FakeSys) -> String {
    fake.lock()
        .calls
        .iter()
        .rfind(|call| !call.stdin.is_empty())
        .map(|call| String::from_utf8_lossy(&call.stdin).into_owned())
        .unwrap_or_default()
}

#[test]
fn accounts_are_created_for_the_app_and_for_the_laptop() {
    let fake = new_fake_sys();

    install(&context(&fake, mysql()));

    let sql = sent_sql(&fake);
    for want in [
        "CREATE USER IF NOT EXISTS 'root'@'127.0.0.1'".to_string(),
        "CREATE USER IF NOT EXISTS 'dev'@'127.0.0.1'".to_string(),
        format!("IDENTIFIED WITH caching_sha2_password BY '{APP_PASSWORD}'"),
        format!("IDENTIFIED BY '{REMOTE_PASSWORD}'"),
    ] {
        assert!(sql.contains(&want), "the accounts SQL lacks {want:?}:\n{sql}");
    }

    assert!(!sql.contains("'%'"), "no account may open beyond the loopback:\n{sql}");
}

#[test]
fn dumps_left_before_the_install_are_imported_and_named_in_the_report() {
    let fake = new_fake_sys();

    {
        let mut state = fake.lock();
        state.dirs.insert(dumps::DIR.into());
        state.replies.insert("find".into(), format!("{}/fulldump_shop_20260101.sql\0", dumps::DIR));
    }

    let ctx = context(&fake, mysql());
    install(&ctx);

    assert_eq!(statuses(&ctx)["import-shop"], StepStatus::Ok, "the report must name the imported database");

    let loaded = fake
        .lock()
        .calls
        .iter()
        .rfind(|call| !call.stdin_path.is_empty())
        .map(|call| format!("{} < {}", call.argv.join(" "), call.stdin_path))
        .unwrap_or_default();
    assert_eq!(loaded, format!("mysql --protocol=socket --default-character-set=utf8mb4 shop < {}/fulldump_shop_20260101.sql", dumps::DIR));

    let replayed = context(&fake, mysql());
    install(&replayed);
    assert_eq!(statuses(&replayed)["import-dumps"], StepStatus::Skip, "an imported dump is never imported twice");
}

#[test]
fn shell_and_dump_stay_on_the_socket_account() {
    let fake = installed_sys();
    let ctx = context(&fake, mysql());

    assert_eq!(shell(&ctx, "shop").unwrap(), "sudo mysql shop");

    let (path, size) = dump(&ctx, "shop").unwrap();
    assert_eq!((path.as_str(), size), (format!("{}/shop_20260904-1200.sql", dumps::DIR).as_str(), "dump".len() as i64));
    assert_eq!(fake.lock().files[&path], b"dump");

    let dumped = fake.lock().calls.iter().rfind(|call| call.argv[0] == "mysqldump").map(|call| call.argv.join(" ")).unwrap_or_default();
    assert!(
        !dumped.contains("--result-file") && dumped.contains("--single-transaction"),
        "mysqldump prints the dump, root writes it where no link of dev's leads: {dumped:?}"
    );
}

#[test]
fn failed_step_reports_its_replay_command() {
    let fake = new_fake_sys();
    fake.lock().fail_package(MYSQL_PACKAGE, "E: Unable to locate package mysql-server");
    fake.lock().fail_package(MARIADB_PACKAGE, "E: Unable to locate package mariadb-server");
    let ctx = context(&fake, mysql());

    Module.install(&ctx).expect_err("expected the install to fail");

    let last = ctx.events().pop().unwrap();
    assert_eq!((last.status, last.replay.as_str()), (StepStatus::Fail, "sudo pupitred install --only=db.mysql"));
}

#[test]
fn uninstall_leaves_the_data_alone() {
    let fake = installed_sys();

    Module.uninstall(&context(&fake, mysql())).unwrap();

    let state = fake.lock();
    assert!(!state.packages.contains_key(MYSQL_PACKAGE), "the package the module installed must go");
    assert!(!state.files.contains_key(CONF_PATH), "the configuration the module wrote must go");
    assert!(
        state.env_value(APP_PASSWORD_KEY).is_empty() && state.env_value(REMOTE_PASSWORD_KEY).is_empty(),
        "the keys of the module must leave the env"
    );

    for mutation in &state.mutations {
        assert!(!mutation.contains("/var/lib/mysql"), "the client's data is never touched: {mutation}");
    }
}

#[test]
fn status_names_the_keys_not_the_secrets() {
    let status = Module.status(&context(&installed_sys(), mysql())).unwrap();

    assert!(
        status.installed && status.state == ServiceState::Running && status.port == DEFAULT_PORT && status.unit == MYSQL_UNIT,
        "status = {status:?}"
    );

    for value in status.credentials.values() {
        assert!(value == APP_PASSWORD_KEY || value == REMOTE_PASSWORD_KEY, "credentials must name the keys of the env, got {value:?}");
    }

    let service = status.service(&manifest());
    assert_eq!((service.id.as_str(), service.version.as_str()), (ID, "8.0.36-0ubuntu0.24.04.1"));
}

#[test]
fn the_chosen_port_and_accounts_reach_the_engine() {
    let fake = new_fake_sys();
    let ctx = context(&fake, json!({"engine": "mysql", "port": 3307, "app_user": "flyleaf", "remote_user": "laptop"}));

    install(&ctx);

    assert!(
        conf(&fake).contains("port                           = 3307"),
        "the chosen port must reach the configuration:\n{}",
        conf(&fake)
    );

    let sql = sent_sql(&fake);
    for want in ["'flyleaf'@'127.0.0.1'", "'laptop'@'127.0.0.1'"] {
        assert!(sql.contains(want), "the chosen accounts must be the ones created, {want:?} missing:\n{sql}");
    }

    assert_eq!(url(&ctx, "shop").unwrap(), "mysql://laptop@127.0.0.1:3307/shop");
}

#[test]
fn an_account_name_that_is_not_an_identifier_falls_back_on_the_default() {
    let ctx = context(&new_fake_sys(), json!({"app_user": "root'; DROP DATABASE mysql; --"}));

    assert_eq!(app_account(&ctx), DEFAULT_APP_ACCOUNT);
}

#[test]
fn mariadb_accounts_use_its_own_grammar() {
    let fake = new_fake_sys();
    fake.lock().packages.insert(MARIADB_PACKAGE.into(), "1:10.11.8-0ubuntu0.24.04.1".into());

    install(&context(&fake, json!({"engine": "mariadb"})));

    let want = [
        format!("CREATE USER IF NOT EXISTS 'root'@'127.0.0.1' IDENTIFIED BY '{APP_PASSWORD}';"),
        format!("ALTER USER 'root'@'127.0.0.1' IDENTIFIED BY '{APP_PASSWORD}';"),
        "GRANT ALL PRIVILEGES ON *.* TO 'root'@'127.0.0.1' WITH GRANT OPTION;".to_string(),
        format!("CREATE USER IF NOT EXISTS 'dev'@'127.0.0.1' IDENTIFIED BY '{REMOTE_PASSWORD}';"),
        format!("ALTER USER 'dev'@'127.0.0.1' IDENTIFIED BY '{REMOTE_PASSWORD}';"),
        "GRANT ALL PRIVILEGES ON *.* TO 'dev'@'127.0.0.1' WITH GRANT OPTION;".to_string(),
        "FLUSH PRIVILEGES;".to_string(),
        String::new(),
    ]
    .join("\n");

    assert_eq!(sent_sql(&fake), want);
}

#[test]
fn passwords_are_stored_only_once_the_accounts_hold_them() {
    let fake = installed_sys();

    {
        let mut state = fake.lock();
        state.files.insert(env::PATH.into(), format!("{APP_PASSWORD_KEY}=former-app\n{REMOTE_PASSWORD_KEY}=former-remote\n").into_bytes());
        state.fail_program("mysql", "ERROR 2002 (HY000): Can't connect to local MySQL server through socket");
    }

    Module.configure(&context(&fake, mysql())).expect_err("configure must fail when the accounts cannot be altered");

    {
        let state = fake.lock();
        assert_eq!(
            (state.env_value(APP_PASSWORD_KEY), state.env_value(REMOTE_PASSWORD_KEY)),
            ("former-app".into(), "former-remote".into())
        );
    }

    fake.lock().failures.remove("mysql");
    let again = context(&fake, mysql());
    install(&again);

    let steps = statuses(&again);
    assert_eq!(
        (steps["create-accounts"], steps["store-passwords"]),
        (StepStatus::Ok, StepStatus::Ok),
        "the replay must alter the accounts then store"
    );
    assert!(sent_sql(&fake).contains(&format!("BY '{APP_PASSWORD}'")) && fake.lock().env_value(APP_PASSWORD_KEY) == APP_PASSWORD);
}

#[test]
fn a_dump_belongs_to_dev() {
    let fake = installed_sys();
    fake.lock().replies.insert("stat".into(), "4096\n".into());

    let (path, _) = dump(&context(&fake, mysql()), "shop").unwrap();

    let state = fake.lock();
    assert_eq!(
        (state.owners[dumps::DIR].as_str(), state.owners[&path].as_str()),
        ("dev:dev", "dev:dev"),
        "~/dumps and the dump must belong to dev"
    );
}

#[test]
fn a_query_runs_as_dev_with_the_app_account_on_the_loopback() {
    let fake = installed_sys();
    fake.lock().answer("--database=shop", "+---+\n| 1 |\n+---+\n");

    let result = query(&context(&fake, mysql()), "shop", "SELECT 1").unwrap();
    assert!(!result.failed && result.output.contains("| 1 |"), "result {result:?}");

    let state = fake.lock();
    let call = state.calls.last().unwrap();
    let line = call.argv.join(" ");

    for want in ["mysql ", "--no-defaults", "--protocol=tcp", "--host=127.0.0.1", "--user=root", "--table", "--database=shop"] {
        assert!(line.contains(want), "{want:?} missing from {line:?}");
    }

    assert!(call.user == "dev" && call.stdin == b"SELECT 1" && !line.contains(APP_PASSWORD), "user {:?}, argv {line:?}", call.user);
    assert!(call.env.contains(&format!("MYSQL_PWD={APP_PASSWORD}")), "env: {:?}", call.env);
}

#[test]
fn preflight_refuses_an_engine_switch_on_an_installed_machine() {
    let fake = installed_sys();
    let held = || modtest::values(json!({"engine": "mysql"}));

    let ctx = new_context(
        &fake,
        Options { manifest: manifest(), values: modtest::values(json!({"engine": "mariadb"})), held: held(), ..Options::default() },
    );
    let problems = Module.preflight(&ctx);
    assert!(problems.len() == 1 && problems[0].field == "engine" && problems[0].message.contains("mysql"), "problems = {problems:?}");

    let same = new_context(
        &fake,
        Options {
            manifest: manifest(),
            values: modtest::values(json!({"engine": "mysql", "port": 3307})),
            held: held(),
            ..Options::default()
        },
    );
    assert!(Module.preflight(&same).is_empty(), "the same engine on another port is not a switch");
}
