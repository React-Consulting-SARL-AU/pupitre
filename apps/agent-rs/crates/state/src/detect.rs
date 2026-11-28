use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use contract::{DetectedProcess, ErrorCode, ProjectDetect};
use gocompat::json::RawValue;
use i18n::t;
use regex::Regex;
use serde::Deserialize;
use sys::{Command, Output, user};

use crate::git::{clone_fix, git_env};
use crate::monorepo::unique_label;
use crate::{Reader, Result, bad};

const ANYWHERE: &str = "/";

const CLONE_TIMEOUT: Duration = Duration::from_secs(2 * 60);

const STALE_MINUTES: &str = "+60";

static PORT_FLAG: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"(?:--port[= ]|-p )(\d{2,5})"));
static RUNS_SCRIPT: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"^(?:bun|pnpm|npm|yarn)(?: run)? ([\w:.-]+)$"));
static HOST_FLAG: LazyLock<Regex> =
    LazyLock::new(|| gocompat::regex::must(r"--host[= ]((?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)+localhost)(?:\s|$)"));
static VITE_SERVER: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"port\s*:\s*(\d{2,5})"));

static YAML_SERVER_PORT: LazyLock<Regex> =
    LazyLock::new(|| gocompat::regex::must(r#"(?m)^server:\s*\n(?:[ \t]+.*\n)*?[ \t]+port:\s*['"]?(\d{2,5})"#));
static PROPERTIES_SERVER_PORT: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"(?m)^\s*server\.port\s*[=:]\s*(\d{2,5})"));

const SERVER_CONFIGS: [&str; 3] =
    ["grails-app/conf/application.yml", "src/main/resources/application.yml", "src/main/resources/application.properties"];

const START_SCRIPTS: [&str; 3] = ["dev", "start", "serve"];

const MAX_SCRIPT_HOPS: usize = 5;

/// Manifests weigh a few KB; bigger blobs (lockfiles, assets, bundles) say nothing a detection reads.
const MANIFEST_BLOB_LIMIT: usize = 65536;

/// A workspace member sits at most two folders down: apps/web/package.json.
const MANIFEST_DEPTH: usize = 3;

/// Only these are checked out from a detection clone; the rest of the repository is never written.
const MANIFEST_NAMES: [&str; 19] = [
    "package.json",
    "turbo.json",
    "pnpm-workspace.yaml",
    "vite.config.ts",
    "vite.config.js",
    "vite.config.mts",
    "vite.config.mjs",
    "bun.lock",
    "bun.lockb",
    "pnpm-lock.yaml",
    "package-lock.json",
    "npm-shrinkwrap.json",
    "yarn.lock",
    "pyproject.toml",
    "gradlew",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
];

/// Spring Boot or Grails makes a Gradle build a server one runs; an Android app has neither.
static BOOTABLE: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"org\.springframework\.boot|spring-boot|org\.grails|grails-"));

