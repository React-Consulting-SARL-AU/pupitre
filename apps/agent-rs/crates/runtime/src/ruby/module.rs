use contract::{Manifest, ServiceState};
use i18n::t;
use modules::{Context, Outcome, Result, Status};
use sys::apt;

use super::ID;
use super::manifest::manifest;
use crate::mise;
use crate::shell::{self, LOCAL_BIN, MISE_SHIMS};

/// The headers ruby-build looks for; the package names are the same on 22.04 and 24.04.
const BUILD_DEPENDENCIES: [&str; 13] = [
    "build-essential",
    "autoconf",
    "patch",
    "pkg-config",
    "libssl-dev",
    "libyaml-dev",
    "libreadline-dev",
    "zlib1g-dev",
    "libgmp-dev",
    "libncurses-dev",
    "libffi-dev",
    "libdb-dev",
    "uuid-dev",
];

const BUNDLER_BIN: &str = "$HOME/.bundle/bin";

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !mise::present(ctx) {
            return Ok(Status::default());
        }

        let held = mise::RUBY.held(ctx);
        if held.is_empty() {
            return Ok(Status::default());
        }

        Ok(Status {
            installed: true,
            configured: shell::has_block(ctx, ID),
            version: mise::RUBY.describe(ctx),
            versions: held,
            ..Status::default()
        })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        ctx.step("install-build-dependencies", || {
            let missing = apt::missing(ctx, &BUILD_DEPENDENCIES);
            if missing.is_empty() {
                return Ok(Outcome::Skipped);
            }

            apt::install(ctx, &missing)?;

            Ok(Outcome::Done)
        })?;

        mise::ensure(ctx)?;

        let added = mise::RUBY.install(ctx)?;

        install_bundler(ctx, &added)
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        shell::ensure_block(ctx, "write-shell-env", ID, block().as_bytes())
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        let moved = mise::RUBY.upgrade(ctx)?;

        install_bundler(ctx, &moved)?;

        self.configure(ctx)
    }

    /// The client's gems go with the interpreter mise removes; nothing else of theirs is touched.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        shell::remove_block(ctx, "remove-shell-env", ID)?;

        mise::RUBY.uninstall(ctx)
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.installed { ServiceState::Running } else { ServiceState::Unknown };

        Ok(status)
    }
}

/// Bundler ships per interpreter, so it is refreshed only under a major just added or a patch that replaced its predecessor.
fn install_bundler(ctx: &Context, majors: &[String]) -> Result<()> {
    ctx.step("install-bundler", || {
        if !ctx.bool("bundler") || majors.is_empty() {
            return Ok(Outcome::Skipped);
        }

        for major in majors {
            if let Err(err) = mise::exec(ctx, "ruby", &mise::RUBY.spec(major), &["gem", "install", "bundler", "--no-document"]) {
                ctx.warn(&t!("warn.ruby.bundler.failed", err.to_string()));
            }
        }

        Ok(Outcome::Done)
    })
}

fn block() -> String {
    shell::path_lines(&[LOCAL_BIN, MISE_SHIMS, BUNDLER_BIN]) + &shell::export("BUNDLE_PATH__SYSTEM", "true")
}
