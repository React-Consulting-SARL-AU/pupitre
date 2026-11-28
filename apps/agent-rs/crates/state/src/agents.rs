use contract::ErrorCode;
use i18n::t;
use modules::not_installed;
use serde::Serialize;

use crate::{Reader, Result};

/// By kind, sorted: the module that installs each agent and the program it runs.
const AGENT_PROGRAMS: [(&str, &str, &str); 7] = [
    ("claude", "ai.claude", "claude"),
    ("codex", "ai.codex", "codex"),
    ("copilot", "ai.copilot", "copilot"),
    ("cursor", "ai.cursor", "cursor-agent"),
    ("gemini", "ai.gemini", "gemini"),
    ("hermes", "ai.hermes", "hermes"),
    ("opencode", "ai.opencode", "opencode"),
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct AgentSession {
    pub command: String,
    pub session: String,
}

impl Reader {
    /// -A reattaches the open session instead of starting a second conversation beside it.
    pub fn open_agent(&self, kind: &str, name: &str) -> Result<AgentSession> {
        let Some(&(_, module, program)) = AGENT_PROGRAMS.iter().find(|(known, _, _)| *known == kind) else {
            let kinds: Vec<&str> = AGENT_PROGRAMS.iter().map(|(kind, _, _)| *kind).collect();

            return Err(protocol::Error::new(ErrorCode::BadRequest, t!("state.agent.unknown", kind))
                .with_fix(t!("state.agent.unknown.fix", kinds.join(", ")))
                .into());
        };

        let project = self.project(name)?;

        self.require_agent(module)?;

        let projects = self.projects_root();
        let dir = project.path(&projects);
        let session = format!("{kind}-{}", project.name);

        let mut command: Vec<String> =
            ["tmux", "new-session", "-A", "-s", &session, "-c", &dir].iter().map(|word| word.to_string()).collect();

        for pair in registry::list(&project.environment(&projects, &self.domain())) {
            // The app hands the line to the remote shell, which would otherwise split a value on its spaces.
            command.push("-e".to_string());
            command.push(sys::shell_quote(&pair));
        }

        command.push(program.to_string());

        Ok(AgentSession { command: command.join(" "), session })
    }

    fn require_agent(&self, id: &str) -> Result<()> {
        let Some(module) = self.module(id) else {
            return Err(not_installed(id, id).into());
        };

        let status = module.status(&self.module_context(module.as_ref()))?;

        if !status.installed {
            return Err(not_installed(id, &module.manifest().name).into());
        }

        Ok(())
    }
}