/// Matches include 'client', 'server' as well as include(":app").
static GRADLE_INCLUDES: LazyLock<Regex> =
    LazyLock::new(|| gocompat::regex::must(r#"(?m)^\s*include\s*\(?\s*((?:['"][^'"]+['"]\s*,?\s*)+)\)?"#));

static QUOTED: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r#"['"]([^'"]+)['"]"#));

const SKIPPED_FOLDERS: [&str; 5] = ["node_modules", "build", "dist", "target", "vendor"];

const ROOT_ID: &str = "app";

#[derive(Clone, Default)]
pub struct DetectOptions {
    pub cache: String,
    pub name: Option<Arc<dyn Fn() -> String + Send + Sync>>,
}

pub(crate) struct Detect {
    pub cache: String,
    pub name: Arc<dyn Fn() -> String + Send + Sync>,
}

impl DetectOptions {
    pub(crate) fn resolved(self, owner: &str) -> Detect {
        let cache = if self.cache.is_empty() { format!("{}/.cache/pupitre/detect", sys::user::home(owner)) } else { self.cache };

        Detect { cache, name: self.name.unwrap_or_else(|| Arc::new(random_name)) }
    }
}

fn random_name() -> String {
    let mut buffer = [0u8; 8];

    match std::fs::File::open("/dev/urandom").and_then(|mut source| source.read_exact(&mut buffer)) {
        Ok(()) => buffer.iter().map(|byte| format!("{byte:02x}")).collect(),
        Err(_) => {
            let nanos = time::OffsetDateTime::now_utc().unix_timestamp_nanos() as i64;

            if nanos < 0 { format!("-{:x}", nanos.unsigned_abs()) } else { format!("{nanos:x}") }
        }
    }
}

type Taken = BTreeSet<i64>;
type Labels = BTreeSet<String>;

impl Reader {
    /// Reads a folder already on the server, or a shallow clone that leaves nothing behind.
    pub fn detect(&self, repo: &str, dir: &str, branch: &str) -> Result<ProjectDetect> {
        match (repo.is_empty(), dir.is_empty()) {
            (false, false) => Err(bad(t!("state.detect.bothSources"), t!("state.detect.source.fix"))),
            (_, false) => self.detect_dir(dir),
            (false, true) => self.detect_repo(repo, branch),
            (true, true) => Err(bad(t!("state.detect.noSource"), t!("state.detect.source.fix"))),
        }
    }

    fn detect_dir(&self, dir: &str) -> Result<ProjectDetect> {
        let projects = self.projects_root();

        let root = registry::under(&projects, dir);
        if root.is_empty() {
            return Err(bad(t!("state.dir.outside", dir), t!("state.dir.outside.fix")));
        }

        let files = self.sources_in(&projects, &below(&projects, &root));
        if !files.exists(".") {
            return Err(bad(t!("state.dir.absent", dir), t!("state.dir.absent.fix")));
        }

        Ok(self.read(&files))
    }

    /// The clone lands in the projects user's cache, never the projects root: a half-clone must not pass for a project.
    fn detect_repo(&self, repo: &str, branch: &str) -> Result<ProjectDetect> {
        if repo.starts_with('-') {
            return Err(bad(t!("state.repo.invalid", repo), t!("state.repo.invalid.fix")));
        }

        if !branch.is_empty() && !registry::BRANCH.is_match(branch) {
            return Err(bad(t!("registry.branch.invalid", branch), t!("registry.branch.invalid.fix")));
        }

        let cache = &self.options.detect;
        let name = (cache.name)();
        let target = format!("{}/{name}", cache.cache);

        self.sweep(&cache.cache);

        let detected = self.clone_and_read(repo, branch, &target, &name);
        self.discard(&target);

        detected
    }

    fn clone_and_read(&self, repo: &str, branch: &str, target: &str, name: &str) -> Result<ProjectDetect> {
        let failed = |out: Output| -> modules::Error {
            protocol::Error::new(ErrorCode::Internal, t!("state.clone.failed", repo)).with_fix(clone_fix(&out)).into()
        };

        self.clone_shallow(repo, branch, target).map_err(|error| failed(output_of(&error)))?;
        self.materialize(target).map_err(failed)?;

        Ok(self.read(&self.sources_in(&self.options.detect.cache, name)))
    }

    /// Reads stay inside root, never through a link leaving it: dev writes the repository, root reads it.
    fn sources_in(&self, root: &str, dir: &str) -> Sources<'_> {
        Sources { ctx: self.ctx(), root: root.to_string(), dir: dir.to_string() }
    }

    /// Trees and small blobs in one pack, no working tree: an asset-heavy repository costs no more than an empty one.
    fn clone_shallow(&self, repo: &str, branch: &str, target: &str) -> sys::Result<Output> {
        let mut argv: Vec<String> = ["git", "clone", "--depth", "1", "--no-tags", "--quiet"].map(str::to_string).to_vec();
        argv.push(format!("--filter=blob:limit={MANIFEST_BLOB_LIMIT}"));
        argv.push("--no-checkout".to_string());

        if !branch.is_empty() {
            argv.extend(["--branch".to_string(), branch.to_string()]);
        }

        argv.extend(["--".to_string(), repo.to_string(), target.to_string()]);

        // git creates the target's leading folders itself, so the commands only need a directory every machine has.
        self.git_detect(ANYWHERE, argv)
    }

    fn materialize(&self, target: &str) -> std::result::Result<Output, Output> {
        let listed = self.git_detect(target, ["git", "ls-tree", "-r", "--name-only", "HEAD"].map(str::to_string).to_vec());
        let listed = listed.map_err(|error| output_of(&error))?;

        let wanted = manifests_among(listed.stdout.split('\n'));
        if wanted.is_empty() {
            return Ok(listed);
        }

        let mut argv: Vec<String> = ["git", "checkout", "--quiet", "HEAD", "--"].map(str::to_string).to_vec();
        argv.extend(wanted);

        self.git_detect(target, argv).map_err(|error| output_of(&error))
    }

    /// The clone's timeout also covers the checkout, which may still fetch a manifest the pack left out.
    fn git_detect(&self, dir: &str, argv: Vec<String>) -> sys::Result<Output> {
        let owner = self.options.tmux.resolved().user;

        self.ctx().sys().run(Command {
            user: owner.clone(),
            dir: dir.to_string(),
            argv,
            env: git_env(&owner),
            timeout: Some(CLONE_TIMEOUT),
            ..Command::default()
        })
    }

    fn discard(&self, target: &str) {
        let owner = self.options.tmux.resolved().user;

        if let Err(error) =
            user::run_with(self.ctx(), &owner, user::Input { dir: ANYWHERE.to_string(), ..user::Input::default() }, &["rm", "-rf", target])
        {
            self.ctx().log(&format!("detection: {target} could not be erased: {error}"));
        }
    }

    /// Only clones left by an agent that died mid-detection: an hour far exceeds any clone in flight.
    fn sweep(&self, cache: &str) {
        let owner = self.options.tmux.resolved().user;

        let _ = user::run_with(
            self.ctx(),
            &owner,
            user::Input { dir: ANYWHERE.to_string(), ..user::Input::default() },
            &["find", cache, "-mindepth", "1", "-maxdepth", "1", "-mmin", STALE_MINUTES, "-exec", "rm", "-rf", "{}", "+"],
        );
    }

    /// A monorepo run from its root is the root alone, its workspaces being its routes.
    fn read(&self, files: &Sources) -> ProjectDetect {
        let mut taken = Taken::new();
        let mut ids = Labels::new();

        let manifest = files.package_json();
        let pkgmgr = detect_pkgmgr(files, &manifest);

        if let Some(mut detected) = self.monorepo(files, &manifest, &pkgmgr, &mut taken) {
            detected.id = unique_label(&id_of(&manifest, ROOT_ID), &mut ids);

            return ProjectDetect { processes: Some(vec![detected]) };
        }

        let mut processes = self.folder(files, registry::ROOT_DIR, ROOT_ID, &mut taken, &mut ids);

        for entry in files.members() {
            processes.extend(self.folder(&files.sub(&entry), &entry, &entry, &mut taken, &mut ids));
        }

        if processes.is_empty() {
            processes.push(self.single(files, &manifest, &pkgmgr, registry::ROOT_DIR, ROOT_ID, &mut taken, &mut ids));
        }

        ProjectDetect { processes: Some(processes) }
    }

    fn folder(&self, files: &Sources, dir: &str, fallback: &str, taken: &mut Taken, ids: &mut Labels) -> Vec<DetectedProcess> {
        let manifest = files.package_json();
        let pkgmgr = detect_pkgmgr(files, &manifest);

        if pkgmgr == "gradle" && files.exists("gradlew") {
            return self.gradle(files, dir, fallback, taken, ids);
        }

        if pkgmgr == "none" || (manifest.present && manifest.start_script().is_empty() && pkgmgr != "uv") {
            return Vec::new();
        }

        vec![self.single(files, &manifest, &pkgmgr, dir, fallback, taken, ids)]
    }

    #[allow(clippy::too_many_arguments)]
    fn single(
        &self,
        files: &Sources,
        manifest: &PackageJson,
        pkgmgr: &str,
        dir: &str,
        fallback: &str,
        taken: &mut Taken,
        ids: &mut Labels,
    ) -> DetectedProcess {
        let script = manifest.start_script();
        let line = manifest.resolved(script);
        let port = self.free_port(declared_port(files, &line), taken);
        taken.insert(port);

        DetectedProcess {
            id: unique_label(&id_of(manifest, fallback), ids),
            dir: dir.to_string(),
            pkgmgr: pkgmgr.to_string(),
            install: registry::install_command_of(pkgmgr).to_string(),
            cmd: start_command(pkgmgr, script, "", port),
            port_hint: port,
            host_hint: declared_host(&line),
            routes: Vec::new(),
        }
    }

    fn gradle(&self, files: &Sources, dir: &str, fallback: &str, taken: &mut Taken, ids: &mut Labels) -> Vec<DetectedProcess> {
        let mut processes = Vec::new();

        if files.bootable("") {
            let id = unique_label(fallback, ids);
            processes.push(self.gradle_process(files, dir, &id, "", taken));
        }

        for subproject in files.subprojects() {
            if !files.bootable(&subproject) {
                continue;
            }

            let id = unique_label(&subproject, ids);
            processes.push(self.gradle_process(files, dir, &id, &subproject, taken));
        }

        processes
    }

    fn gradle_process(&self, files: &Sources, dir: &str, id: &str, subproject: &str, taken: &mut Taken) -> DetectedProcess {
        let port = self.free_port(files.server_port(subproject), taken);
        taken.insert(port);

        DetectedProcess {
            id: id.to_string(),
            dir: dir.to_string(),
            pkgmgr: "gradle".to_string(),
            install: registry::install_command_of("gradle").to_string(),
            cmd: start_command("gradle", "", subproject, port),
            port_hint: port,
            ..DetectedProcess::default()
        }
    }

    pub(crate) fn free_port(&self, wanted: i64, taken: &Taken) -> i64 {
        let declared = self.registry();
        let mut busy = sys::net::listening(self.ctx()).0;

        if (1024..=registry::LAST_PORT).contains(&wanted)
            && !declared.ports().contains(&wanted)
            && !busy.contains(&wanted)
            && !taken.contains(&wanted)
        {
            return wanted;
        }

        busy.extend(taken.iter().copied());

        declared.free_port(wanted, &busy)
    }
}

fn output_of(error: &sys::Error) -> Output {
    error.output().cloned().unwrap_or_default()
}

fn manifests_among<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<String> {
    paths
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .filter(|path| {
            let name = path.rsplit_once('/').map_or(*path, |(_, name)| name);

            is_server_config(path) || (path.matches('/').count() < MANIFEST_DEPTH && MANIFEST_NAMES.contains(&name))
        })
        .map(str::to_string)
        .collect()
}

/// A server's configuration sits deeper than MANIFEST_DEPTH, under the build or one of its subprojects.
fn is_server_config(path: &str) -> bool {
    SERVER_CONFIGS.iter().any(|config| path == *config || path.ends_with(&format!("/{config}")))
}

pub(crate) fn below(root: &str, full: &str) -> String {
    let cleaned = sys::path::clean(root);
    let rest = full.strip_prefix(cleaned.as_str()).unwrap_or(full);

    rest.strip_prefix('/').unwrap_or(rest).to_string()
}

fn id_of(manifest: &PackageJson, fallback: &str) -> String {
    if manifest.name.is_empty() { fallback.to_string() } else { manifest.name.clone() }
}

pub(crate) fn declared_host(script: &str) -> String {
    HOST_FLAG.captures(script).map(|found| found[1].to_string()).unwrap_or_default()
}

pub(crate) struct Sources<'a> {
    ctx: &'a dyn sys::Context,
    root: String,
    dir: String,
}

