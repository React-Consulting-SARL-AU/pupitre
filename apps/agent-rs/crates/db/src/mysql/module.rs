use std::sync::LazyLock;

use contract::{FieldProblem, Manifest, PROBLEM_OPTIONS};
use i18n::t;
use modules::{Context, Outcome, Preflighter, Result, Status, not_installed, port_taken, problems};
use regex::Regex;
use sys::{Command, apt, env, file, host, systemd};

use super::manifest::{ID, manifest};
use crate::dumps::{self, File, Options};
use crate::query::{self, Client, QueryResult};

pub const DEFAULT_PORT: i64 = 3306;

pub(super) const MYSQL_ENGINE: &str = "mysql";
pub(super) const MARIADB_ENGINE: &str = "mariadb";

pub(super) const MYSQL_PACKAGE: &str = "mysql-server";
pub(super) const MARIADB_PACKAGE: &str = "mariadb-server";
pub(super) const MYSQL_UNIT: &str = "mysql";
const MARIADB_UNIT: &str = "mariadb";

const CONF_DIR: &str = "/etc/mysql/conf.d";
pub(super) const CONF_PATH: &str = "/etc/mysql/conf.d/99-pupitre.cnf";

pub(super) const APP_PASSWORD_KEY: &str = "MYSQL_APP_PASSWORD";
pub(super) const REMOTE_PASSWORD_KEY: &str = "MYSQL_REMOTE_PASSWORD";

pub(super) const DEFAULT_APP_ACCOUNT: &str = "root";
pub(super) const DEFAULT_REMOTE_ACCOUNT: &str = "dev";

const LOOPBACK: &str = "127.0.0.1";
const DEFAULT_DATABASE: &str = "mysql";

const POOL_DIVISOR: i64 = 4;
const MIN_POOL_MB: i64 = 128;
const MAX_POOL_MB: i64 = 8192;
const FALLBACK_RAM_KB: i64 = 2 * 1024 * 1024;

const MYSQLX_OFF: &str = "mysqlx                         = 0\n";

const PASSWORD_KEYS: [(&str, &str); 2] = [(APP_PASSWORD_KEY, "app_password"), (REMOTE_PASSWORD_KEY, "remote_password")];

