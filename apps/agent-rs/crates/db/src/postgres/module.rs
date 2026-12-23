use std::sync::LazyLock;

use contract::{FieldProblem, Manifest, PROBLEM_OPTIONS};
use i18n::t;
use modules::{Context, Outcome, Preflighter, Result, Status, not_installed, port_taken, problems};
use regex::Regex;
use sys::{Command, apt, env, file, host, systemd};

use super::manifest::{ID, manifest};
use crate::dumps::{self, File, Options};
use crate::held::held;
use crate::query::{self, Client, QueryResult};

pub const DEFAULT_PORT: i64 = 5432;
pub const DEFAULT_VERSION: &str = "17";

pub(super) const UNIT: &str = "postgresql";
pub(super) const DATA_HOME: &str = "/var/lib/postgresql";

const KEYRING_DIR: &str = "/etc/apt/keyrings";
pub(super) const KEYRING_PATH: &str = "/etc/apt/keyrings/pgdg.asc";
const KEY_URL: &str = "https://www.postgresql.org/media/keys/ACCC4CF8.asc";
pub(super) const LIST_PATH: &str = "/etc/apt/sources.list.d/pgdg.list";

pub(super) const DEFAULT_APP_ROLE: &str = "app";
pub(super) const DEFAULT_REMOTE_ROLE: &str = "dev";

const LOOPBACK: &str = "127.0.0.1";
pub(super) const DEFAULT_DATABASE: &str = "postgres";

pub(super) const APP_PASSWORD_KEY: &str = "POSTGRES_APP_PASSWORD";
pub(super) const REMOTE_PASSWORD_KEY: &str = "POSTGRES_REMOTE_PASSWORD";

pub(super) const HBA_LINE: &str = "host    all             all             127.0.0.1/32            scram-sha-256";

const COUNT_EXTENSIONS: &str = "SELECT count(*) FROM pg_extension WHERE extname IN ('pg_trgm', 'uuid-ossp', 'citext')";

const BUFFER_DIVISOR: i64 = 4;
const MIN_BUFFER_MB: i64 = 128;
const MAX_BUFFER_MB: i64 = 8192;
const FALLBACK_RAM_KB: i64 = 2 * 1024 * 1024;

pub(super) const EXTENSIONS: [&str; 3] = ["pg_trgm", "uuid-ossp", "citext"];

const PASSWORD_KEYS: [(&str, &str); 2] = [(APP_PASSWORD_KEY, "app_password"), (REMOTE_PASSWORD_KEY, "remote_password")];

static VERSION_PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9]{1,2}$").unwrap_or_else(|error| panic!("{error}")));
static ROLE_PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z][a-z0-9_]{0,62}$").unwrap_or_else(|error| panic!("{error}")));

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn preflighter(&self) -> Option<&dyn Preflighter> {
        Some(self)
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !apt::installed(ctx, &pkg(ctx)) {
            return Ok(Status::default());
        }

        let release = apt::version(ctx, &pkg(ctx))?;

        Ok(Status { installed: true, version: release, configured: file::exists(ctx, &conf_path(ctx)), ..Status::default() })
    }

    /// The chosen major is rarely the one Ubuntu ships, hence PGDG's own repository.
    fn install(&self, ctx: &Context) -> Result<()> {
        ctx.step("add-repository", || {
            let list = repository(&host::codename(ctx));
            if file::exists(ctx, KEYRING_PATH) && file::same(ctx, LIST_PATH, list.as_bytes()) {
                return Ok(Outcome::Skipped);
            }

            ctx.sys().mkdir_all(KEYRING_DIR, 0o755)?;
            apt::download_key(ctx, KEY_URL, KEYRING_PATH)?;
            file::write_atomic(ctx, LIST_PATH, list.as_bytes(), 0o644)?;
            apt::refresh_added(ctx, LIST_PATH, &[KEYRING_PATH])?;

            Ok(Outcome::Done)
        })?;

        ctx.step("install-package", || {
            if apt::installed(ctx, &pkg(ctx)) {
                return Ok(Outcome::Skipped);
            }

            apt::install(ctx, &[pkg(ctx)])?;

            Ok(Outcome::Done)
        })
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        let changed = write_config(ctx)?;
        let allowed = allow_loopback(ctx)?;

        restart(ctx, changed || allowed)?;

        // The roles take the new passwords before the env does, so a replay after a crash alters them again.
        create_roles(ctx, passwords_changed(ctx))?;
        store_passwords(ctx)?;
        install_extensions(ctx)?;

        import_dumps(ctx, String::new(), String::new(), false)?;

        Ok(())
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        ctx.step("upgrade-package", || {
            if !apt::upgrade(ctx, &pkg(ctx))? {
                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })?;

        self.configure(ctx)
    }

    /// The cluster in /var/lib/postgresql and the dumps belong to the client.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        ctx.step("stop-service", || {
            if !systemd::active(ctx, UNIT) {
                return Ok(Outcome::Skipped);
            }

            systemd::disable(ctx, UNIT)?;

            Ok(Outcome::Done)
        })?;

        ctx.step("remove-package", || {
            if !apt::installed(ctx, &pkg(ctx)) {
                return Ok(Outcome::Skipped);
            }

            apt::remove(ctx, &[pkg(ctx)])?;

            Ok(Outcome::Done)
        })?;

        ctx.step("remove-config", || {
            if !file::remove(ctx, &conf_path(ctx))? {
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
            state: systemd::state(ctx, UNIT),
            port: port(ctx),
            unit: UNIT.to_string(),
            credentials: [
                (t!("module.db.postgres.app_role.label"), APP_PASSWORD_KEY.to_string()),
                (t!("module.db.postgres.remote_role.label"), REMOTE_PASSWORD_KEY.to_string()),
            ]
            .into(),
            ..status
        })
    }
}

