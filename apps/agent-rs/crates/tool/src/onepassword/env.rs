use std::collections::BTreeSet;
use std::sync::LazyLock;

use contract::ErrorCode;
use gocompat::json::Value;
use i18n::t;
use modules::{Context, Result};
use regex::Regex;
use registry::{File, Paths};
use runtime::shell;
use serde::Serialize;
use sys::{Command, file};

use super::module::{PROGRAM, environment, installed, service_token};
use crate::infisical;

pub(super) const TEMPLATE_NAME: &str = ".env.1password.tpl";
pub(super) const EXAMPLE_NAME: &str = ".env.example";
pub(super) const TARGET_NAME: &str = ".env.local";
pub(super) const CONFIG_NAME: &str = "op.config.json";

static KEY_PATTERN: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"(?m)^\s*(?:export\s+)?([A-Z][A-Z0-9_]*)="));

#[derive(Debug, Default, Serialize)]
pub struct EnvResult {
    pub path: String,
    pub written: bool,
    pub keys: Vec<String>,
    pub template: bool,
}

pub fn env(ctx: &Context, name: &str, id: &str, force: bool) -> Result<EnvResult> {
    let projects = File::load(ctx, &Paths::default());
    let Some(project) = projects.get(name) else {
        return Err(registry::not_found(name).into());
    };

    let root = project.path(&Paths::default().resolved().projects);
    let mut dir = root.clone();

    if !id.is_empty() {
        let Some(process) = project.process(id) else {
            return Err(protocol::Error::new(ErrorCode::ProjectNotFound, t!("state.process.unknown", id, name))
                .with_fix(t!("state.process.unknown.fix"))
                .into());
        };

        dir = process.path(&root);
    }

    let repo = Repository { root };
    let home = repo.env_home(ctx, &dir);
    let target = format!("{home}/{TARGET_NAME}");
    let template = repo.has_template(ctx, &home);

    if repo.has(ctx, &target) && !force {
        return read(ctx, &repo, &target, template);
    }

    let vault = repo.has(ctx, &format!("{home}/{TEMPLATE_NAME}"));
    let infisical_project = repo.infisical_config(ctx, &home);

    if vault && installed(ctx) {
        return inject(ctx, name, &home, &repo, &target);
    }

    if !infisical_project.is_empty() && infisical::ready(ctx) {
        return export(ctx, name, &home, &repo, &target, infisical_project);
    }

    if repo.has(ctx, &format!("{home}/{EXAMPLE_NAME}")) {
        return copy_example(ctx, name, &home, &repo, &target);
    }

    if vault {
        return Err(protocol::Error::bad_request(t!("onepassword.template.uninjectable", name, TEMPLATE_NAME))
            .with_fix(t!("onepassword.template.uninjectable.fix", EXAMPLE_NAME))
            .into());
    }

    if !infisical_project.is_empty() {
        return Err(protocol::Error::bad_request(t!("infisical.config.unexportable", name, infisical_project))
            .with_fix(t!("infisical.config.unexportable.fix", EXAMPLE_NAME))
            .into());
    }

    if repo.has(ctx, &target) {
        return read(ctx, &repo, &target, false);
    }

    Ok(EnvResult { path: target, ..EnvResult::default() })
}

/// Reads stay inside the repository root: a link it carries is followed only while it stays there, never out to the machine.
struct Repository {
    root: String,
}

impl Repository {
    fn rel<'a>(&self, path: &'a str) -> &'a str {
        let inside = path.strip_prefix(self.root.as_str()).unwrap_or(path);

        inside.strip_prefix('/').unwrap_or(inside)
    }

    fn has(&self, ctx: &Context, path: &str) -> bool {
        ctx.sys().stat_in(&self.root, self.rel(path)).is_ok()
    }

    fn read(&self, ctx: &Context, path: &str) -> Result<Vec<u8>> {
        Ok(ctx.sys().read_file_in(&self.root, self.rel(path))?)
    }

    /// A monorepo keeps one environment file at its root that its workspaces point back at.
    fn env_home(&self, ctx: &Context, dir: &str) -> String {
        if self.has_template(ctx, dir) || !self.has_template(ctx, &self.root) {
            return dir.to_string();
        }

        self.root.clone()
    }

    fn has_template(&self, ctx: &Context, dir: &str) -> bool {
        self.has(ctx, &format!("{dir}/{TEMPLATE_NAME}"))
            || self.has(ctx, &format!("{dir}/{EXAMPLE_NAME}"))
            || !self.infisical_config(ctx, dir).is_empty()
    }

    fn infisical_config(&self, ctx: &Context, dir: &str) -> &'static str {
        infisical::CONFIG_NAMES.into_iter().find(|name| self.has(ctx, &format!("{dir}/{name}"))).unwrap_or_default()
    }
}