static ACCOUNT_PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z][a-z0-9_]{0,31}$").unwrap_or_else(|error| panic!("{error}")));

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn preflighter(&self) -> Option<&dyn Preflighter> {
        Some(self)
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        let Some(pkg) = installed_package(ctx) else {
            return Ok(Status::default());
        };

        let version = apt::version(ctx, pkg)?;

        Ok(Status { installed: true, version, configured: file::exists(ctx, CONF_PATH), ..Status::default() })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        ctx.step("install-engine", || {
            if installed_package(ctx).is_some() {
                return Ok(Outcome::Skipped);
            }

            let (chosen, fallback) = packages(&ctx.string("engine"));
            let Err(error) = apt::install(ctx, &[chosen]) else {
                return Ok(Outcome::Done);
            };

            if apt::install(ctx, &[fallback]).is_err() {
                return Err(error.into());
            }

            ctx.warn(&t!("warn.mysql.fallback", fallback, chosen));

            Ok(Outcome::Done)
        })
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        let changed = write_config(ctx)?;

        restart(ctx, changed)?;

        // The accounts take the new passwords before the env does, so a replay after a crash alters them again.
        create_accounts(ctx, passwords_changed(ctx))?;
        store_passwords(ctx)?;

        import_dumps(ctx, String::new(), String::new(), false)?;

        Ok(())
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        ctx.step("upgrade-engine", || {
            let Some(pkg) = installed_package(ctx) else {
                return Ok(Outcome::Skipped);
            };

            if !apt::upgrade(ctx, pkg)? {
                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })?;

        self.configure(ctx)
    }

    /// The data directory and the dumps belong to the client, and stay.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        let unit = unit_of(ctx);

        ctx.step("stop-service", || {
            if !systemd::active(ctx, unit) {
                return Ok(Outcome::Skipped);
            }

            systemd::disable(ctx, unit)?;

            Ok(Outcome::Done)
        })?;

        ctx.step("remove-package", || {
            let Some(pkg) = installed_package(ctx) else {
                return Ok(Outcome::Skipped);
            };

            apt::remove(ctx, &[pkg])?;

            Ok(Outcome::Done)
        })?;

        ctx.step("remove-config", || {
            if !file::remove(ctx, CONF_PATH)? {
                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })?;

        ctx.step("forget-passwords", || {
            let mut forgotten = false;

            for key in [APP_PASSWORD_KEY, REMOTE_PASSWORD_KEY] {
                forgotten = env::unset(ctx, key)? || forgotten;
            }

            if !forgotten {
                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let status = self.check(ctx)?;

        Ok(Status {
            state: systemd::state(ctx, unit_of(ctx)),
            port: port(ctx),
            unit: unit_of(ctx).to_string(),
            credentials: [
                (t!("module.db.mysql.app_user.label"), APP_PASSWORD_KEY.to_string()),
                (t!("module.db.mysql.remote_user.label"), REMOTE_PASSWORD_KEY.to_string()),
            ]
            .into(),
            ..status
        })
    }
}

impl Preflighter for Module {
    fn preflight(&self, ctx: &Context) -> Vec<FieldProblem> {
        problems([port_taken(ctx, "port"), engine_changed(ctx)])
    }
}

/// The installed engine wins whatever the form says, so a switch is refused rather than silently ignored.
fn engine_changed(ctx: &Context) -> Option<FieldProblem> {
    let installed = installed_package(ctx)?;
    if ctx.held("engine").is_null() {
        return None;
    }

    let running = if installed == MARIADB_PACKAGE { MARIADB_ENGINE } else { MYSQL_ENGINE };
    if ctx.string("engine") == running {
        return None;
    }

    Some(FieldProblem {
        module: ID.into(),
        field: "engine".into(),
        code: PROBLEM_OPTIONS.into(),
        message: t!("field.mysql.engine.held", running, ctx.string("engine")),
        ..FieldProblem::default()
    })
}

fn write_config(ctx: &Context) -> Result<bool> {
    let content = render_config(engine_of(ctx), port(ctx), &buffer_pool(ctx));
    let mut changed = false;

    ctx.step("write-config", || {
        if file::same(ctx, CONF_PATH, content.as_bytes()) {
            return Ok(Outcome::Skipped);
        }

        ctx.sys().mkdir_all(CONF_DIR, 0o755)?;

        changed = true;
        file::write_atomic(ctx, CONF_PATH, content.as_bytes(), 0o644)?;

        Ok(Outcome::Done)
    })?;

    Ok(changed)
}

fn restart(ctx: &Context, changed: bool) -> Result<()> {
    let unit = unit_of(ctx);

    ctx.step("enable-service", || {
        if systemd::active(ctx, unit) && !changed {
            return Ok(Outcome::Skipped);
        }

        systemd::enable(ctx, unit)?;
        systemd::restart(ctx, unit)?;

        Ok(Outcome::Done)
    })
}

fn passwords_changed(ctx: &Context) -> bool {
    PASSWORD_KEYS.iter().any(|(key, secret)| match env::get(ctx, key) {
        Ok(held) => held.unwrap_or_default() != ctx.secret(secret),
        Err(_) => true,
    })
}

fn store_passwords(ctx: &Context) -> Result<()> {
    ctx.step("store-passwords", || {
        let mut stored = false;

        for (key, secret) in PASSWORD_KEYS {
            stored = env::set(ctx, key, &ctx.secret(secret))? || stored;
        }

        if !stored {
            return Ok(Outcome::Skipped);
        }

        Ok(Outcome::Done)
    })
}

/// The passwords go on stdin: an argv would show them in ps and in the journal.
fn create_accounts(ctx: &Context, rotated: bool) -> Result<()> {
    ctx.step("create-accounts", || {
        if !rotated && accounts_exist(ctx) {
            return Ok(Outcome::Skipped);
        }

        let sql = render_accounts(
            engine_of(ctx),
            &app_account(ctx),
            &remote_account(ctx),
            &ctx.secret("app_password"),
            &ctx.secret("remote_password"),
        );
        if let Err(error) = sys::exec(ctx, Command { stdin: sql.into_bytes(), ..Command::new(&["mysql", "--protocol=socket"]) }) {
            return Err(t!("modules.mysql.accounts_refused", unit_of(ctx), error.to_string()).into());
        }

        Ok(Outcome::Done)
    })
}

fn import_dumps(ctx: &Context, only: String, into: String, force: bool) -> Result<Vec<String>> {
    let load = |dump: &File| -> Result<()> {
        create_database(ctx, &dump.database)?;

        let argv = ["mysql", "--protocol=socket", "--default-character-set=utf8mb4", &dump.database];
        sys::exec(ctx, Command { stdin_path: dump.path.clone(), ..Command::new(&argv) })?;

        Ok(())
    };

    let options =
        Options { patterns: vec!["*.sql".into(), "*.sql.gz".into()], native_gzip: false, only, into, force, load: Box::new(load) };

    dumps::import(ctx, &options)
}

fn create_database(ctx: &Context, name: &str) -> Result<()> {
    let statement = format!("CREATE DATABASE IF NOT EXISTS `{name}` CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;");
    sys::exec(ctx, Command::new(&["mysql", "--protocol=socket", "-e", &statement]))?;

    Ok(())
}

pub fn url(ctx: &Context, name: &str) -> Result<String> {
    require_installed(ctx)?;

    Ok(format!("mysql://{}@{LOOPBACK}:{}/{}", remote_account(ctx), port(ctx), database(name)))
}

pub fn shell(ctx: &Context, name: &str) -> Result<String> {
    require_installed(ctx)?;

    Ok(format!("sudo mysql {}", database(name)))
}

pub fn dump(ctx: &Context, name: &str) -> Result<(String, i64)> {
    require_installed(ctx)?;

    let argv = [
        "mysqldump",
        "--protocol=socket",
        "--single-transaction",
        "--routines",
        "--events",
        "--default-character-set=utf8mb4",
        database(name),
    ];

    dumps::write(ctx, database(name), ".sql", |out| {
        sys::exec(ctx, Command { output: Some(out), ..Command::new(&argv) })?;

        Ok(())
    })
}

pub fn import(ctx: &Context, name: &str, into: &str) -> Result<Vec<String>> {
    require_installed(ctx)?;

    import_dumps(ctx, name.to_string(), into.to_string(), !name.is_empty())
}

/// The app account on the loopback: root answers only on its socket, to root.
pub fn query(ctx: &Context, name: &str, statement: &str) -> Result<QueryResult> {
    require_installed(ctx)?;

    Ok(query::run(
        ctx,
        Client {
            argv: vec![
                "mysql".into(),
                "--no-defaults".into(),
                "--protocol=tcp".into(),
                format!("--host={LOOPBACK}"),
                format!("--port={}", port(ctx)),
                format!("--user={}", app_account(ctx)),
                "--table".into(),
                format!("--database={}", database(name)),
            ],
            stdin: statement.to_string(),
            env: vec![format!("MYSQL_PWD={}", ctx.secret("app_password"))],
        },
    ))
}

pub(super) fn require_installed(ctx: &Context) -> Result<()> {
    if installed_package(ctx).is_none() {
        return Err(not_installed(ID, "MySQL").into());
    }

    Ok(())
}

fn port(ctx: &Context) -> i64 {
    match ctx.int("port") {
        chosen if chosen > 0 => chosen,
        _ => DEFAULT_PORT,
    }
}

pub(super) fn app_account(ctx: &Context) -> String {
    account_or(ctx, "app_user", DEFAULT_APP_ACCOUNT)
}

pub(super) fn remote_account(ctx: &Context) -> String {
    account_or(ctx, "remote_user", DEFAULT_REMOTE_ACCOUNT)
}

/// An account name reaches SQL as an identifier, hence the strict pattern.
fn account_or(ctx: &Context, key: &str, fallback: &str) -> String {
    let chosen = ctx.string(key).trim().to_string();
    if chosen.is_empty() || !ACCOUNT_PATTERN.is_match(&chosen) {
        return fallback.to_string();
    }

    chosen
}

/// A pool above the machine's RAM gets the engine killed by the memory guard, which reads as a database that won't start.
fn buffer_pool(ctx: &Context) -> String {
    let chosen = ctx.string("buffer_pool").trim().to_string();
    if !chosen.is_empty() {
        return chosen;
    }

    let mb = (total_kb(ctx) / 1024 / POOL_DIVISOR).clamp(MIN_POOL_MB, MAX_POOL_MB);

    format!("{mb}M")
}

fn total_kb(ctx: &Context) -> i64 {
    host::mem_total_kb(ctx).unwrap_or(FALLBACK_RAM_KB)
}

fn database(name: &str) -> &str {
    if name.is_empty() { DEFAULT_DATABASE } else { name }
}

pub(super) fn installed_package(ctx: &Context) -> Option<&'static str> {
    [MYSQL_PACKAGE, MARIADB_PACKAGE].into_iter().find(|pkg| apt::installed(ctx, pkg))
}

/// The requested engine drives the installation; the one already there decides the configuration.
pub(super) fn engine_of(ctx: &Context) -> &'static str {
    match installed_package(ctx) {
        Some(MARIADB_PACKAGE) => MARIADB_ENGINE,
        Some(_) => MYSQL_ENGINE,
        None if ctx.string("engine") == MARIADB_ENGINE => MARIADB_ENGINE,
        None => MYSQL_ENGINE,
    }
}

fn unit_of(ctx: &Context) -> &'static str {
    if engine_of(ctx) == MARIADB_ENGINE { MARIADB_UNIT } else { MYSQL_UNIT }
}