impl Preflighter for Module {
    fn preflight(&self, ctx: &Context) -> Vec<FieldProblem> {
        problems([port_taken(ctx, "port"), major_changed(ctx)])
    }
}

/// A second major is a second cluster on the same port; moving the data is pg_upgradecluster's job, done by hand.
fn major_changed(ctx: &Context) -> Option<FieldProblem> {
    let held = held(ctx, "version")?;
    if held == version(ctx) || !apt::installed(ctx, &format!("postgresql-{held}")) {
        return None;
    }

    Some(FieldProblem {
        module: ID.into(),
        field: "version".into(),
        code: PROBLEM_OPTIONS.into(),
        message: t!("field.postgres.version.held", held.as_str(), version(ctx)),
        ..FieldProblem::default()
    })
}

fn write_config(ctx: &Context) -> Result<bool> {
    let content = render_config(port(ctx), &shared_buffers(ctx));
    let mut changed = false;

    ctx.step("write-config", || {
        if file::same(ctx, &conf_path(ctx), content.as_bytes()) {
            return Ok(Outcome::Skipped);
        }

        ctx.sys().mkdir_all(&format!("{}/conf.d", cluster_dir(ctx)), 0o755)?;

        changed = true;
        file::write_atomic(ctx, &conf_path(ctx), content.as_bytes(), 0o644)?;

        Ok(Outcome::Done)
    })?;

    Ok(changed)
}

fn allow_loopback(ctx: &Context) -> Result<bool> {
    let mut changed = false;

    ctx.step("allow-loopback", || {
        if !file::exists(ctx, &hba_path(ctx)) {
            ctx.warn(&t!("warn.postgres.hba.missing", hba_path(ctx)));

            return Ok(Outcome::Skipped);
        }

        if !file::ensure_line(ctx, &hba_path(ctx), HBA_LINE)? {
            return Ok(Outcome::Skipped);
        }

        changed = true;

        Ok(Outcome::Done)
    })?;

    Ok(changed)
}

