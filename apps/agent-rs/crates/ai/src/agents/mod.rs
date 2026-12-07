use std::path::Path;

use modules::{Context, Outcome, Result};
use runtime::shell;
use sys::file;

mod allow;
mod browser;
mod context;
mod mcp;
mod plugin;
mod retired;

pub use allow::ALLOW_RULE;
pub use browser::{
    BROWSER_ALLOW_RULE, BROWSERS, HEADLESS_DIR, PLAYWRIGHT, PLAYWRIGHT_NAME, PLAYWRIGHT_OUTPUT, PLAYWRIGHT_VERSION, browser, browser_laid,
    browser_laid_everywhere, lay_browser, lay_browser_everywhere, remove_browser_server,
};
pub use mcp::{MCP_NAME, MCP_SUBCOMMAND, Mcp, Server, claude_mcp, codex_mcp, unregister};
pub use plugin::{MARKETPLACE_NAME, PLUGIN_NAME, marketplace_dir, plugin_id};

pub const USER: &str = shell::USER;
pub const HOME: &str = shell::HOME;

pub const SKILLS_DIR: &str = "/home/dev/.agents/skills";
pub const PROJECTS_DIR: &str = "/home/dev/projects";

const CONTEXT_MODE: u32 = 0o644;
const SKILLS_SUFFIX: &str = ".md";

/// Where a skill names another one: `ppt:` inside the plugin, `ppt-` in a client that only reads skill folders.
const PREFIX_PLACEHOLDER: &str = "{{ppt}}";

macro_rules! content {
    ($path:literal) => {
        include_str!(concat!("../../assets/agents/", $path))
    };
}

/// Sorted by name, as Go lists the embedded folder.
const SKILLS: [(&str, &str); 5] = [
    ("branch.md", content!("skills/branch.md")),
    ("pr.md", content!("skills/pr.md")),
    ("project-env.md", content!("skills/project-env.md")),
    ("server-dev.md", content!("skills/server-dev.md")),
    ("ship.md", content!("skills/ship.md")),
];

const SUBAGENTS: [(&str, &str); 1] = [("git-shipper.md", content!("subagents/git-shipper.md"))];

const PREFERENCES: &str = content!("preferences.md");

/// A target without a context file (Cursor keeps its rules in the account) counts as configured once its skills are down.
#[derive(Clone, Debug, Default)]
pub struct Target {
    pub config_dir: String,
    pub context_file: &'static str,
    pub skills: bool,
    /// The skills and subagents come as the `ppt` plugin, installed through the client's CLI, rather than as folders.
    pub plugin: bool,
    pub mcp: Option<Mcp>,
}

impl Target {
    fn context_path(&self) -> String {
        format!("{}/{}", self.config_dir, self.context_file)
    }
}

/// The clients that take MCP servers, so ai.browser reaches every one installed.
pub fn declared() -> Vec<Target> {
    vec![crate::claude::target(), crate::codex::target()]
}

pub fn deploy(ctx: &Context, target: &Target) -> Result<()> {
    write_context(ctx, target)?;
    retired::retire_skills(ctx, target)?;
    write_skills(ctx, target)?;
    plugin::lay_plugin(ctx, target)?;
    mcp::register_mcp(ctx, target)?;
    allow::allow_tools(ctx, target, "allow-mcp-tools", ALLOW_RULE)?;

    lay_browser(ctx, target)
}

pub fn configured(ctx: &Context, target: &Target) -> bool {
    if let Some(client) = &target.mcp
        && (!mcp::has_server(ctx, client, &mcp::pupitre_server()) || !allow::tools_allowed(ctx, target, ALLOW_RULE))
    {
        return false;
    }

    if !browser_laid(ctx, target) {
        return false;
    }

    if target.skills && !retired::retired_left(ctx, target).is_empty() {
        return false;
    }

    if target.plugin && !plugin::plugin_laid(ctx, target) {
        return false;
    }

    if target.context_file.is_empty() {
        return skills_present(ctx, target);
    }

    file::same(ctx, &target.context_path(), context::machine_context().as_bytes())
}

fn skills_present(ctx: &Context, target: &Target) -> bool {
    SKILLS
        .iter()
        .all(|(name, body)| file::same(ctx, &flat_skill_path(&format!("{}/skills", target.config_dir), name), flat(body).as_bytes()))
}

fn skill_folder(name: &str) -> &str {
    name.strip_suffix(SKILLS_SUFFIX).unwrap_or(name)
}

fn flat_skill_path(dir: &str, name: &str) -> String {
    format!("{dir}/{PLUGIN_NAME}-{}/SKILL.md", skill_folder(name))
}

fn namespaced(body: &str) -> String {
    body.replace(PREFIX_PLACEHOLDER, &format!("{PLUGIN_NAME}:"))
}

/// Outside a plugin nothing namespaces a skill: its folder and its own name carry the prefix.
fn flat(body: &str) -> String {
    let prefix = format!("{PLUGIN_NAME}-");

    body.replacen("\nname: ", &format!("\nname: {prefix}"), 1).replace(PREFIX_PLACEHOLDER, &prefix)
}

pub fn forget(ctx: &Context, target: &Target) -> Result<()> {
    if target.context_file.is_empty() {
        return Ok(());
    }

    ctx.step("remove-context", || if file::remove(ctx, &target.context_path())? { Ok(Outcome::Done) } else { Ok(Outcome::Skipped) })
}

fn write_context(ctx: &Context, target: &Target) -> Result<()> {
    if target.context_file.is_empty() {
        return Ok(());
    }

    ctx.step("write-context", || place(ctx, &target.context_path(), context::machine_context().as_bytes()))
}

/// Real copies in both folders rather than a symlink, so each one compares by content.
fn write_skills(ctx: &Context, target: &Target) -> Result<()> {
    if !target.skills || target.plugin {
        return Ok(());
    }

    ctx.step("write-skills", || {
        let mut outcome = Outcome::Skipped;

        for (name, body) in SKILLS {
            for dir in [SKILLS_DIR.to_string(), format!("{}/skills", target.config_dir)] {
                if place(ctx, &flat_skill_path(&dir, name), flat(body).as_bytes())? == Outcome::Done {
                    outcome = Outcome::Done;
                }
            }
        }

        Ok(outcome)
    })
}

fn place(ctx: &Context, target: &str, body: &[u8]) -> Result<Outcome> {
    if file::same(ctx, target, body) {
        return Ok(Outcome::Skipped);
    }

    let dir = Path::new(target).parent().and_then(Path::to_str).unwrap_or("/");

    file::mkdir_owned(ctx, dir, USER, USER, 0o755)?;
    file::write_atomic(ctx, target, body, CONTEXT_MODE)?;
    file::chown(ctx, target, USER, USER)?;

    Ok(Outcome::Done)
}

#[cfg(test)]
mod tests;