fn packages(engine: &str) -> (&'static str, &'static str) {
    if engine == MARIADB_ENGINE {
        return (MARIADB_PACKAGE, MYSQL_PACKAGE);
    }

    (MYSQL_PACKAGE, MARIADB_PACKAGE)
}

fn accounts_exist(ctx: &Context) -> bool {
    let query = format!(
        "SELECT COUNT(*) FROM mysql.user WHERE host = '{LOOPBACK}' AND user IN ('{}', '{}')",
        app_account(ctx),
        remote_account(ctx)
    );

    sys::exec(ctx, Command::new(&["mysql", "--protocol=socket", "-N", "-B", "-e", &query])).is_ok_and(|out| out.stdout.trim() == "2")
}

/// skip_name_resolve: a TCP connection from 127.0.0.1 resolved to "localhost" would land on the socket-only account.
pub(super) fn render_config(engine: &str, port: i64, pool: &str) -> String {
    let mut content = format!(
        "[mysqld]
bind-address                   = 127.0.0.1
port                           = {port}
max_connections                = 200
innodb_buffer_pool_size        = {pool}
innodb_flush_log_at_trx_commit = 2
character-set-server           = utf8mb4
collation-server               = utf8mb4_unicode_ci
local_infile                   = 1
skip_name_resolve              = ON
"
    );

    if engine == MYSQL_ENGINE {
        content.push_str(MYSQLX_OFF);
    }

    content
}