fn restart(ctx: &Context, changed: bool) -> Result<()> {
    ctx.step("enable-service", || {
        if systemd::active(ctx, UNIT) && !changed {
            return Ok(Outcome::Skipped);
        }

        systemd::enable(ctx, UNIT)?;
        systemd::restart(ctx, UNIT)?;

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

/// The passwords go on psql's stdin: an argv would show them in ps.
fn create_roles(ctx: &Context, rotated: bool) -> Result<()> {
    ctx.step("create-roles", || {
        if !rotated && roles_exist(ctx) {
            return Ok(Outcome::Skipped);
        }

        let sql = render_roles(&app_role(ctx), &remote_role(ctx), &ctx.secret("app_password"), &ctx.secret("remote_password"));
        if let Err(error) = psql(ctx, &["psql", "-v", "ON_ERROR_STOP=1", "--quiet", "--no-psqlrc"], &sql) {
            return Err(t!("modules.postgres.roles_refused", UNIT, error.to_string()).into());
        }

        Ok(Outcome::Done)
    })
}

/// template1 is the model of every database created afterwards, dumps included.
fn install_extensions(ctx: &Context) -> Result<()> {
    ctx.step("install-extensions", || {
        if count(ctx, "template1", COUNT_EXTENSIONS) == EXTENSIONS.len().to_string() {
            return Ok(Outcome::Skipped);
        }

        for extension in EXTENSIONS {
            let statement = format!(r#"CREATE EXTENSION IF NOT EXISTS "{extension}""#);
            psql(ctx, &["psql", "--dbname=template1", "-c", &statement], "")?;
        }

        Ok(Outcome::Done)
    })
}

/// ~dev is closed to the postgres account, so root opens the dump on its stdin.
fn import_dumps(ctx: &Context, only: String, into: String, force: bool) -> Result<Vec<String>> {
    // An export carries its owners and replaces what the database holds; a dump from elsewhere names roles unknown here.
    let restore = if into.is_empty() { vec!["--no-owner"] } else { vec!["--clean", "--if-exists"] };

    let load = |dump: &File| -> Result<()> {
        create_database(ctx, &dump.database)?;

        let target = format!("--dbname={}", dump.database);
        let argv = if dump.path.ends_with(".dump") {
            [vec!["pg_restore"], restore.clone(), vec![target.as_str()]].concat().into_iter().map(String::from).collect()
        } else {
            ["psql", "-v", "ON_ERROR_STOP=1", &target].map(String::from).to_vec()
        };

        sys::exec(
            ctx,
            Command { user: "postgres".into(), dir: DATA_HOME.into(), argv, stdin_path: dump.path.clone(), ..Command::default() },
        )?;

        Ok(())
    };

    let options = Options {
        patterns: ["*.sql", "*.sql.gz", "*.dump"].map(String::from).to_vec(),
        native_gzip: false,
        only,
        into,
        force,
        load: Box::new(load),
    };

    dumps::import(ctx, &options)
}

fn create_database(ctx: &Context, name: &str) -> Result<()> {
    if count(ctx, DEFAULT_DATABASE, &format!("SELECT 1 FROM pg_database WHERE datname = '{name}'")) == "1" {
        return Ok(());
    }

    psql(ctx, &["createdb", &format!("--owner={}", app_role(ctx)), name], "")?;

    Ok(())
}

pub fn url(ctx: &Context, name: &str) -> Result<String> {
    require_installed(ctx)?;

    Ok(format!("postgresql://{}@{LOOPBACK}:{}/{}", remote_role(ctx), port(ctx), database(name)))
}

pub fn shell(ctx: &Context, name: &str) -> Result<String> {
    require_installed(ctx)?;

    Ok(format!("sudo -u postgres psql {}", database(name)))
}

/// pg_dump runs as root, so it connects on the loopback as the app role rather than on the socket as postgres.
pub fn dump(ctx: &Context, name: &str) -> Result<(String, i64)> {
    require_installed(ctx)?;

    let argv = [
        "pg_dump".to_string(),
        "--format=custom".to_string(),
        format!("--host={LOOPBACK}"),
        format!("--port={}", port(ctx)),
        format!("--username={}", app_role(ctx)),
        "--no-password".to_string(),
        database(name).to_string(),
    ]
    .to_vec();

    dumps::write(ctx, database(name), ".dump", |out| {
        let env = vec![format!("PGPASSWORD={}", ctx.secret("app_password"))];
        sys::exec(ctx, Command { argv, env, output: Some(out), ..Command::default() })?;

        Ok(())
    })
}

pub fn import(ctx: &Context, name: &str, into: &str) -> Result<Vec<String>> {
    require_installed(ctx)?;

    import_dumps(ctx, name.to_string(), into.to_string(), !name.is_empty())
}

/// The app role, never the superuser: COPY … TO PROGRAM would hand the caller the postgres account.
pub fn query(ctx: &Context, name: &str, statement: &str) -> Result<QueryResult> {
    require_installed(ctx)?;

    Ok(query::run(
        ctx,
        Client {
            argv: vec![
                "psql".into(),
                "--no-psqlrc".into(),
                "--no-password".into(),
                "--pset=pager=off".into(),
                "--set=ON_ERROR_STOP=1".into(),
                format!("--host={LOOPBACK}"),
                format!("--port={}", port(ctx)),
                format!("--username={}", app_role(ctx)),
                format!("--dbname={}", database(name)),
            ],
            stdin: statement.to_string(),
            env: vec![
                format!("PGPASSWORD={}", ctx.secret("app_password")),
                format!("PGOPTIONS=-c statement_timeout={}", query::timeout().as_millis()),
            ],
        },
    ))
}

pub(super) fn require_installed(ctx: &Context) -> Result<()> {
    if !apt::installed(ctx, &pkg(ctx)) {
        return Err(not_installed(ID, "PostgreSQL").into());
    }

    Ok(())
}

pub(super) fn psql(ctx: &Context, argv: &[&str], stdin: &str) -> Result<String> {
    let out =
        sys::exec(ctx, Command { user: "postgres".into(), dir: DATA_HOME.into(), stdin: stdin.as_bytes().to_vec(), ..Command::new(argv) })?;

    Ok(out.stdout)
}

pub(super) fn count(ctx: &Context, database: &str, query: &str) -> String {
    psql(ctx, &["psql", &format!("--dbname={database}"), "-tAc", query], "").map(|out| out.trim().to_string()).unwrap_or_default()
}

fn roles_exist(ctx: &Context) -> bool {
    let query = format!("SELECT count(*) FROM pg_roles WHERE rolname IN ('{}', '{}')", app_role(ctx), remote_role(ctx));

    count(ctx, DEFAULT_DATABASE, &query) == "2"
}

fn version(ctx: &Context) -> String {
    let chosen = ctx.string("version").trim().to_string();
    if chosen.is_empty() || !VERSION_PATTERN.is_match(&chosen) {
        return DEFAULT_VERSION.to_string();
    }

    chosen
}

fn pkg(ctx: &Context) -> String {
    format!("postgresql-{}", version(ctx))
}

fn cluster_dir(ctx: &Context) -> String {
    format!("/etc/postgresql/{}/main", version(ctx))
}

fn conf_path(ctx: &Context) -> String {
    format!("{}/conf.d/99-pupitre.conf", cluster_dir(ctx))
}

fn hba_path(ctx: &Context) -> String {
    format!("{}/pg_hba.conf", cluster_dir(ctx))
}

fn port(ctx: &Context) -> i64 {
    match ctx.int("port") {
        chosen if chosen > 0 => chosen,
        _ => DEFAULT_PORT,
    }
}

pub(super) fn app_role(ctx: &Context) -> String {
    role_or(ctx, "app_role", DEFAULT_APP_ROLE)
}

fn remote_role(ctx: &Context) -> String {
    role_or(ctx, "remote_role", DEFAULT_REMOTE_ROLE)
}

/// A role name reaches SQL as an identifier, hence the strict pattern.
fn role_or(ctx: &Context, key: &str, fallback: &str) -> String {
    let chosen = ctx.string(key).trim().to_string();
    if chosen.is_empty() || !ROLE_PATTERN.is_match(&chosen) {
        return fallback.to_string();
    }

    chosen
}

fn database(name: &str) -> &str {
    if name.is_empty() { DEFAULT_DATABASE } else { name }
}

pub(super) fn repository(release: &str) -> String {
    format!("deb [signed-by={KEYRING_PATH}] https://apt.postgresql.org/pub/repos/apt {release}-pgdg main\n")
}

pub(super) fn render_config(port: i64, buffers: &str) -> String {
    format!("listen_addresses = '127.0.0.1'\nport = {port}\nshared_buffers = {buffers}\npassword_encryption = scram-sha-256\n")
}

fn render_roles(app_role: &str, remote_role: &str, app: &str, remote: &str) -> String {
    [
        "DO $do$".to_string(),
        "BEGIN".to_string(),
        format!(r#"  IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = '{app_role}') THEN CREATE ROLE "{app_role}" LOGIN CREATEDB; END IF;"#),
        format!(r#"  IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = '{remote_role}') THEN CREATE ROLE "{remote_role}" LOGIN CREATEDB; END IF;"#),
        "END".to_string(),
        "$do$;".to_string(),
        format!(r#"ALTER ROLE "{app_role}" WITH LOGIN CREATEDB PASSWORD '{}';"#, quote(app)),
        format!(r#"ALTER ROLE "{remote_role}" WITH LOGIN CREATEDB PASSWORD '{}';"#, quote(remote)),
        String::new(),
    ]
    .join("\n")
}

pub(super) fn quote(value: &str) -> String {
    value.replace('\'', "''")
}

/// Buffers above the machine's RAM get the cluster killed by the memory guard, which reads as a database that won't start.
fn shared_buffers(ctx: &Context) -> String {
    let chosen = ctx.string("shared_buffers").trim().to_string();
    if !chosen.is_empty() {
        return chosen;
    }

    let mb = (total_kb(ctx) / 1024 / BUFFER_DIVISOR).clamp(MIN_BUFFER_MB, MAX_BUFFER_MB);

    format!("{mb}MB")
}

fn total_kb(ctx: &Context) -> i64 {
    host::mem_total_kb(ctx).unwrap_or(FALLBACK_RAM_KB)
}
