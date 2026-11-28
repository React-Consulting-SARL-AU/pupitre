use std::sync::Arc;

use modtest::{FakeSys, Passing};
use modules::Registry;

use super::*;

const AGENT_PROJECTS: &str =
    "web|web|-|bun|127.0.0.1|3000|web|bun run dev --port 3000\napi|api/server|-|bun|127.0.0.1|3001|api|bun run dev\n";

const AGENTS: [&str; 7] = ["ai.claude", "ai.codex", "ai.cursor", "ai.gemini", "ai.copilot", "ai.opencode", "ai.hermes"];

fn agent_reader(fake: &FakeSys, installed: &[&str]) -> Reader {
    let mut registry = Registry::new();

    for id in AGENTS {
        registry.register(Passing::new(id));
    }

    for id in installed {
        fake.lock().packages.insert(id.replace('.', "-"), "1.0".into());
    }

    Reader::new(Options { sys: Some(Arc::new(fake.clone())), registry: Some(Arc::new(registry)), ..Options::default() })
}

fn agent_machine() -> FakeSys {
    let fake = FakeSys::new();
    fake.lock().files.insert("/etc/pupitre/projects.conf".into(), AGENT_PROJECTS.as_bytes().to_vec());

    fake
}

fn project_environment(name: &str, port: i64) -> String {
    let upper = name.to_uppercase();

    [
        "-e 'PUPITRE=1'".to_string(),
        format!("-e 'PUPITRE_PROCESS_{upper}_PORT={port}'"),
        format!("-e 'PUPITRE_PROCESS_{upper}_PORT_RANGE={port}-{port}'"),
        format!("-e 'PUPITRE_PROCESS_{upper}_URL=http://127.0.0.1:{port}'"),
        format!("-e 'PUPITRE_PROJECT={name}'"),
        "-e 'PUPITRE_PROJECTS_DIR=/home/dev/projects'".to_string(),
        format!("-e 'PUPITRE_PROJECT_DIR=/home/dev/projects/{name}'"),
        format!("-e 'PUPITRE_PROJECT_URL=http://127.0.0.1:{port}'"),
    ]
    .join(" ")
}

#[test]
fn each_agent_opens_in_the_project_folder_with_its_environment() {
    let reader = agent_reader(&agent_machine(), &AGENTS);
    let env = project_environment("web", 3000);

    for (kind, program) in [
        ("claude", "claude"),
        ("codex", "codex"),
        ("hermes", "hermes"),
        ("cursor", "cursor-agent"),
        ("opencode", "opencode"),
        ("gemini", "gemini"),
        ("copilot", "copilot"),
    ] {
        let opened = reader.open_agent(kind, "web").unwrap_or_else(|error| panic!("{kind}: {error}"));

        assert_eq!(opened.command, format!("tmux new-session -A -s {kind}-web -c /home/dev/projects/web {env} {program}"), "{kind}");
        assert_eq!(opened.session, format!("{kind}-web"));
    }
}

#[test]
fn the_folder_follows_the_registry() {
    let opened = agent_reader(&agent_machine(), &["ai.claude"]).open_agent("claude", "api").unwrap();

    assert_eq!(
        opened.command,
        format!("tmux new-session -A -s claude-api -c /home/dev/projects/api {} claude", project_environment("api", 3001))
    );
}

#[test]
fn opening_refuses_what_is_not_there() {
    let reader = agent_reader(&agent_machine(), &["ai.claude"]);

    for (kind, project, want) in [
        ("aider", "web", ErrorCode::BadRequest),
        ("claude", "absent", ErrorCode::ProjectNotFound),
        ("codex", "web", ErrorCode::ServiceNotFound),
    ] {
        let error = reader.open_agent(kind, project).expect_err("refused");
        let refused = error.downcast_ref::<protocol::Error>().unwrap_or_else(|| panic!("{kind}/{project}: got {error}"));

        assert_eq!(refused.code, want, "{kind}/{project}");
        assert!(!refused.fix.is_empty(), "{kind}/{project}: a refusal carries a fix");
    }
}