impl Sources<'_> {
    fn at(&self, name: &str) -> String {
        sys::path::join(&[&self.dir, name])
    }

    pub(crate) fn sub(&self, name: &str) -> Sources<'_> {
        Sources { ctx: self.ctx, root: self.root.clone(), dir: self.at(name) }
    }

    pub(crate) fn exists(&self, name: &str) -> bool {
        self.ctx.sys().stat_in(&self.root, &self.at(name)).is_ok()
    }

    pub(crate) fn read(&self, name: &str) -> String {
        match self.ctx.sys().read_file_in(&self.root, &self.at(name)) {
            Ok(raw) => String::from_utf8_lossy(&raw).into_owned(),
            Err(_) => String::new(),
        }
    }

    /// Hidden folders are left out, and a link never counts as a folder.
    pub(crate) fn folders(&self, name: &str) -> Vec<String> {
        let Ok(nodes) = self.ctx.sys().list_in(&self.root, &self.at(name)) else {
            return Vec::new();
        };

        nodes.into_iter().filter(|node| node.kind == sys::NODE_DIR && !node.name.starts_with('.')).map(|node| node.name).collect()
    }

    fn first(&self, names: &[&str]) -> String {
        names.iter().find(|name| self.exists(name)).map(|name| name.to_string()).unwrap_or_default()
    }

    fn members(&self) -> Vec<String> {
        self.folders(".")
            .into_iter()
            .filter(|name| !SKIPPED_FOLDERS.contains(&name.as_str()))
            .filter(|name| !self.sub(name).first(&["package.json", "pyproject.toml", "gradlew"]).is_empty())
            .collect()
    }

    fn bootable(&self, subproject: &str) -> bool {
        let prefix = gradle_prefix(subproject);

        let build = self.first(&[&format!("{prefix}build.gradle"), &format!("{prefix}build.gradle.kts")]);
        if build.is_empty() {
            return false;
        }

        BOOTABLE.is_match(&self.read(&build))
    }

    /// The port the server declares matters: its client is written against it.
    fn server_port(&self, subproject: &str) -> i64 {
        let prefix = gradle_prefix(subproject);

        for config in SERVER_CONFIGS {
            let text = self.read(&format!("{prefix}{config}"));
            if text.is_empty() {
                continue;
            }

            let pattern = if config.ends_with(".properties") { &*PROPERTIES_SERVER_PORT } else { &*YAML_SERVER_PORT };

            if let Some(found) = pattern.captures(&text) {
                return atoi(&found[1]);
            }
        }

        0
    }

    fn subprojects(&self) -> Vec<String> {
        let settings = self.first(&["settings.gradle", "settings.gradle.kts"]);
        if settings.is_empty() {
            return Vec::new();
        }

        let text = self.read(&settings);

        GRADLE_INCLUDES
            .captures_iter(&text)
            .flat_map(|statement| {
                QUOTED
                    .captures_iter(statement.get(1).map_or("", |list| list.as_str()))
                    .map(|found| found[1].strip_prefix(':').unwrap_or(&found[1]).to_string())
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    pub(crate) fn package_json(&self) -> PackageJson {
        let raw = self.read("package.json");
        if raw.is_empty() {
            return PackageJson::default();
        }

        match gocompat::json::unmarshal::<Manifest>(raw.as_bytes()) {
            Ok(manifest) => PackageJson {
                present: true,
                name: manifest.name,
                manager: manifest.manager,
                scripts: manifest.scripts,
                workspaces: manifest.workspaces,
            },
            Err(_) => PackageJson { present: true, ..PackageJson::default() },
        }
    }
}

fn gradle_prefix(subproject: &str) -> String {
    if subproject.is_empty() { String::new() } else { format!("{}/", subproject.replace(':', "/")) }
}

#[derive(Deserialize)]
struct Manifest {
    #[serde(default, deserialize_with = "gocompat::json::nullable")]
    name: String,
    #[serde(default, rename = "packageManager", deserialize_with = "gocompat::json::nullable")]
    manager: String,
    #[serde(default, deserialize_with = "gocompat::json::nullable")]
    scripts: BTreeMap<String, String>,
    #[serde(default)]
    workspaces: Option<Box<RawValue>>,
}

#[derive(Default)]
pub(crate) struct PackageJson {
    pub present: bool,
    pub name: String,
    manager: String,
    scripts: BTreeMap<String, String>,
    pub workspaces: Option<Box<RawValue>>,
}

impl PackageJson {
    fn script(&self, name: &str) -> &str {
        self.scripts.get(name).map_or("", String::as_str)
    }

    pub(crate) fn start_script(&self) -> &'static str {
        START_SCRIPTS.into_iter().find(|script| !self.script(script).is_empty()).unwrap_or_default()
    }

    /// Follows scripts that only run one another: "dev" → "dev:web" → "dev:app" names its port on the last one alone.
    pub(crate) fn resolved(&self, script: &str) -> String {
        let mut line = self.script(script).to_string();

        for _ in 0..MAX_SCRIPT_HOPS {
            let next = match RUNS_SCRIPT.captures(line.trim()) {
                Some(found) => self.script(&found[1]).to_string(),
                None => return line,
            };

            if next.is_empty() {
                return line;
            }

            line = next;
        }

        line
    }
}

/// Evidence by worth: what the repository declares, then what it locks, then the manager Pupitre installs by default.
pub(crate) fn detect_pkgmgr(files: &Sources, manifest: &PackageJson) -> String {
    if manifest.present {
        let declared = node(manifest.manager.split('@').next().unwrap_or_default());
        if !declared.is_empty() {
            return declared.to_string();
        }

        let lock = files.first(&["bun.lock", "bun.lockb", "pnpm-lock.yaml", "package-lock.json", "npm-shrinkwrap.json", "yarn.lock"]);

        return match lock.as_str() {
            "pnpm-lock.yaml" => "pnpm",
            "package-lock.json" | "npm-shrinkwrap.json" | "yarn.lock" => "npm",
            _ => "bun",
        }
        .to_string();
    }

    if !files.first(&["uv.lock", "pyproject.toml"]).is_empty() {
        return "uv".to_string();
    }

    if !files.first(&["gradlew", "build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"]).is_empty() {
        return "gradle".to_string();
    }

    "none".to_string()
}

fn node(name: &str) -> &str {
    match name {
        "bun" | "pnpm" | "npm" => name,
        "yarn" => "npm",
        _ => "",
    }
}

pub(crate) fn declared_port(files: &Sources, script: &str) -> i64 {
    if let Some(found) = PORT_FLAG.captures(script) {
        return atoi(&found[1]);
    }

    let config = files.first(&["vite.config.ts", "vite.config.js", "vite.config.mts", "vite.config.mjs"]);
    if config.is_empty() {
        return 0;
    }

    VITE_SERVER.captures(&files.read(&config)).map_or(0, |found| atoi(&found[1]))
}

/// Script and port travel together: without either there is no command at all.
fn start_command(pkgmgr: &str, script: &str, subproject: &str, port: i64) -> String {
    if port == 0 {
        return String::new();
    }

    if matches!(pkgmgr, "bun" | "pnpm" | "npm") && script.is_empty() {
        return String::new();
    }

    match pkgmgr {
        "bun" => format!("bun run {script} --port {port}"),
        "pnpm" => format!("pnpm {script} --port {port}"),
        "npm" => format!("npm run {script} -- --port {port}"),
        "uv" => format!("uv run dev --port {port}"),
        "gradle" => {
            let task = if subproject.is_empty() {
                "bootRun".to_string()
            } else {
                format!(":{}:bootRun", subproject.strip_prefix(':').unwrap_or(subproject))
            };

            format!("./gradlew {task} --args='--server.port={port}'")
        }
        _ => String::new(),
    }
}

fn atoi(value: &str) -> i64 {
    value.parse().unwrap_or(0)
}
