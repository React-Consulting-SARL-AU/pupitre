use std::collections::BTreeMap;

use contract::{Manifest, ServiceState};
use i18n::t;
use modules::{Context, Outcome, Result, Status};

use super::ID;
use super::manifest::manifest;
use crate::mise;
use crate::shell::{self, BUN_BIN, LOCAL_BIN, MISE_SHIMS};

/// From npm: mise's default aqua source checks GitHub attestations their releases no longer match.
const PNPM_SPEC: &str = "npm:pnpm";
const YARN_SPEC: &str = "npm:yarn";

struct Tool {
    field: &'static str,
    spec: &'static str,
}

const MANAGERS: [Tool; 3] =
    [Tool { field: "bun", spec: "bun" }, Tool { field: "pnpm", spec: PNPM_SPEC }, Tool { field: "yarn", spec: YARN_SPEC }];

const COREPACKED: [Tool; 2] = [Tool { field: "pnpm", spec: PNPM_SPEC }, Tool { field: "yarn", spec: YARN_SPEC }];

pub struct Module;

impl modules::Module for Module {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn check(&self, ctx: &Context) -> Result<Status> {
        if !mise::present(ctx) {
            return Ok(Status::default());
        }

        let held = mise::NODE.held(ctx);
        if held.is_empty() {
            return Ok(Status::default());
        }

        Ok(Status { installed: true, configured: shell::has_block(ctx, ID), version: describe(ctx), versions: held, ..Status::default() })
    }

    fn install(&self, ctx: &Context) -> Result<()> {
        mise::ensure(ctx)?;

        let previous = global_node(ctx);

        mise::NODE.install(ctx)?;

        let moved = global_node(ctx) != previous;

        optional(ctx, "install-bun", "bun", "bun")?;

        let mut added = Vec::new();
        let mut chosen = Vec::new();

        for manager in &COREPACKED {
            if optional(ctx, &format!("install-{}", manager.field), manager.field, manager.spec)? {
                added.push(manager.field);
            }

            if ctx.bool(manager.field) {
                chosen.push(manager.field);
            }
        }

        // Enabled globally, corepack rejects repos declaring bun; its links live under one node, so a new default needs them again.
        ctx.step("enable-corepack", || {
            let enable = if moved { &chosen } else { &added };

            if enable.is_empty() {
                return Ok(Outcome::Skipped);
            }

            let mut argv = vec!["corepack", "enable"];
            argv.extend(enable.iter().copied());

            if let Err(err) = sys::user::run(ctx, shell::USER, &argv) {
                ctx.warn(&t!("warn.node.corepack.missing", enable.join(", "), err.to_string()));
            }

            Ok(Outcome::Done)
        })
    }

    fn configure(&self, ctx: &Context) -> Result<()> {
        shell::ensure_block(ctx, "write-shell-env", ID, block(ctx.bool("bun")).as_bytes())
    }

    fn upgrade(&self, ctx: &Context) -> Result<()> {
        mise::NODE.upgrade(ctx)?;

        ctx.step("upgrade-managers", || {
            let before = mise::installed(ctx);

            let present: Vec<&str> = MANAGERS.iter().filter(|manager| held(&before, manager.spec)).map(|manager| manager.spec).collect();

            // mise upgrade with nothing named would take every tool of the machine.
            if present.is_empty() {
                return Ok(Outcome::Skipped);
            }

            mise::upgrade(ctx, &present)?;

            if describe_managers(&mise::installed(ctx)) == describe_managers(&before) {
                return Ok(Outcome::Skipped);
            }

            Ok(Outcome::Done)
        })?;

        self.configure(ctx)
    }

    /// mise itself stays: runtime.java and runtime.python share it.
    fn uninstall(&self, ctx: &Context) -> Result<()> {
        shell::remove_block(ctx, "remove-shell-env", ID)?;

        for manager in MANAGERS.iter().rev() {
            mise::remove(ctx, &format!("remove-{}", manager.field), manager.spec)?;
        }

        mise::NODE.uninstall(ctx)
    }

    fn status(&self, ctx: &Context) -> Result<Status> {
        let mut status = self.check(ctx)?;

        status.state = if status.installed { ServiceState::Running } else { ServiceState::Unknown };

        Ok(status)
    }
}

fn global_node(ctx: &Context) -> String {
    mise::global(ctx).remove("node").unwrap_or_default()
}

fn optional(ctx: &Context, step: &str, field: &str, spec: &str) -> Result<bool> {
    if !ctx.bool(field) {
        ctx.step(step, || Ok(Outcome::Skipped))?;

        return Ok(false);
    }

    mise::add(ctx, step, spec, mise::LATEST)
}

fn held(installed: &BTreeMap<String, String>, spec: &str) -> bool {
    installed.get(spec).is_some_and(|version| !version.is_empty())
}

fn describe(ctx: &Context) -> String {
    let mut parts = vec![mise::NODE.describe(ctx)];

    let managers = describe_managers(&mise::installed(ctx));
    if !managers.is_empty() {
        parts.push(managers);
    }

    parts.join(" · ")
}

fn describe_managers(installed: &BTreeMap<String, String>) -> String {
    MANAGERS
        .iter()
        .filter(|manager| held(installed, manager.spec))
        .map(|manager| format!("{} {}", manager.field, installed[manager.spec]))
        .collect::<Vec<_>>()
        .join(" · ")
}

fn block(bun: bool) -> String {
    let mut dirs = vec![LOCAL_BIN, MISE_SHIMS];
    if bun {
        dirs.push(BUN_BIN);
    }

    shell::path_lines(&dirs) + "export COREPACK_ENABLE_DOWNLOAD_PROMPT=0\nexport MISE_NPM_PACKAGE_MANAGER=npm\n"
}
