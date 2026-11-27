use std::collections::BTreeSet;
use std::sync::LazyLock;

use contract::{DetectedProcess, DetectedRoute};
use regex::Regex;
use serde::Deserialize;

use crate::Reader;
use crate::detect::{PackageJson, Sources, declared_host, declared_port};

const TURBO_CONFIG: &str = "turbo.json";

static PNPM_PACKAGES: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r#"(?m)^\s*-\s*['"]?([^'"\s#]+)['"]?"#));
static NOT_LABEL: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"[^a-z0-9-]+"));
static DASHES: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"-{2,}"));
static SCOPE: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"^@[^/]+/"));

struct Workspace {
    name: String,
    port: i64,
    host: String,
}

impl Reader {
    /// A Turborepo runs every workspace from its root in one window, with one route per workspace that listens.
    pub(crate) fn monorepo(
        &self,
        files: &Sources,
        manifest: &PackageJson,
        pkgmgr: &str,
        taken: &mut BTreeSet<i64>,
    ) -> Option<DetectedProcess> {
        if !files.exists(TURBO_CONFIG) {
            return None;
        }

        let mut globs = workspace_globs(manifest);
        if globs.is_empty() {
            globs = pnpm_workspaces(&files.read("pnpm-workspace.yaml"));
        }

        if globs.is_empty() {
            return None;
        }

        let mut routes = Vec::new();
        let mut labels = BTreeSet::new();
        let mut host = String::new();

        for member in workspaces(files, &globs) {
            let port = self.free_port(member.port, taken);
            taken.insert(port);

            routes.push(DetectedRoute { label: unique_label(&member.name, &mut labels), port });

            if host.is_empty() {
                host = member.host;
            }
        }

        let first = routes.first()?.port;

        Some(DetectedProcess {
            dir: registry::ROOT_DIR.to_string(),
            pkgmgr: pkgmgr.to_string(),
            install: registry::install_command_of(pkgmgr).to_string(),
            cmd: turbo_command(pkgmgr).to_string(),
            port_hint: first,
            host_hint: host,
            routes,
            ..DetectedProcess::default()
        })
    }
}

fn workspaces(files: &Sources, globs: &[String]) -> Vec<Workspace> {
    let mut members = Vec::new();

    for glob in globs {
        for dir in expand(files, glob) {
            let member = files.sub(&dir);
            let manifest = member.package_json();
            if !manifest.present {
                continue;
            }

            let script = manifest.resolved(manifest.start_script());
            let port = declared_port(&member, &script);
            if port == 0 {
                continue;
            }

            let name = if manifest.name.is_empty() {
                dir.rsplit_once('/').map_or(dir.as_str(), |(_, name)| name).to_string()
            } else {
                manifest.name
            };

            members.push(Workspace { name, port, host: declared_host(&script) });
        }
    }

    members
}

/// Package managers only ever write one trailing "*" (apps/*); a literal path names one folder.
fn expand(files: &Sources, glob: &str) -> Vec<String> {
    let glob = glob.strip_prefix("./").unwrap_or(glob);
    let glob = glob.strip_suffix('/').unwrap_or(glob);

    if glob.starts_with('!') {
        return Vec::new();
    }

    let Some(parent) = glob.strip_suffix("/*") else {
        return if files.exists(glob) { vec![glob.to_string()] } else { Vec::new() };
    };

    files.folders(parent).into_iter().map(|name| format!("{parent}/{name}")).collect()
}

#[derive(Deserialize)]
struct Shaped {
    #[serde(default, deserialize_with = "gocompat::json::nullable")]
    packages: Vec<String>,
}

/// A list, or the object form npm and yarn also accept.
fn workspace_globs(manifest: &PackageJson) -> Vec<String> {
    let Some(raw) = &manifest.workspaces else {
        return Vec::new();
    };

    let raw = raw.get().as_bytes();

    if let Ok(globs) = gocompat::json::unmarshal::<Option<Vec<String>>>(raw) {
        return globs.unwrap_or_default();
    }

    gocompat::json::unmarshal::<Shaped>(raw).map(|shaped| shaped.packages).unwrap_or_default()
}

fn pnpm_workspaces(yaml: &str) -> Vec<String> {
    let Some((_, packages)) = yaml.split_once("packages:") else {
        return Vec::new();
    };

    PNPM_PACKAGES.captures_iter(packages).map(|found| found[1].to_string()).collect()
}

/// One DNS label, since the app puts it in front of the subdomain.
pub(crate) fn unique_label(name: &str, labels: &mut BTreeSet<String>) -> String {
    let lowered = SCOPE.replace(&name.to_lowercase(), "").into_owned();
    let dashed = NOT_LABEL.replace_all(&lowered, "-").into_owned();
    let mut label = DASHES.replace_all(&dashed, "-").trim_matches('-').to_string();

    if label.is_empty() {
        label = "app".to_string();
    }

    let mut candidate = label.clone();
    let mut rank = 2;

    while labels.contains(&candidate) {
        candidate = format!("{label}-{rank}");
        rank += 1;
    }

    labels.insert(candidate.clone());

    candidate
}

fn turbo_command(pkgmgr: &str) -> &'static str {
    match pkgmgr {
        "bun" => "bunx turbo run dev",
        "pnpm" => "pnpm exec turbo run dev",
        "npm" => "npx turbo run dev",
        _ => "",
    }
}
