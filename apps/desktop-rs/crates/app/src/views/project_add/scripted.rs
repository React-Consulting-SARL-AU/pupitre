use std::io::{BufRead, BufReader, Write};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use agent_client::{AgentClient, ClientOptions, Launcher, Purpose, Refusal, Spawned};
use contract::schema::{PROJECT_BARE_CAPABILITY, PROJECT_DIR_CAPABILITY, PROJECT_REPO_CAPABILITY};
use gpui::App;
use serde_json::{Value, json};

use crate::runtime::Runtime;

const COMMANDS: [&str; 13] = [
    "hello",
    "project.add",
    "project.detect",
    "project.install",
    "project.list",
    "project.logs",
    "project.pull",
    "project.remove",
    "project.restart",
    "project.up",
    "project.update",
    "project.url",
    "snapshot",
];

/// A server that holds projects in memory: it declares, corrects, starts and removes them as the agent does.
#[derive(Default)]
pub struct Machine {
    held: Mutex<State>,
    released: Condvar,
}

#[derive(Default)]
pub struct State {
    pub projects: Vec<Value>,
    pub calls: Vec<String>,
    /// The command a start dies on.
    pub dies_on: Option<String>,
    /// Refuses the next `project.add`.
    pub refuses_add: bool,
    /// `project.pull` answers only once this goes back to false.
    pub pull_waits: bool,
}

impl Machine {
    pub fn state(&self) -> MutexGuard<'_, State> {
        self.held.lock().unwrap_or_else(|error| panic!("{error}"))
    }

    pub fn called(&self, cmd: &str) -> usize {
        self.state().calls.iter().filter(|one| *one == cmd).count()
    }

    pub fn release_pull(&self) {
        self.state().pull_waits = false;
        self.released.notify_all();
    }

    fn answer(&self, cmd: &str, params: &Value) -> Result<Value, String> {
        let mut state = self.state();
        let name = params["name"].as_str().unwrap_or_default().to_owned();
        let at = state
            .projects
            .iter()
            .position(|project| project["name"] == name.as_str());

        state.calls.push(cmd.to_owned());

        match (cmd, at) {
            ("hello", _) => {
                let mut capabilities: Vec<&str> = COMMANDS.to_vec();

                capabilities.extend([
                    PROJECT_BARE_CAPABILITY,
                    PROJECT_DIR_CAPABILITY,
                    PROJECT_REPO_CAPABILITY,
                ]);

                Ok(json!({
                    "agent_version": "9.9.9",
                    "protocol": contract::PROTOCOL_VERSION,
                    "license": "valid",
                    "capabilities": capabilities,
                }))
            }
            ("project.list", _) => Ok(json!({ "projects": state.projects })),
            ("project.add", None) if std::mem::take(&mut state.refuses_add) => {
                Err("the disk is full".to_owned())
            }
            ("project.add", None) => {
                let project = declared(params, &params["processes"]);

                state.projects.push(project.clone());

                Ok(project)
            }
            ("project.add", Some(_)) => Err(format!("a project named {name} is already declared")),
            ("project.update", Some(at)) => {
                let mut merged = state.projects[at].clone();

                for (key, value) in params["patch"].as_object().into_iter().flatten() {
                    merged[key] = value.clone();
                }

                let project = declared(&merged, &merged["processes"]);

                state.projects[at] = project.clone();

                Ok(project)
            }
            ("project.remove", Some(at)) => {
                let project = state.projects.remove(at);

                Ok(json!({ "name": name, "dir": project["dir"] }))
            }
            ("project.pull", Some(_)) => {
                while state.pull_waits {
                    state = self
                        .released
                        .wait(state)
                        .unwrap_or_else(|error| panic!("{error}"));
                }

                Ok(json!({ "pulled": true, "state": "stopped" }))
            }
            ("project.install", Some(_)) => Ok(json!({ "done": true, "installed": [] })),
            ("project.up" | "project.restart", Some(at)) => {
                let dies = state.projects[at]["processes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|process| process["cmd"].as_str() == state.dies_on.as_deref());
                let now = if dies { "failed" } else { "online" };

                state.projects[at]["state"] = json!(now);

                Ok(json!({ "state": now }))
            }
            ("project.logs", Some(_)) => Ok(json!({ "lines": ["said the process"] })),
            ("project.url", Some(_)) => Ok(json!({ "url": "http://127.0.0.1:3000" })),
            _ => Err(format!("{cmd} is not played here")),
        }
    }
}

fn declared(params: &Value, processes: &Value) -> Value {
    let processes: Vec<Value> = processes
        .as_array()
        .into_iter()
        .flatten()
        .map(|asked| {
            json!({
                "id": asked["id"],
                "cmd": asked["cmd"],
                "dir": ".",
                "path": "/home/dev/projects",
                "pkgmgr": asked["pkgmgr"],
                "host": "127.0.0.1",
                "port": asked["port"],
                "routes": [{ "label": asked["id"], "port": asked["port"] }],
                "state": "stopped",
            })
        })
        .collect();
    let mut project = json!({
        "name": params["name"],
        "dir": params["dir"],
        "path": format!("/home/dev/projects/{}", params["dir"].as_str().unwrap_or_default()),
        "processes": processes,
        "state": "stopped",
    });

    for key in ["repo", "branch", "boot"] {
        if !params[key].is_null() {
            project[key] = params[key].clone();
        }
    }

    project
}

struct Scripted(Arc<Machine>);

impl Launcher for Scripted {
    fn launch(&self, _: &str, _: Purpose) -> Result<Spawned, Refusal> {
        let dropped = |error: std::io::Error| Refusal::Dropped {
            detail: error.to_string(),
        };
        let (asked, stdin) = std::io::pipe().map_err(dropped)?;
        let (stdout, mut said) = std::io::pipe().map_err(dropped)?;
        let (stderr, _) = std::io::pipe().map_err(dropped)?;
        let machine = self.0.clone();

        std::thread::spawn(move || {
            for line in BufReader::new(asked).lines().map_while(Result::ok) {
                let Ok(request) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                let cmd = request["cmd"].as_str().unwrap_or_default();
                let reply = match machine.answer(cmd, &request["params"]) {
                    Ok(result) => json!({ "id": request["id"], "ok": true, "result": result }),
                    Err(message) => json!({
                        "id": request["id"],
                        "ok": false,
                        "error": { "code": "bad_request", "message": message },
                    }),
                };

                if writeln!(said, "{reply}").is_err() {
                    return;
                }
            }
        });

        Ok(Spawned {
            stdin: Box::new(stdin),
            stdout: Box::new(stdout),
            stderr: Box::new(stderr),
            kill: Box::new(|| {}),
            reap: Box::new(|| {}),
        })
    }
}

pub fn install(machine: &Arc<Machine>, cx: &mut App) {
    cx.global_mut::<Runtime>().client = Arc::new(AgentClient::new(
        Arc::new(Scripted(machine.clone())),
        ClientOptions::default(),
    ));
}
