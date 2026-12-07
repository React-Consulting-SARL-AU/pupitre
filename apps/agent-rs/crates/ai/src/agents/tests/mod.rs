use modtest::{FakeSys, Options, new_context};
use modules::Context;
use sys::Command;

use super::{HOME, Target, claude_mcp, codex_mcp};

mod allow;
mod browser;
mod content;
mod deploy;
mod mcp;
mod plugin;

const CLAUDE_CLI: &str = "/home/dev/.local/bin/claude";
const CODEX_CLI: &str = "/home/dev/.local/share/mise/shims/codex";

fn demo() -> Target {
    Target { config_dir: format!("{HOME}/.demo"), context_file: "DEMO.md", skills: true, plugin: false, mcp: None }
}

fn with_claude() -> Target {
    Target { mcp: Some(claude_mcp(CLAUDE_CLI)), ..demo() }
}

fn with_plugin() -> Target {
    Target { plugin: true, ..with_claude() }
}

fn with_codex() -> Target {
    Target { mcp: Some(codex_mcp(CODEX_CLI)), ..demo() }
}

fn context(fake: &FakeSys) -> Context {
    new_context(fake, Options { module: "ai.claude".into(), ..Options::default() })
}

fn mcp_calls(fake: &FakeSys) -> Vec<Command> {
    fake.lock().calls.iter().filter(|call| call.argv[0] == CLAUDE_CLI).map(clone_call).collect()
}

fn clone_call(call: &Command) -> Command {
    Command { user: call.user.clone(), argv: call.argv.clone(), ..Command::default() }
}