/// root@localhost stays on socket auth, which is what lets `sudo mysql`, db.shell and dump imports skip the password.
pub(super) fn render_accounts(engine: &str, app_account: &str, remote_account: &str, app: &str, remote: &str) -> String {
    // MariaDB has no IDENTIFIED WITH … BY; its IDENTIFIED BY is the native plugin the app account needs.
    let identified = if engine == MARIADB_ENGINE { "IDENTIFIED BY" } else { "IDENTIFIED WITH caching_sha2_password BY" };
    let (app, remote) = (quote(app), quote(remote));

    [
        format!("CREATE USER IF NOT EXISTS '{app_account}'@'{LOOPBACK}' {identified} '{app}';"),
        format!("ALTER USER '{app_account}'@'{LOOPBACK}' {identified} '{app}';"),
        format!("GRANT ALL PRIVILEGES ON *.* TO '{app_account}'@'{LOOPBACK}' WITH GRANT OPTION;"),
        format!("CREATE USER IF NOT EXISTS '{remote_account}'@'{LOOPBACK}' IDENTIFIED BY '{remote}';"),
        format!("ALTER USER '{remote_account}'@'{LOOPBACK}' IDENTIFIED BY '{remote}';"),
        format!("GRANT ALL PRIVILEGES ON *.* TO '{remote_account}'@'{LOOPBACK}' WITH GRANT OPTION;"),
        "FLUSH PRIVILEGES;".to_string(),
        String::new(),
    ]
    .join("\n")
}

pub(super) fn quote(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\'', "\\'")
}
