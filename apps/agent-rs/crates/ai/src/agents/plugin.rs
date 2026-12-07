use gocompat::json::{self, Value};
use i18n::t;
use modules::{Context, Outcome, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use sys::{file, user};

use super::{HOME, SKILLS, SUBAGENTS, Target, USER, namespaced, place, skill_folder};

pub const PLUGIN_NAME: &str = "ppt";
pub const MARKETPLACE_NAME: &str = "pupitre";

const INSTALLED: &str = ".claude/plugins/installed_plugins.json";
const DESCRIPTION: &str =
    "The skills and subagents Pupitre gives this development server: run its projects, commit, branch, open a pull request.";

#[derive(Serialize)]
struct Owner {
    name: &'static str,
}

#[derive(Serialize)]
struct Listed {
    name: &'static str,
    source: String,
    description: &'static str,
}

#[derive(Serialize)]
struct Marketplace {
    name: &'static str,
    owner: Owner,
    plugins: [Listed; 1],
}

#[derive(Serialize)]
struct Manifest {
    name: &'static str,
    version: String,
    description: &'static str,
    author: Owner,
}

/// Under the client's own configuration: Claude Code reads a folder marketplace's plugins in place.
pub fn marketplace_dir(target: &Target) -> String {
    format!("{}/{MARKETPLACE_NAME}", target.config_dir)
}

pub fn plugin_id() -> String {
    format!("{PLUGIN_NAME}@{MARKETPLACE_NAME}")
}

fn bodies() -> Vec<(String, Vec<u8>)> {
    let skills =
        SKILLS.iter().map(|(name, body)| (format!("{PLUGIN_NAME}/skills/{}/SKILL.md", skill_folder(name)), namespaced(body).into_bytes()));
    let subagents = SUBAGENTS.iter().map(|(name, body)| (format!("{PLUGIN_NAME}/agents/{name}"), namespaced(body).into_bytes()));

    skills.chain(subagents).collect()
}

/// Claude Code records a plugin under its version: one drawn from the content makes every change reach it.
pub fn version() -> String {
    let mut hasher = Sha256::new();

    for (path, body) in bodies() {
        hasher.update(path.as_bytes());
        hasher.update([0]);
        hasher.update(&body);
        hasher.update([0]);
    }

    let hex: String = hasher.finalize().iter().take(6).map(|byte| format!("{byte:02x}")).collect();

    format!("1.0.0-{hex}")
}

/// Every file of the marketplace, relative to its folder.
pub fn files() -> Vec<(String, Vec<u8>)> {
    let author = || Owner { name: "Pupitre" };

    let marketplace = Marketplace {
        name: MARKETPLACE_NAME,
        owner: author(),
        plugins: [Listed { name: PLUGIN_NAME, source: format!("./{PLUGIN_NAME}"), description: DESCRIPTION }],
    };
    let manifest = Manifest { name: PLUGIN_NAME, version: version(), description: DESCRIPTION, author: author() };

    let mut files = bodies();
    files.push((".claude-plugin/marketplace.json".into(), json::marshal(&marketplace)));
    files.push((format!("{PLUGIN_NAME}/.claude-plugin/plugin.json"), json::marshal(&manifest)));

    files
}

pub(super) fn plugin_laid(ctx: &Context, target: &Target) -> bool {
    let dir = marketplace_dir(target);

    files().iter().all(|(path, body)| file::same(ctx, &format!("{dir}/{path}"), body)) && installed_version(ctx) == Some(version())
}

/// The version Claude Code recorded for the plugin at user scope.
fn installed_version(ctx: &Context) -> Option<String> {
    let raw = ctx.sys().read_file_in(HOME, INSTALLED).ok()?;
    let document = json::decode(&raw).ok()?;
    let entries = document.get("plugins")?.get(plugin_id())?.as_array()?;

    entries
        .iter()
        .find(|entry| entry.get("scope").and_then(Value::as_str) == Some("user"))
        .and_then(|entry| entry.get("version")?.as_str().map(str::to_string))
}

pub(super) fn lay_plugin(ctx: &Context, target: &Target) -> Result<()> {
    let Some(client) = target.mcp.as_ref().filter(|_| target.plugin) else {
        return Ok(());
    };

    let dir = marketplace_dir(target);

    ctx.step("write-plugin", || {
        let mut outcome = Outcome::Skipped;

        for (path, body) in files() {
            if place(ctx, &format!("{dir}/{path}"), &body)? == Outcome::Done {
                outcome = Outcome::Done;
            }
        }

        Ok(outcome)
    })?;

    ctx.step("install-plugin", || {
        let version = version();
        if installed_version(ctx).as_ref() == Some(&version) {
            return Ok(Outcome::Skipped);
        }

        let id = plugin_id();
        let cli = client.cli.as_str();

        // Each one is a no-op once done; update is what re-records a version the content moved.
        for words in [
            vec![cli, "plugin", "marketplace", "add", &dir],
            vec![cli, "plugin", "install", &id, "--scope", "user"],
            vec![cli, "plugin", "update", &id, "--scope", "user"],
        ] {
            user::run(ctx, USER, &words.iter().map(|word| word.to_string()).collect::<Vec<_>>())?;
        }

        if installed_version(ctx).as_ref() != Some(&version) {
            return Err(t!("module.ai.plugin.uninstalled", id, version).into());
        }

        Ok(Outcome::Done)
    })
}
