use std::sync::LazyLock;

use contract::{Manifest, PATTERN_VERSION_OR_LATEST, ServiceState};
use i18n::t;
use modules::{Context, Outcome, Result, Status, download};
use regex::Regex;
use runtime::{home_path, shell};
use sys::{file, user};

use super::manifest::manifest;
use super::release::{Release, base, chosen, ide, published_digest, resolve, wanted_version};
use super::vmoptions::{heap_mb, vmoptions};

/// Gateway looks for an installed backend here only; anywhere else it downloads its own again.
pub const CACHE_DIR: &str = home_path!("/.cache/JetBrains/RemoteDev/dist");

pub(super) const MARKER_NAME: &str = ".installed.txt";
const BUILD_NAME: &str = "build.txt";
const PARTIAL_SUFFIX: &str = ".partial";

static OUR_VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(PATTERN_VERSION_OR_LATEST).expect("valid pattern"));

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        let build = installed_build(ctx);
        if build.is_empty() {
            return Ok(Status::default());
        }

        let dist = dist_dir(ctx);

        Ok(Status {
            installed: true,
            configured: file::exists(ctx, &format!("{dist}/{MARKER_NAME}")) && file::exists(ctx, &options_path(ctx)),
            version: build,
            path: dist,
            ..Status::default()
        })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        ctx.step("install-backend", || {
            if !installed_build(ctx).is_empty() {
                return Ok(Outcome::Skipped);
            }

            let found = resolve(ctx)?;
            install_backend(ctx, &found)?;

            Ok(Outcome::Done)
        })
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        write_options(ctx)?;

        mark_installed(ctx)
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        ctx.step("upgrade-backend", || {
            let found = resolve(ctx)?;

            if installed_build(ctx).ends_with(&found.build) {
                return Ok(Outcome::Skipped);
            }

            install_backend(ctx, &found)?;

            Ok(Outcome::Done)
        })?;

        self.configure(ctx)
    }

    /// Only the distributions this module laid go, under any IDE and version; what Gateway downloaded itself stays.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        ctx.step("remove-backend", || {
            let laid = laid_distributions(ctx);
            if laid.is_empty() {
                return Ok(Outcome::Skipped);
            }

            for dist in &laid {
                user::run(ctx, shell::USER, &["rm", "-rf", dist])?;
            }

            Ok(Outcome::Done)
        })
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.installed { ServiceState::Running } else { ServiceState::Unknown };

        Ok(status)
    }
}

/// Extracted beside the dist and moved in whole: a cut-short download never passes for a backend, and an upgrade keeps the old one.
fn install_backend(ctx: &Context, found: &Release) -> Result<()> {
    let dist = dist_dir(ctx);
    let partial = format!("{dist}{PARTIAL_SUFFIX}");

    file::mkdir_owned(ctx, CACHE_DIR, shell::USER, shell::USER, 0o755)?;
    user::run(ctx, shell::USER, &["rm", "-rf", &partial])?;
    file::mkdir_owned(ctx, &partial, shell::USER, shell::USER, 0o755)?;

    if let Err(err) = extract_into(ctx, found, &partial) {
        let _ = user::run(ctx, shell::USER, &["rm", "-rf", &partial]);

        return Err(err);
    }

    user::run(ctx, shell::USER, &["rm", "-rf", &dist])?;

    Ok(ctx.sys().rename_in(CACHE_DIR, base(&partial), base(&dist))?)
}

fn extract_into(ctx: &Context, found: &Release, dir: &str) -> Result<()> {
    let digest = published_digest(ctx, found)?;

    let staged = download::verified(ctx, &archive_name(ctx), &found.link, &digest)?;

    download::extract(ctx, &staged.path, dir, 1, shell::USER)?;

    if !file::exists(ctx, &format!("{dir}/{BUILD_NAME}")) {
        return Err(t!("modules.jetbrains.missing_after_extract", found.version.as_str(), dir).into());
    }

    Ok(())
}

fn write_options(ctx: &Context) -> Result<()> {
    ctx.step("write-vmoptions", || {
        let path = options_path(ctx);
        let content = vmoptions(heap_mb(ctx));

        if file::same(ctx, &path, content.as_bytes()) {
            return Ok(Outcome::Skipped);
        }

        ctx.sys().mkdir_all(&format!("{}/bin", dist_dir(ctx)), 0o755)?;
        file::write_atomic(ctx, &path, content.as_bytes(), 0o644)?;
        file::chown(ctx, &path, shell::USER, shell::USER)?;

        Ok(Outcome::Done)
    })
}

/// Gateway takes a distribution with this marker as fully extracted and offers it instead of downloading its own.
fn mark_installed(ctx: &Context) -> Result<()> {
    ctx.step("mark-backend", || {
        let dist = dist_dir(ctx);
        let marker = format!("{dist}/{MARKER_NAME}");
        let content = format!("{dist}\n");

        if file::same(ctx, &marker, content.as_bytes()) {
            return Ok(Outcome::Skipped);
        }

        file::write_atomic(ctx, &marker, content.as_bytes(), 0o644)?;
        file::chown(ctx, &marker, shell::USER, shell::USER)?;

        Ok(Outcome::Done)
    })
}

/// Ours are named <ide>-<version>; Gateway names its own after the build.
fn laid_distributions(ctx: &Context) -> Vec<String> {
    let Ok(entries) = ctx.sys().read_dir(CACHE_DIR) else {
        return Vec::new();
    };

    entries
        .into_iter()
        .filter(|entry| {
            entry.dir && entry.name.split_once('-').is_some_and(|(name, version)| ide(name).is_some() && OUR_VERSION.is_match(version))
        })
        .map(|entry| format!("{CACHE_DIR}/{}", entry.name))
        .collect()
}

/// Named after the requested version, not the build, so a replay finds it without asking JetBrains.
fn dist_dir(ctx: &Context) -> String {
    format!("{CACHE_DIR}/{}-{}", ctx.string("ide"), wanted_version(ctx))
}

fn options_path(ctx: &Context) -> String {
    format!("{}/bin/{}64.vmoptions", dist_dir(ctx), chosen(ctx).product)
}

fn archive_name(ctx: &Context) -> String {
    format!("jetbrains-{}.tar.gz", ctx.string("ide"))
}

fn installed_build(ctx: &Context) -> String {
    file::read(ctx, &format!("{}/{BUILD_NAME}", dist_dir(ctx)))
        .map(|raw| String::from_utf8_lossy(&raw).trim().to_string())
        .unwrap_or_default()
}
