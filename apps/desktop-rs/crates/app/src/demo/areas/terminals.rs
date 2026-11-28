use contract::Project;
use serde_json::{Value, json};

use super::{Answer, Demo, Refused};

fn text<'a>(params: &'a Value, key: &str) -> &'a str {
    params.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// What tmux accepts in a session name.
fn session_name(raw: &str) -> String {
    raw.chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' {
                character
            } else {
                '-'
            }
        })
        .collect()
}

fn unknown(name: &str) -> Answer {
    Err(Refused {
        code: "project_not_found",
        message: format!("no project {name} on this server"),
        fix: None,
    })
}

/// The terminals' commands; the app's scripted tmux attaches to whatever session they name.
pub fn answer(demo: &Demo, cmd: &str, params: &Value) -> Option<Answer> {
    let projects = &demo.recording.snapshot.projects;
    let name = text(params, "name");

    match cmd {
        "project.attach" => {
            let process = text(params, "process");
            let declared = projects.iter().any(|project| {
                project.name == name && project.processes.iter().any(|held| held.id == process)
            });

            if !declared {
                return Some(unknown(name));
            }

            Some(Ok(json!({
                "session": session_name(&format!("pupitre-view-{name}-{process}")),
            })))
        }
        "agent.open" => {
            let kind = text(params, "kind");
            let project = text(params, "project");
            let Some(held) = projects.iter().find(|held: &&Project| held.name == project) else {
                return Some(unknown(project));
            };
            let session = session_name(&format!("{kind}-{project}"));

            Some(Ok(json!({
                "command": format!("tmux new-session -A -s {session} -c {} {kind}", held.path),
                "session": session,
            })))
        }
        _ => None,
    }
}
