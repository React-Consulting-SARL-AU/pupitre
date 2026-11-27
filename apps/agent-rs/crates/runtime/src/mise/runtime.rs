use std::collections::BTreeMap;

use contract::{FIELD_VERSIONS, Field};
use gocompat::json::Value;
use i18n::t;
use modules::{Context, Outcome, Result};

use super::{global, install_tool, matches, uninstall, use_tool, versions, versions_of};

/// Options run newest first: the newest major chosen becomes the machine's default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Runtime {
    pub tool: &'static str,
    pub options: &'static [&'static str],
    pub default: &'static str,
    pub prefix: &'static str,
}

// Floors: python-build-standalone starts at 3.9; PHP 8.0 and Ruby 3.1 are the oldest to build on Ubuntu 24.04's OpenSSL 3.
pub const NODE: Runtime = Runtime {
    tool: "node",
    options: &["26", "25", "24", "23", "22", "21", "20", "19", "18", "17", "16", "15", "14", "13", "12", "11", "10"],
    default: "24",
    prefix: "",
};

pub const JAVA: Runtime = Runtime {
    tool: "java",
    options: &["26", "25", "24", "23", "22", "21", "20", "19", "18", "17", "16", "11", "8"],
    default: "21",
    prefix: "temurin-",
};

pub const PYTHON: Runtime =
    Runtime { tool: "python", options: &["3.14", "3.13", "3.12", "3.11", "3.10", "3.9"], default: "3.12", prefix: "" };

pub const GO: Runtime = Runtime {
    tool: "go",
    options: &["1.27", "1.26", "1.25", "1.24", "1.23", "1.22", "1.21", "1.20", "1.19", "1.18"],
    default: "1.25",
    prefix: "",
};

pub const PHP: Runtime = Runtime { tool: "php", options: &["8.5", "8.4", "8.3", "8.2", "8.1", "8.0"], default: "8.4", prefix: "" };

pub const RUBY: Runtime = Runtime { tool: "ruby", options: &["4.0", "3.4", "3.3", "3.2", "3.1"], default: "3.4", prefix: "" };

pub const RUST: Runtime = Runtime {
    tool: "rust",
    options: &["1.98", "1.97", "1.96", "1.95", "1.94", "1.93", "1.92", "1.91", "1.90"],
    default: "1.98",
    prefix: "",
};

/// The contract's order, which is the order the projects screen shows.
pub fn runtimes() -> [Runtime; 7] {
    [NODE, JAVA, PYTHON, GO, PHP, RUBY, RUST]
}

pub fn runtime_of(tool: &str) -> Option<Runtime> {
    runtimes().into_iter().find(|runtime| runtime.tool == tool)
}

impl Runtime {
    pub fn key(&self) -> String {
        format!("{}_versions", self.tool)
    }

    pub fn field(&self, label: String, help: String) -> Field {
        Field {
            key: self.key(),
            kind: FIELD_VERSIONS.into(),
            label,
            help,
            options: Some(self.options.iter().map(|option| option.to_string()).collect()),
            default: Some(Value::Array(vec![Value::from(self.default)])),
            ..Field::default()
        }
    }

    pub fn spec(&self, major: &str) -> String {
        format!("{}{major}", self.prefix)
    }

    pub fn wanted(&self, ctx: &Context) -> Vec<String> {
        let sent = ctx.string_list(&self.key());

        self.options.iter().filter(|option| sent.iter().any(|chosen| chosen == *option)).map(|option| option.to_string()).collect()
    }

    pub fn held(&self, ctx: &dyn sys::Context) -> Vec<String> {
        let installed = versions(ctx, self.tool);

        self.options.iter().filter(|option| !self.matched(&installed, option).is_empty()).map(|option| option.to_string()).collect()
    }

    pub fn describe(&self, ctx: &dyn sys::Context) -> String {
        let installed = versions(ctx, self.tool);
        if installed.is_empty() {
            return String::new();
        }

        format!("{} {}", self.tool, installed.join(" · "))
    }

    pub fn install(&self, ctx: &Context) -> Result<Vec<String>> {
        let mut wanted = self.wanted(ctx);

        // A configuration answered on options since rotated out still asks for a runtime.
        if wanted.is_empty() {
            ctx.warn(&t!("warn.mise.options.rotated", self.tool, ctx.string_list(&self.key()).join(", "), self.default));
            wanted = vec![self.default.to_string()];
        }

        let mut added = Vec::new();

        for major in &wanted {
            if self.put(ctx, major)? {
                added.push(major.clone());
            }
        }

        self.use_major(ctx, &wanted[0])?;
        self.prune(ctx, &wanted)?;

        Ok(added)
    }