fn export(ctx: &Context, name: &str, home: &str, repo: &Repository, target: &str, config: &str) -> Result<EnvResult> {
    let raw = repo.read(ctx, &format!("{home}/{config}"))?;

    let project_id = infisical::project_id(config, &raw);
    if project_id.is_empty() {
        return Err(protocol::Error::bad_request(t!("infisical.config.project", name, config))
            .with_fix(t!("infisical.config.project.fix"))
            .into());
    }

    ctx.log(&format!("{name}: infisical secrets export in {home}"));

    let Ok(content) = infisical::export(ctx, home, &project_id) else {
        if repo.has(ctx, &format!("{home}/{EXAMPLE_NAME}")) {
            ctx.warn(&t!("infisical.export.fallback", name, TARGET_NAME, EXAMPLE_NAME));

            return copy_example(ctx, name, home, repo, target);
        }

        return Err(protocol::Error::new(ErrorCode::Internal, t!("infisical.export.failed", name))
            .with_fix(t!("infisical.export.failed.fix"))
            .into());
    };

    write(ctx, target, content)
}

/// The template goes in on stdin and the filled file comes back on stdout, so neither is ever journalled.
fn inject(ctx: &Context, name: &str, home: &str, repo: &Repository, target: &str) -> Result<EnvResult> {
    let template = format!("{home}/{TEMPLATE_NAME}");
    let raw = repo.read(ctx, &template)?;

    ctx.log(&format!("{name} : op inject {template}"));

    let injected = ctx.sys().run(Command {
        user: shell::USER.into(),
        dir: home.into(),
        stdin: substitute(ctx, &raw, repo),
        env: environment(&service_token(ctx)),
        ..Command::new(&[PROGRAM, "inject"])
    });

    match injected {
        Ok(out) if !out.stdout.trim().is_empty() => write(ctx, target, out.stdout.into_bytes()),
        _ if repo.has(ctx, &format!("{home}/{EXAMPLE_NAME}")) => {
            ctx.warn(&t!("onepassword.inject.fallback", name, TARGET_NAME, EXAMPLE_NAME));

            copy_example(ctx, name, home, repo, target)
        }
        _ => Err(protocol::Error::new(ErrorCode::Internal, t!("onepassword.inject.empty", name))
            .with_fix(t!("onepassword.inject.empty.fix", shell::USER))
            .into()),
    }
}

/// op inject refuses the {{OP_VAULT}} and {{OP_ITEM}} placeholders; op.config.json says what they stand for.
fn substitute(ctx: &Context, template: &[u8], repo: &Repository) -> Vec<u8> {
    let config = repo
        .read(ctx, &format!("{}/{CONFIG_NAME}", repo.root))
        .ok()
        .and_then(|raw| gocompat::json::decode(&raw).ok())
        .unwrap_or(Value::Null);

    let field = |key: &str| config.get(key).and_then(Value::as_str).unwrap_or_default().as_bytes().to_vec();
    let placeholders = [(b"{{OP_VAULT}}".as_slice(), field("vault")), (b"{{OP_ITEM}}".as_slice(), field("item"))];

    replace_once(template, &placeholders)
}

/// strings.Replacer's single pass: a value that itself reads {{OP_ITEM}} is never replaced again.
fn replace_once(text: &[u8], placeholders: &[(&[u8], Vec<u8>)]) -> Vec<u8> {
    let mut replaced = Vec::with_capacity(text.len());
    let mut rest = text;

    while let Some(&first) = rest.first() {
        match placeholders.iter().find(|(placeholder, _)| rest.starts_with(placeholder)) {
            Some((placeholder, value)) => {
                replaced.extend_from_slice(value);
                rest = &rest[placeholder.len()..];
            }
            None => {
                replaced.push(first);
                rest = &rest[1..];
            }
        }
    }

    replaced
}

/// Without op the versioned example is copied so the project still starts; values are filled in by hand.
fn copy_example(ctx: &Context, name: &str, home: &str, repo: &Repository, target: &str) -> Result<EnvResult> {
    let raw = repo.read(ctx, &format!("{home}/{EXAMPLE_NAME}"))?;

    ctx.log(&format!("{name}: {TARGET_NAME} copied from {EXAMPLE_NAME}"));

    write(ctx, target, raw)
}

fn write(ctx: &Context, target: &str, mut content: Vec<u8>) -> Result<EnvResult> {
    if content.last().is_some_and(|last| *last != b'\n') {
        content.push(b'\n');
    }

    file::write_atomic(ctx, target, &content, 0o600)?;
    file::chown(ctx, target, shell::USER, shell::USER)?;

    Ok(EnvResult { path: target.to_string(), written: true, keys: keys(&content), template: true })
}

fn read(ctx: &Context, repo: &Repository, target: &str, template: bool) -> Result<EnvResult> {
    let raw = repo.read(ctx, target)?;

    Ok(EnvResult { path: target.to_string(), written: false, keys: keys(&raw), template })
}

/// Names only, in file order: a value never leaves the file.
fn keys(content: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(content);
    let mut seen = BTreeSet::new();

    KEY_PATTERN.captures_iter(&text).map(|found| found[1].to_string()).filter(|name| seen.insert(name.clone())).collect()
}
