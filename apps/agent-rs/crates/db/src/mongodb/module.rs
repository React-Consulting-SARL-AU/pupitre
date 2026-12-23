use std::cell::Cell;
use std::sync::LazyLock;
use std::thread;
use std::time::{Duration, Instant};

use contract::{FieldProblem, Manifest, PROBLEM_OPTIONS};
use gocompat::fmt::quote;
use i18n::t;
use modules::{Context, Outcome, Preflighter, Result, Status, not_installed, port_taken, problems};
use regex::Regex;
use sys::{Command, Output, apt, env, file, host, systemd};

use super::manifest::{ID, manifest};
use crate::dumps::{self, File, Options};
use crate::held::held;
use crate::query::{self, Client, QueryResult};

pub const DEFAULT_PORT: i64 = 27017;
pub const DEFAULT_VERSION: &str = "8.0";

pub(super) const PKG: &str = "mongodb-org";
pub(super) const UNIT: &str = "mongod";

pub(super) const CONF_PATH: &str = "/etc/mongod.conf";
pub(super) const MARKER_PATH: &str = "/var/lib/pupitre/mongodb-app-user";
const MARKER_DIR: &str = "/var/lib/pupitre";

const TOOLS_CONFIG_DIR: &str = "/etc/pupitre";
pub(super) const TOOLS_CONFIG_PATH: &str = "/etc/pupitre/mongodb-tools.yaml";

pub(super) const KEYRING_DIR: &str = "/etc/apt/keyrings";
pub(super) const LIST_DIR: &str = "/etc/apt/sources.list.d";
const LIST_PREFIX: &str = "mongodb-org-";

pub(super) const DEFAULT_APP_USER: &str = "app";
pub(super) const AUTH_DATABASE: &str = "admin";
pub(super) const LOOPBACK: &str = "127.0.0.1";
const DEFAULT_DATABASE: &str = "admin";

pub(super) const APP_PASSWORD_KEY: &str = "MONGODB_APP_PASSWORD";
pub(super) const QUERY_PASSWORD_KEY: &str = "PUPITRE_MONGODB_PASSWORD";

pub(super) const USER_READY: &str = "pupitre-user-ready";

const CACHE_DIVISOR: i64 = 4;
const MIN_CACHE_MB: i64 = 256;
const MAX_CACHE_MB: i64 = 8192;
const FALLBACK_RAM_KB: i64 = 2 * 1024 * 1024;

/// Removing the mongodb-org metapackage alone leaves the server installed.
pub(super) const PARTS: [&str; 9] = [
    PKG,
    "mongodb-org-database",
    "mongodb-org-server",
    "mongodb-org-mongos",
    "mongodb-org-tools",
    "mongodb-org-database-tools-extra",
    "mongodb-org-shell",
    "mongodb-mongosh",
    "mongodb-database-tools",
];

/// A list naming a release repo.mongodb.org does not serve answers 404 and breaks apt.
pub(super) const PUBLISHED: [(&str, &[&str]); 2] = [("8.0", &["jammy", "noble"]), ("7.0", &["jammy"])];

static VERSION_PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9]{1,2}\.[0-9]$").unwrap_or_else(|error| panic!("{error}")));
static USER_PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z][a-z0-9_]{0,63}$").unwrap_or_else(|error| panic!("{error}")));

/// The fake never opens a port, so tests keep the mongod wait off unless one exercises it.
const DEFAULT_START_WAIT: Duration = if cfg!(test) { Duration::ZERO } else { Duration::from_secs(30) };