    fn put(&self, ctx: &Context, major: &str) -> Result<bool> {
        let mut put = false;

        ctx.step(&format!("install-{}-{major}", self.tool), || {
            let installed = versions_of(ctx, self.tool)?;
            if !self.matched(&installed, major).is_empty() {
                return Ok(Outcome::Skipped);
            }

            install_tool(ctx, self.tool, &self.spec(major))?;

            if self.matched(&versions(ctx, self.tool), major).is_empty() {
                return Err(t!("modules.mise.tool_not_installed", self.tool, self.spec(major)).into());
            }

            put = true;

            Ok(Outcome::Done)
        })?;

        Ok(put)
    }

    fn use_major(&self, ctx: &Context, major: &str) -> Result<()> {
        ctx.step(&format!("use-{}", self.tool), || {
            if global(ctx).get(self.tool).is_some_and(|requested| *requested == self.spec(major)) {
                return Ok(Outcome::Skipped);
            }

            use_tool(ctx, self.tool, &self.spec(major))?;

            Ok(Outcome::Done)
        })
    }

    /// A major a project pins, or one the module never put there, is the client's: it stays, and the step says so.
    fn prune(&self, ctx: &Context, wanted: &[String]) -> Result<()> {
        ctx.step(&format!("prune-{}", self.tool), || {
            let installed = versions_of(ctx, self.tool)?;

            let stale = self.stale(&installed, wanted);
            if stale.is_empty() {
                return Ok(Outcome::Skipped);
            }

            let pinned = pins(ctx, self.tool);

            for version in &stale {
                let major = self.major_of(version);

                match pinned.get(&major) {
                    _ if major.is_empty() => ctx.warn(&t!("warn.mise.prune.foreign", self.tool, version.as_str())),
                    Some(projects) if !projects.is_empty() => {
                        ctx.warn(&t!("warn.mise.prune.pinned", self.tool, version.as_str(), projects.join(", ")));
                    }
                    _ => uninstall(ctx, self.tool, version)?,
                }
            }

            Ok(Outcome::Done)
        })
    }

    /// The replaced patch takes its venvs, gem homes and global packages with it, so pinned projects are named for a rebuild.
    pub fn upgrade(&self, ctx: &Context) -> Result<Vec<String>> {
        let mut moved = Vec::new();

        ctx.step(&format!("upgrade-{}", self.tool), || {
            for major in self.wanted(ctx) {
                let installed = versions_of(ctx, self.tool)?;

                let before = self.matched(&installed, &major);
                if before.is_empty() {
                    continue;
                }

                install_tool(ctx, self.tool, &self.spec(&major))?;

                let after = self.matched(&versions(ctx, self.tool), &major);
                if after == before {
                    continue;
                }

                for version in self.under(&versions(ctx, self.tool), &major) {
                    if version == after {
                        continue;
                    }

                    uninstall(ctx, self.tool, &version)?;

                    let pinned = pins(ctx, self.tool).remove(&major).unwrap_or_default();
                    ctx.warn(&t!("warn.mise.upgrade.replaced", self.tool, version, after.as_str(), projects_or(&pinned)));
                }

                moved.push(major);
            }

            Ok(if moved.is_empty() { Outcome::Skipped } else { Outcome::Done })
        })?;

        Ok(moved)
    }

    /// mise itself stays: the other runtimes share it.
    pub fn uninstall(&self, ctx: &Context) -> Result<()> {
        ctx.step(&format!("remove-{}", self.tool), || {
            let installed = versions_of(ctx, self.tool)?;
            if installed.is_empty() {
                return Ok(Outcome::Skipped);
            }

            for version in &installed {
                uninstall(ctx, self.tool, version)?;
            }

            Ok(Outcome::Done)
        })
    }

    /// mise lists versions ascending, so the last one under the major is the newest.
    fn matched(&self, installed: &[String], major: &str) -> String {
        self.under(installed, major).pop().unwrap_or_default()
    }

    fn under(&self, installed: &[String], major: &str) -> Vec<String> {
        installed.iter().filter(|version| matches(version, &self.spec(major))).cloned().collect()
    }

    fn major_of(&self, version: &str) -> String {
        self.options.iter().find(|option| matches(version, &self.spec(option))).map(|option| option.to_string()).unwrap_or_default()
    }

    fn stale(&self, installed: &[String], wanted: &[String]) -> Vec<String> {
        installed.iter().filter(|version| !wanted.iter().any(|major| matches(version, &self.spec(major)))).cloned().collect()
    }
}

/// Each major the projects of the registry pin for the tool, with the projects pinning it.
fn pins(ctx: &dyn sys::Context, tool: &str) -> BTreeMap<String, Vec<String>> {
    let mut pinned: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for project in registry::File::load(ctx, &registry::Paths::default()).projects {
        if let Some(major) = project.runtimes.as_ref().and_then(|runtimes| runtimes.get(tool)).filter(|major| !major.is_empty()) {
            pinned.entry(major.clone()).or_default().push(project.name);
        }
    }

    pinned
}

fn projects_or(names: &[String]) -> String {
    if names.is_empty() {
        return t!("modules.mise.no_project");
    }

    names.join(", ")
}

#[cfg(test)]
mod tests;