thread_local! {
    pub(super) static START_WAIT: Cell<Duration> = const { Cell::new(DEFAULT_START_WAIT) };
    pub(super) static START_POLL: Cell<Duration> = const { Cell::new(Duration::from_millis(250)) };
}

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn preflighter(&self) -> Option<&dyn Preflighter> {
        Some(self)
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !apt::installed(ctx, PKG) {
            return Ok(Status::default());
        }

        let version = apt::version(ctx, PKG)?;

        Ok(Status { installed: true, version, configured: file::exists(ctx, CONF_PATH), ..Status::default() })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        ctx.step("add-repository", || {
            if let Some(problem) = unpublished(ctx) {
                return Err(problem.message.into());
            }

            let list = repository(&version(ctx), &host::codename(ctx));
            if file::exists(ctx, &keyring_path(ctx)) && file::same(ctx, &list_path(ctx), list.as_bytes()) {
                return Ok(Outcome::Skipped);
            }

            ctx.sys().mkdir_all(KEYRING_DIR, 0o755)?;
            apt::download_key(ctx, &key_url(ctx), &keyring_path(ctx))?;
            file::write_atomic(ctx, &list_path(ctx), list.as_bytes(), 0o644)?;
            drop_other_lists(ctx)?;
            apt::refresh_added(ctx, &list_path(ctx), &[keyring_path(ctx)])?;

            Ok(Outcome::Done)
        })?;

        ctx.step("install-package", || {
            if apt::installed(ctx, PKG) {
                return Ok(Outcome::Skipped);
            }

            apt::install(ctx, &[PKG])?;

            Ok(Outcome::Done)
        })
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        let changed = write_config(ctx)?;

        restart(ctx, changed)?;

        // The user takes the new password before the env does, so a replay after a crash still signs in with the old one.
        let previous = env::get(ctx, APP_PASSWORD_KEY)?.unwrap_or_default();

        create_app_user(ctx, &previous)?;
        store_password(ctx)?;

        import_dumps(ctx, String::new(), String::new(), false)?;

        Ok(())
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        ctx.step("upgrade-package", || {
            if !apt::upgrade(ctx, PKG)? {
                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })?;

        self.configure(ctx)
    }

    /// The data in /var/lib/mongodb and the dumps belong to the client.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        ctx.step("stop-service", || {
            if !systemd::active(ctx, UNIT) {
                return Ok(Outcome::Skipped);
            }

            systemd::disable(ctx, UNIT)?;

            Ok(Outcome::Done)
        })?;

        ctx.step("remove-package", || {
            let installed = installed_parts(ctx);
            if installed.is_empty() {
                return Ok(Outcome::Skipped);
            }

            apt::remove(ctx, &installed)?;

            Ok(Outcome::Done)
        })?;

        ctx.step("remove-config", || {
            let mut removed = false;

            let paths = [CONF_PATH.to_string(), MARKER_PATH.to_string()].into_iter().chain(repository_files(ctx));
            for path in paths {
                removed = file::remove(ctx, &path)? || removed;
            }

            if !removed {
                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })?;

        ctx.step("forget-password", || {
            if !env::unset(ctx, APP_PASSWORD_KEY)? {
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
            credentials: [(t!("module.db.mongodb.app_user.label"), APP_PASSWORD_KEY.to_string())].into(),
            ..status
        })
    }
}

impl Preflighter for Module {
    fn preflight(&self, ctx: &Context) -> Vec<FieldProblem> {
        problems([port_taken(ctx, "port"), unpublished(ctx), major_changed(ctx)])
    }
}

fn published(major: &str, release: &str) -> bool {
    PUBLISHED.iter().any(|(served, releases)| *served == major && releases.contains(&release))
}

fn unpublished(ctx: &Context) -> Option<FieldProblem> {
    let (major, release) = (version(ctx), host::codename(ctx));
    if published(&major, &release) {
        return None;
    }

    Some(FieldProblem {
        module: ID.into(),
        field: "version".into(),
        code: PROBLEM_OPTIONS.into(),
        expected: served_on(&release).join(", "),
        message: unpublished_message(&major, &release),
    })
}

fn unpublished_message(major: &str, release: &str) -> String {
    let served = served_on(release);
    if served.is_empty() {
        return t!("field.mongodb.version.unsupported", release);
    }

    t!("field.mongodb.version.unpublished", major, release, served.join(", "))
}

fn served_on(release: &str) -> Vec<String> {
    manifest()
        .fields
        .into_iter()
        .filter(|field| field.key == "version")
        .flat_map(|field| field.options.unwrap_or_default())
        .filter(|major| published(major, release))
        .collect()
}

/// A new major refuses the old one's files until the client raises featureCompatibilityVersion by hand.
fn major_changed(ctx: &Context) -> Option<FieldProblem> {
    let held = held(ctx, "version")?;
    if held == version(ctx) || !apt::installed(ctx, PKG) {
        return None;
    }

    Some(FieldProblem {
        module: ID.into(),
        field: "version".into(),
        code: PROBLEM_OPTIONS.into(),
        message: t!("field.mongodb.version.held", held.as_str(), version(ctx)),
        ..FieldProblem::default()
    })
}

/// The list of another major left beside the chosen one would take the next upgrade across it.
fn drop_other_lists(ctx: &Context) -> Result<()> {
    let Ok(entries) = ctx.sys().read_dir(LIST_DIR) else {
        return Ok(());
    };

    for entry in entries {
        let path = format!("{LIST_DIR}/{}", entry.name);
        if entry.dir || !is_list(&entry.name) || path == list_path(ctx) {
            continue;
        }

        file::remove(ctx, &path)?;
    }

    Ok(())
}

fn is_list(name: &str) -> bool {
    name.strip_prefix(LIST_PREFIX).is_some_and(|other| other.ends_with(".list"))
}

fn write_config(ctx: &Context) -> Result<bool> {
    let mut changed = false;

    let content = render_config(port(ctx), &cache_size_gb(ctx));

    ctx.step("write-config", || {
        if file::same(ctx, CONF_PATH, content.as_bytes()) {
            return Ok(Outcome::Skipped);
        }

        changed = true;
        file::write_atomic(ctx, CONF_PATH, content.as_bytes(), 0o644)?;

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

fn store_password(ctx: &Context) -> Result<()> {
    ctx.step("store-password", || {
        if !env::set(ctx, APP_PASSWORD_KEY, &ctx.secret("app_password"))? {
            return Ok(Outcome::Skipped);
        }

        Ok(Outcome::Done)
    })
}

/// The script goes on mongosh's stdin: an argv would show the password in ps.
fn create_app_user(ctx: &Context, previous: &str) -> Result<()> {
    ctx.step("create-app-user", || {
        if previous == ctx.secret("app_password") && file::same(ctx, MARKER_PATH, marker(ctx).as_bytes()) {
            return Ok(Outcome::Skipped);
        }

        let script = render_user(&app_user(ctx), previous, &ctx.secret("app_password"));
        let argv = ["mongosh", "--quiet", "--host", LOOPBACK, "--port", &port(ctx).to_string()].map(String::from).to_vec();

        let out =
            until_connected(|| sys::exec(ctx, Command { argv: argv.clone(), stdin: script.clone().into_bytes(), ..Command::default() }))
                .map_err(|error| t!("modules.mongodb.user_refused", UNIT, error.to_string()))?;

        if !out.stdout.contains(USER_READY) {
            return Err(t!("modules.mongodb.user_refused", UNIT, last_line(&out.stdout)).into());
        }

        ctx.sys().mkdir_all(MARKER_DIR, 0o755)?;
        file::write_atomic(ctx, MARKER_PATH, marker(ctx).as_bytes(), 0o600)?;

        Ok(Outcome::Done)
    })
}

fn import_dumps(ctx: &Context, only: String, into: String, force: bool) -> Result<Vec<String>> {
    let replaces = !into.is_empty();

    let load = |dump: &File| -> Result<()> {
        with_credentials(ctx, |credentials| {
            let mut argv = vec!["mongorestore".to_string()];
            argv.extend(credentials);
            argv.push("--archive".into());

            if dump.gzip {
                argv.push("--gzip".into());
            }

            if replaces {
                argv.push("--drop".into());
            }

            sys::exec(ctx, Command { argv, stdin_path: dump.path.clone(), ..Command::default() })?;

            Ok(())
        })
    };

    let options =
        Options { patterns: vec!["*.archive".into(), "*.archive.gz".into()], native_gzip: true, only, into, force, load: Box::new(load) };

    dumps::import(ctx, &options)
}

fn installed_parts(ctx: &Context) -> Vec<&'static str> {
    PARTS.into_iter().filter(|part| apt::installed(ctx, part)).collect()
}

/// Every major's list and key: a list left behind is read at every later apt-get update.
fn repository_files(ctx: &Context) -> Vec<String> {
    let lists = ctx.sys().read_dir(LIST_DIR).unwrap_or_default();

    lists
        .into_iter()
        .filter(|entry| !entry.dir && is_list(&entry.name))
        .map(|entry| format!("{LIST_DIR}/{}", entry.name))
        .chain(PUBLISHED.iter().map(|(major, _)| keyring_path_of(major)))
        .collect()
}

pub fn url(ctx: &Context, name: &str) -> Result<String> {
    require_installed(ctx)?;

    Ok(format!("mongodb://{}@{LOOPBACK}:{}/{}?authSource={AUTH_DATABASE}", app_user(ctx), port(ctx), database(name)))
}

/// mongosh prompts for the password itself, so a URL without one can be shown.
pub fn shell(ctx: &Context, name: &str) -> Result<String> {
    Ok(format!("mongosh {}", url(ctx, name)?))
}

pub fn dump(ctx: &Context, name: &str) -> Result<(String, i64)> {
    require_installed(ctx)?;

    dumps::write(ctx, database(name), ".archive.gz", |out| {
        with_credentials(ctx, |credentials| {
            let mut argv = vec!["mongodump".to_string()];
            argv.extend(credentials);
            argv.extend([format!("--db={}", database(name)), "--archive".into(), "--gzip".into()]);

            sys::exec(ctx, Command { argv, output: Some(out), ..Command::default() })?;

            Ok(())
        })
    })
}

pub fn import(ctx: &Context, name: &str, into: &str) -> Result<Vec<String>> {
    require_installed(ctx)?;

    import_dumps(ctx, name.to_string(), into.to_string(), !name.is_empty())
}

/// mongosh reads a script only from argv or a file, so the password rides the environment and a first --eval signs in with it:
/// the statement's own --eval then reports its errors at its own lines.
pub fn query(ctx: &Context, name: &str, statement: &str) -> Result<QueryResult> {
    require_installed(ctx)?;

    let sign_in = format!(r#"db.getSiblingDB("{AUTH_DATABASE}").auth({}, process.env.{QUERY_PASSWORD_KEY});"#, quote(&app_user(ctx)));

    Ok(query::run(
        ctx,
        Client {
            argv: vec![
                "mongosh".into(),
                "--quiet".into(),
                "--norc".into(),
                format!("mongodb://{LOOPBACK}:{}/{}", port(ctx), database(name)),
                "--eval".into(),
                sign_in,
                "--eval".into(),
                statement.to_string(),
            ],
            env: vec![format!("{QUERY_PASSWORD_KEY}={}", ctx.secret("app_password"))],
            ..Client::default()
        },
    ))
}

pub(super) fn require_installed(ctx: &Context) -> Result<()> {
    if !apt::installed(ctx, PKG) {
        return Err(not_installed(ID, "MongoDB").into());
    }

    Ok(())
}

/// A root-only --config file living for one command keeps the password out of an argv ps shows.
pub(super) fn with_credentials<T>(ctx: &Context, run: impl FnOnce(Vec<String>) -> Result<T>) -> Result<T> {
    ctx.sys().mkdir_all(TOOLS_CONFIG_DIR, 0o700)?;

    let content = format!("password: {}\n", quote(&ctx.secret("app_password")));
    file::write_atomic(ctx, TOOLS_CONFIG_PATH, content.as_bytes(), 0o600)?;

    let result = run(vec![
        format!("--config={TOOLS_CONFIG_PATH}"),
        format!("--host={LOOPBACK}"),
        format!("--port={}", port(ctx)),
        format!("--username={}", app_user(ctx)),
        format!("--authenticationDatabase={AUTH_DATABASE}"),
    ]);

    let _ = file::remove(ctx, TOOLS_CONFIG_PATH);

    result
}

fn database(name: &str) -> &str {
    if name.is_empty() { DEFAULT_DATABASE } else { name }
}

pub(super) fn repository(version: &str, codename: &str) -> String {
    format!(
        "deb [ arch=amd64,arm64 signed-by={} ] https://repo.mongodb.org/apt/ubuntu {codename}/mongodb-org/{version} multiverse\n",
        keyring_path_of(version)
    )
}

fn version(ctx: &Context) -> String {
    let chosen = ctx.string("version").trim().to_string();
    if chosen.is_empty() || !VERSION_PATTERN.is_match(&chosen) {
        return DEFAULT_VERSION.to_string();
    }

    chosen
}

pub(super) fn keyring_path_of(version: &str) -> String {
    format!("{KEYRING_DIR}/mongodb-{version}.asc")
}

fn keyring_path(ctx: &Context) -> String {
    keyring_path_of(&version(ctx))
}

fn key_url(ctx: &Context) -> String {
    format!("https://www.mongodb.org/static/pgp/server-{}.asc", version(ctx))
}

fn list_path(ctx: &Context) -> String {
    format!("{LIST_DIR}/{LIST_PREFIX}{}.list", version(ctx))
}

pub(super) fn port(ctx: &Context) -> i64 {
    match ctx.int("port") {
        chosen if chosen > 0 => chosen,
        _ => DEFAULT_PORT,
    }
}

/// The name reaches the mongosh script as an identifier, hence the strict pattern.
pub(super) fn app_user(ctx: &Context) -> String {
    let chosen = ctx.string("app_user").trim().to_string();
    if chosen.is_empty() || !USER_PATTERN.is_match(&chosen) {
        return DEFAULT_APP_USER.to_string();
    }

    chosen
}

/// Renaming the app user changes the marker, which makes the step run again.
fn marker(ctx: &Context) -> String {
    format!("{}\n", app_user(ctx))
}

pub(super) fn render_config(port: i64, cache_gb: &str) -> String {
    format!(
        "storage:
  dbPath: /var/lib/mongodb
  wiredTiger:
    engineConfig:
      cacheSizeGB: {cache_gb}
systemLog:
  destination: file
  logAppend: true
  path: /var/log/mongodb/mongod.log
net:
  port: {port}
  bindIp: 127.0.0.1
security:
  authorization: enabled
"
    )
}

/// Left alone WiredTiger takes half the RAM, starving the projects that share the server.
fn cache_size_gb(ctx: &Context) -> String {
    let chosen = ctx.int("cache_mb");
    let mb = if chosen > 0 { chosen } else { total_kb(ctx) / 1024 / CACHE_DIVISOR };
    let mb = mb.clamp(MIN_CACHE_MB, MAX_CACHE_MB);

    format!("{}", (mb as f64 / 1024.0 * 100.0).round() / 100.0)
}

fn total_kb(ctx: &Context) -> i64 {
    host::mem_total_kb(ctx).unwrap_or(FALLBACK_RAM_KB)
}

/// mongosh's REPL exits 0 on an uncaught error, so the script ends on a word the step reads back.
pub(super) fn render_user(app_user: &str, previous: &str, password: &str) -> String {
    let mut sign_in = format!(r#"try {{ admin.auth("{app_user}", password); }} catch (error) {{}}"#);

    // A rotation signs in with the previous password; a replay whose rotation already went through falls back on the new.
    if !previous.is_empty() && previous != password {
        sign_in = format!(r#"try {{ admin.auth("{app_user}", {}); }} catch (error) {{ {sign_in} }}"#, quote(previous));
    }

    [
        format!(r#"const admin = db.getSiblingDB("{AUTH_DATABASE}");"#),
        format!("const password = {};", quote(password)),
        sign_in,
        "let existing = null;".to_string(),
        // The localhost exception refuses usersInfo until the first user exists: a refused getUser means no user yet.
        format!(r#"try {{ existing = admin.getUser("{app_user}"); }} catch (error) {{ existing = null; }}"#),
        "if (existing) {".to_string(),
        format!(r#"  admin.changeUserPassword("{app_user}", password);"#),
        "} else {".to_string(),
        format!(r#"  admin.createUser({{ user: "{app_user}", pwd: password, roles: [{{ role: "root", db: "{AUTH_DATABASE}" }}] }});"#),
        "}".to_string(),
        format!(r#"print("{USER_READY}");"#),
        String::new(),
    ]
    .join("\n")
}

/// mongod opens its port seconds after systemd says it started: a refused connection is retried up to the start wait.
fn until_connected(mut run: impl FnMut() -> sys::Result<Output>) -> sys::Result<Output> {
    let deadline = Instant::now() + START_WAIT.get();

    loop {
        let answer = run();

        match &answer {
            Err(error) if error.to_string().contains("ECONNREFUSED") && Instant::now() < deadline => thread::sleep(START_POLL.get()),
            _ => return answer,
        }
    }
}

pub(super) fn last_line(out: &str) -> String {
    out.trim().rsplit('\n').next().unwrap_or_default().trim().to_string()
}
