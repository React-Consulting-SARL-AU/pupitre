use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use contract::{ErrorCode, ProcessState, Project, ProjectGitStatus, ProjectProcess, ProjectPull, ServiceStatus};
use devcli::Caller;
use gocompat::json::{self, Map, RawValue, Value, is_zero, nullable};
use i18n::t;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::ports;
use crate::screen::plain;
use crate::server::{Annotations, Error, Tool, ToolResult, describe, text};

/// Under Codex's own 60-second limit on a tool call, so a slow start still answers.
pub const DEFAULT_WAIT: i64 = 45;
pub const MAX_WAIT: i64 = 300;

pub const DEFAULT_LINES: i64 = 200;
pub const MAX_LINES: i64 = 2000;

const POLL_EVERY: Duration = Duration::from_secs(1);
const FAILED_TAIL: i64 = 40;

const ALL_PROJECTS: &str = "all";

/// The instructions ride in every session's context: past this, the model asks project_list.
const INSTRUCTED_PROJECTS: usize = 30;

/// Read by the model like the tools' descriptions: one language for the whole contract.
pub const INSTRUCTIONS: &str = "Pupitre drives this server's projects and services. Start, stop and restart a dev server with these tools, \
never by hand: a second process would take its port. Read its logs with project_logs. To look at a page, drive the playwright \
MCP server's browser on the project's local address. Take a new process's port from port_list. Read and change the server's databases with db_list and db_query, never by asking \
the owner for a password or for sudo.";

pub type Sleep = Arc<dyn Fn(Duration) + Send + Sync>;
pub type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;

#[derive(Clone)]
pub struct Toolbox {
    pub agent: Arc<dyn Caller>,
    pub sleep: Sleep,
    pub now: Clock,
}

#[derive(Default, Deserialize)]
struct Listed {
    #[serde(default, deserialize_with = "nullable")]
    projects: Vec<Project>,
}

/// The snapshot without its sessions, each part as the agent wrote it.
#[derive(Deserialize, Serialize)]
struct Overview {
    #[serde(skip_serializing_if = "Option::is_none")]
    machine: Option<Box<RawValue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    services: Option<Box<RawValue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    projects: Option<Box<RawValue>>,
}

#[derive(Default, Deserialize)]
struct Logged {
    #[serde(default, deserialize_with = "nullable")]
    lines: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    #[serde(default, deserialize_with = "nullable")]
    project: String,
    #[serde(default, deserialize_with = "nullable")]
    process: String,
}

impl Target {
    fn params(&self) -> Map<String, Value> {
        let mut params = Map::new();
        params.insert("name".into(), Value::from(self.project.clone()));

        if !self.process.is_empty() {
            params.insert("process".into(), Value::from(self.process.clone()));
        }

        params
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Waited {
    #[serde(default, deserialize_with = "nullable")]
    project: String,
    #[serde(default, deserialize_with = "nullable")]
    process: String,
    #[serde(rename = "wait_seconds", default)]
    wait: Option<i64>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Lined {
    #[serde(default, deserialize_with = "nullable")]
    project: String,
    #[serde(default, deserialize_with = "nullable")]
    process: String,
    #[serde(default, deserialize_with = "nullable")]
    lines: i64,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pull {
    #[serde(default, deserialize_with = "nullable")]
    project: String,
    #[serde(default)]
    restart: Option<bool>,
    #[serde(rename = "wait_seconds", default)]
    wait: Option<i64>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    #[serde(default, deserialize_with = "nullable")]
    project: String,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Service {
    #[serde(default, deserialize_with = "nullable")]
    service: String,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ServiceLines {
    #[serde(default, deserialize_with = "nullable")]
    service: String,
    #[serde(default, deserialize_with = "nullable")]
    lines: i64,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Query {
    #[serde(default, deserialize_with = "nullable")]
    engine: String,
    #[serde(default, deserialize_with = "nullable")]
    database: String,
    #[serde(default, deserialize_with = "nullable")]
    query: String,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Engine {
    #[serde(default, deserialize_with = "nullable")]
    engine: String,
}

#[derive(Default, Deserialize)]
struct Configured {
    #[serde(default, deserialize_with = "nullable")]
    values: Map<String, Value>,
}

#[derive(Default, Deserialize)]
struct Machine {
    #[serde(default, deserialize_with = "nullable")]
    projects: Vec<Project>,
    #[serde(default, deserialize_with = "nullable")]
    services: Vec<ServiceStatus>,
}

#[derive(Default, Deserialize)]
struct Queried {
    #[serde(default, deserialize_with = "nullable")]
    output: String,
    #[serde(default, deserialize_with = "nullable")]
    truncated: bool,
    #[serde(default, deserialize_with = "nullable")]
    failed: bool,
}

#[derive(Default, Serialize)]
struct Settled {
    project: String,
    state: String,
    processes: Vec<SettledProcess>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    logs: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "is_zero")]
    note: String,
}

#[derive(Serialize)]
struct SettledProcess {
    id: String,
    state: String,
    #[serde(skip_serializing_if = "is_zero")]
    port: i64,
    #[serde(skip_serializing_if = "is_zero")]
    url: String,
}

#[derive(Default, Serialize)]
struct Pulled {
    #[serde(flatten)]
    settled: Settled,
    pulled: bool,
    #[serde(skip_serializing_if = "is_zero")]
    branch: String,
    #[serde(skip_serializing_if = "is_zero")]
    commit: String,
    #[serde(skip_serializing_if = "is_zero")]
    dirty: bool,
    restarted: Vec<String>,
}

impl Toolbox {
    pub fn tools(&self) -> Vec<Tool> {
        vec![
            self.status(),
            self.project_list(),
            self.project_action(
                "project_start",
                "Start a project",
                "project.up",
                "Start a project's dev processes in Pupitre's tmux session, then wait until each one is online or failed. A failed process comes back with the end of its log. Never start a dev server by hand: it doubles the process and holds its port.",
            ),
            self.project_action(
                "project_restart",
                "Restart a project",
                "project.restart",
                "Restart a project's dev processes with the environment Pupitre gives them now, then wait until each one is online or failed. A failed process comes back with the end of its log.",
            ),
            self.project_stop(),
            self.project_logs(),
            self.project_pull(),
            self.project_git_status(),
            self.service_action(
                "service_start",
                "Start a service",
                "service.start",
                "Start one of the server's services (a database, Mailpit, …) by its id, as status lists it.",
            ),
            self.service_action("service_stop", "Stop a service", "service.stop", "Stop one of the server's services by its id, as status lists it."),
            self.service_action(
                "service_restart",
                "Restart a service",
                "service.restart",
                "Restart one of the server's services by its id, as status lists it.",
            ),
            self.service_logs(),
            self.port_list(),
            self.db_list(),
            self.db_query(),
            self.doctor(),
        ]
    }

    /// Read once per session: a model working in a clone on another computer learns that its code runs here.
    pub fn instructions(&self) -> String {
        let Ok(listed) = self.call("project.list", Map::new()).and_then(|answer| as_type::<Listed>(&answer)) else {
            return INSTRUCTIONS.into();
        };

        if listed.projects.is_empty() {
            return INSTRUCTIONS.into();
        }

        let mut text = String::from(INSTRUCTIONS);

        text.push_str(
            "\n\nThe projects on this server. When the repository you work in is one of these, possibly cloned on another computer, \
its dev servers run here: push your commits, then project_pull fetches them and restarts what was running. \
A public address behind Pupitre's access gate refuses a client that does not send the device's Pupitre-Key header, a mobile app among them.\n",
        );

        for project in listed.projects.iter().take(INSTRUCTED_PROJECTS) {
            let _ = write!(text, "- {}, in {}", project.name, project.path);

            if !project.repo.is_empty() {
                let _ = write!(text, ", from {}", project.repo);
            }

            if !project.branch.is_empty() {
                let _ = write!(text, " (branch {})", project.branch);
            }

            if processes_of(project).is_empty() {
                text.push_str(", no process: nothing to start");
            }

            text.push('\n');

            for process in processes_of(project) {
                let _ = write!(text, "  - {}: {}:{}", process.id, process.host, process.port);

                if !process.url.is_empty() {
                    let _ = write!(text, ", {}, {}", process.url, exposure(project, process));
                }

                text.push('\n');
            }
        }

        if listed.projects.len() > INSTRUCTED_PROJECTS {
            let _ = writeln!(text, "- and {} more: project_list names them all.", listed.projects.len() - INSTRUCTED_PROJECTS);
        }

        text.trim_end_matches('\n').to_string()
    }

    fn status(&self) -> Tool {
        let toolbox = self.clone();

        tool(
            "status",
            "Server status",
            "The machine with its processor use (cpu_percent, 0 to 100 over all its cores), its memory (ram_used_mb of ram_total_mb) and its disk (disk_free_gb of disk_total_gb), its services, and its projects with the state of each process (online, starting, failed, stopped), its port and its address.",
            object(&[], &[]),
            READ_ONLY,
            move |raw| {
                decode::<Nothing>(raw)?;

                let snapshot = toolbox.call("snapshot", Map::new())?;
                let overview: Overview = json::unmarshal(snapshot.get().as_bytes())?;

                encoded(&json::raw(&overview))
            },
        )
    }

    fn project_list(&self) -> Tool {
        let toolbox = self.clone();

        tool(
            "project_list",
            "List projects",
            "Every project registered in Pupitre, its folder, its processes with their command, host, port, the span of ports each reserves, public routes and state. A project with an empty processes list starts nothing: a library or a folder other projects use.",
            object(&[], &[]),
            READ_ONLY,
            move |raw| {
                decode::<Nothing>(raw)?;

                toolbox.relay("project.list", Map::new())
            },
        )
    }

    fn project_action(&self, name: &str, title: &str, cmd: &'static str, description: &str) -> Tool {
        let toolbox = self.clone();
        let wait = integer(
            &format!("How long to wait for the processes to settle, 0 to return at once. Default {DEFAULT_WAIT}, at most {MAX_WAIT}."),
            0,
            MAX_WAIT,
        );

        tool(
            name,
            title,
            description,
            object(&[("project", project_property()), ("process", process_property()), ("wait_seconds", wait)], &["project"]),
            Annotations { idempotent: cmd == "project.up", ..Annotations::default() },
            move |raw| {
                let asked = decode::<Waited>(raw)?;
                let target = Target { project: asked.project, process: asked.process };

                let answer = toolbox.call(cmd, target.params())?;
                if target.project == ALL_PROJECTS {
                    return encoded(&answer);
                }

                indented(&toolbox.settled(&target, wait_of(asked.wait))?)
            },
        )
    }

    fn project_stop(&self) -> Tool {
        let toolbox = self.clone();

        tool(
            "project_stop",
            "Stop a project",
            "Stop a project's dev processes, or only the one named.",
            object(&[("project", project_property()), ("process", process_property())], &["project"]),
            Annotations { idempotent: true, ..Annotations::default() },
            move |raw| {
                let asked = decode::<Target>(raw)?;

                toolbox.relay("project.down", asked.params())
            },
        )
    }

    fn project_logs(&self) -> Tool {
        let toolbox = self.clone();
        let lines = integer(&format!("How many lines per process. Default {DEFAULT_LINES}, at most {MAX_LINES}."), 1, MAX_LINES);

        tool(
            "project_logs",
            "Read a project's logs",
            "The last lines a project's dev processes wrote, every process of the project unless one is named. Each start begins with a '=== pupitre up <time> ===' line.",
            object(&[("project", project_property()), ("process", process_property()), ("lines", lines)], &["project"]),
            READ_ONLY,
            move |raw| {
                let asked = decode::<Lined>(raw)?;

                let project = toolbox.project(&asked.project)?;
                let processes = chosen(&project, &asked.process)?;
                let lines = if asked.lines > 0 { asked.lines.min(MAX_LINES) } else { DEFAULT_LINES };

                let mut text = String::new();

                if processes.is_empty() {
                    let _ = writeln!(text, "{NO_PROCESS}");
                }

                for process in processes {
                    let _ = writeln!(text, "── {}/{} · {}", project.name, process.id, name_of(&process.state));

                    match toolbox.logs(&project.name, &process.id, lines) {
                        Ok(logged) => logged.iter().for_each(|line| {
                            let _ = writeln!(text, "{line}");
                        }),
                        Err(error) => {
                            let _ = writeln!(text, "{}", describe(&*error));
                        }
                    }
                }

                Ok(crate::server::text(text))
            },
        )
    }

    fn project_pull(&self) -> Tool {
        let toolbox = self.clone();
        let wait = integer(
            &format!("How long to wait for the restarted processes to settle. Default {DEFAULT_WAIT}, at most {MAX_WAIT}."),
            0,
            MAX_WAIT,
        );

        tool(
            "project_pull",
            "Pull a project's code",
            "Fetch the commits pushed to the project's branch into its folder on this server (git pull --rebase --autostash), \
then restart the processes that were not stopped and wait until each one is online or failed. \
Use it after pushing from a clone on another computer: the server does not see a commit that was not pushed.",
            object(
                &[
                    ("project", json!({"type": "string", "description": "The project's name, as project_list gives it."})),
                    ("restart", json!({"type": "boolean", "description": "Restart the processes that were not stopped. Default true."})),
                    ("wait_seconds", wait),
                ],
                &["project"],
            ),
            Annotations { open_world: true, ..Annotations::default() },
            move |raw| {
                let asked = decode::<Pull>(raw)?;

                let project = toolbox.project(&asked.project)?;
                let fetched: ProjectPull = as_type(&toolbox.call("project.pull", named(&project.name))?)?;

                let mut report = Pulled { pulled: fetched.pulled, ..Pulled::default() };

                if let Ok(git) = toolbox.git_status(&project.name) {
                    (report.branch, report.commit, report.dirty) = (git.current, git.subject, git.dirty);
                }

                if asked.restart.unwrap_or(true) {
                    for process in processes_of(&project).iter().filter(|process| process.state != ProcessState::Stopped) {
                        toolbox.call("project.restart", Target { project: project.name.clone(), process: process.id.clone() }.params())?;
                        report.restarted.push(process.id.clone());
                    }
                }

                let wait = if report.restarted.is_empty() { Duration::ZERO } else { wait_of(asked.wait) };
                report.settled = toolbox.settled(&Target { project: project.name.clone(), process: String::new() }, wait)?;

                indented(&report)
            },
        )
    }

    fn project_git_status(&self) -> Tool {
        let toolbox = self.clone();

        tool(
            "project_git_status",
            "Read a project's git state",
            "The branch checked out in the project's folder on this server, its upstream, how many commits it is behind and ahead, whether files changed, and the last commit's subject.",
            object(&[("project", json!({"type": "string", "description": "The project's name, as project_list gives it."}))], &["project"]),
            READ_ONLY,
            move |raw| {
                let asked = decode::<Named>(raw)?;

                toolbox.relay("project.git_status", named(&asked.project))
            },
        )
    }

    fn service_action(&self, name: &str, title: &str, cmd: &'static str, description: &str) -> Tool {
        let toolbox = self.clone();

        tool(
            name,
            title,
            description,
            object(&[("service", service_property())], &["service"]),
            Annotations { idempotent: cmd != "service.restart", ..Annotations::default() },
            move |raw| {
                let asked = decode::<Service>(raw)?;

                toolbox.relay(cmd, params(&[("id", Value::from(asked.service))]))
            },
        )
    }

    fn service_logs(&self) -> Tool {
        let toolbox = self.clone();
        let lines = integer(&format!("How many lines. Default {DEFAULT_LINES}, at most {MAX_LINES}."), 1, MAX_LINES);

        tool(
            "service_logs",
            "Read a service's logs",
            "The last lines of a service's journal, by its id as status lists it.",
            object(&[("service", service_property()), ("lines", lines)], &["service"]),
            READ_ONLY,
            move |raw| {
                let asked = decode::<ServiceLines>(raw)?;
                let lines = if asked.lines > 0 { asked.lines.min(MAX_LINES) } else { DEFAULT_LINES };

                let answer = toolbox.call("service.logs", params(&[("id", Value::from(asked.service)), ("lines", Value::from(lines))]))?;
                let logged: Logged = as_type(&answer)?;

                Ok(text(logged.lines.join("\n")))
            },
        )
    }

    fn port_list(&self) -> Tool {
        let toolbox = self.clone();

        tool(
            "port_list",
            "List reserved ports",
            "Every port this server's projects and services reserve, by number: the port or its span (port to last_port), whose it is, \
its state now, its web addresses, held_by when another project's process listens on it, and shares_with when two reservations overlap. \
next_free is a span nothing reserves: take it for a new process instead of guessing a number.",
            object(&[], &[]),
            READ_ONLY,
            move |raw| {
                decode::<Nothing>(raw)?;

                let machine: Machine = as_type(&toolbox.call("status", Map::new())?)?;

                indented(&ports::reserved(&machine.projects, &machine.services))
            },
        )
    }

    fn db_list(&self) -> Tool {
        let toolbox = self.clone();

        tool(
            "db_list",
            "List databases",
            "The databases of the server's PostgreSQL, MySQL/MariaDB or MongoDB, the engine's own left out, with the size in bytes and \
the number of tables (collections on MongoDB) of each. Query one with db_query. Deleting or exporting a whole database is not \
open here: the pupitre MCP server of the owner's computer has db_drop and db_export, which wait for the owner's answer.",
            object(&[("engine", json!({"type": "string", "description": "postgres, mysql (MySQL or MariaDB) or mongodb."}))], &["engine"]),
            READ_ONLY,
            move |raw| {
                let asked = decode::<Engine>(raw)?;

                toolbox.open_to_agents(&asked.engine)?;
                toolbox.relay("db.list", params(&[("engine", Value::from(asked.engine))]))
            },
        )
    }

    /// The owner's choice for db_query holds for the names too; the app reads db.list whatever it says.
    fn open_to_agents(&self, engine: &str) -> Result<(), Error> {
        let Ok(answer) = self.call("module.config", params(&[("id", Value::from(format!("db.{engine}")))])) else {
            return Ok(());
        };
        let held: Configured = as_type(&answer)?;

        if held.values.get("ai_access") != Some(&Value::Bool(false)) {
            return Ok(());
        }

        Err(protocol::Error::new(ErrorCode::AccessRefused, t!("db.query.refused", engine))
            .with_fix(t!("db.query.refused.fix", engine))
            .into())
    }

    fn db_query(&self) -> Tool {
        let toolbox = self.clone();
        let limits = &*contract::DB_QUERY;

        tool(
            "db_query",
            "Query a database",
            "Run SQL on the server's PostgreSQL or MySQL/MariaDB, a mongosh script on its MongoDB, or commands on its Redis, \
as the application account, and read what the engine's client prints. SQL statements may follow one another and stop at the first error. \
A mongosh script answers with its last expression: end a find with .toArray(). Redis takes one command per line, each answered in turn. \
The owner can turn this off per database in the Pupitre app.",
            object(
                &[
                    ("engine", json!({"type": "string", "description": "postgres, mysql (MySQL or MariaDB), mongodb or redis."})),
                    (
                        "database",
                        json!({
                            "type": "string",
                            "description": "The database, as the engine names it; for redis its number, 0 to 15. \
                        Left out: postgres, mysql, admin or 0, from which the others are listed.",
                        }),
                    ),
                    (
                        "query",
                        json!({
                            "type": "string",
                            "description": "SQL for postgres and mysql, a mongosh script for mongodb, commands one per line for redis.",
                            "minLength": 1,
                            "maxLength": limits.query_max_length,
                        }),
                    ),
                ],
                &["engine", "query"],
            ),
            Annotations { destructive: true, ..Annotations::default() },
            move |raw| {
                let asked = decode::<Query>(raw)?;

                let mut sent = params(&[("engine", Value::from(asked.engine)), ("query", Value::from(asked.query))]);
                if !asked.database.is_empty() {
                    sent.insert("name".into(), Value::from(asked.database));
                }

                let queried: Queried = as_type(&toolbox.call("db.query", sent)?)?;

                let mut answer =
                    if queried.output.trim().is_empty() { "The statement ran and printed nothing.".to_string() } else { queried.output };

                if queried.truncated {
                    answer = format!(
                        "{}\n[Cut at {} bytes: narrow the query with LIMIT, fewer columns or a projection.]",
                        answer.trim_end_matches('\n'),
                        contract::DB_QUERY.output_max_bytes
                    );
                }

                Ok(ToolResult { is_error: queried.failed, ..text(answer) })
            },
        )
    }

    fn doctor(&self) -> Tool {
        let toolbox = self.clone();

        tool(
            "doctor",
            "Check the server",
            "Pupitre's checks of the machine: each one passed or not, with the fix to apply when it did not.",
            object(&[], &[]),
            READ_ONLY,
            move |raw| {
                decode::<Nothing>(raw)?;

                toolbox.relay("doctor", Map::new())
            },
        )
    }

    /// Polls the registry rather than following a log: online is a port that answers, which only the agent reads.
    fn settled(&self, asked: &Target, wait: Duration) -> Result<Settled, Error> {
        let deadline = (self.now)() + wait;

        loop {
            let project = self.project(&asked.project)?;
            let processes = chosen(&project, &asked.process)?;

            let starting = processes.iter().any(|process| process.state == ProcessState::Starting);

            if !starting || (self.now)() >= deadline {
                let mut answer = self.report(&project, &processes);

                if starting {
                    answer.note = format!(
                        "Still starting after {} s. Call project_start again to keep waiting: it never restarts a process \
that is starting or online. project_logs shows how far it got.",
                        wait.as_secs()
                    );
                }

                return Ok(answer);
            }

            (self.sleep)(POLL_EVERY);
        }
    }

    fn report(&self, project: &Project, processes: &[ProjectProcess]) -> Settled {
        let mut answer = Settled { project: project.name.clone(), state: name_of(&project.state), ..Settled::default() };

        if processes_of(project).is_empty() {
            answer.note = NO_PROCESS.into();
        }

        for process in processes {
            answer.processes.push(SettledProcess {
                id: process.id.clone(),
                state: name_of(&process.state),
                port: process.port,
                url: process.url.clone(),
            });

            if process.state != ProcessState::Failed {
                continue;
            }

            let tail = match self.logs(&project.name, &process.id, FAILED_TAIL) {
                Ok(logged) => logged.join("\n"),
                Err(error) => describe(&*error),
            };

            answer.logs.insert(process.id.clone(), tail);
        }

        answer
    }

    fn logs(&self, project: &str, process: &str, lines: i64) -> Result<Vec<String>, Error> {
        let answer = self.call(
            "project.logs",
            params(&[("name", Value::from(project)), ("process", Value::from(process)), ("lines", Value::from(lines))]),
        )?;
        let logged: Logged = as_type(&answer)?;

        Ok(plain(&logged.lines))
    }

    fn git_status(&self, project: &str) -> Result<ProjectGitStatus, Error> {
        as_type(&self.call("project.git_status", named(project))?)
    }

    fn project(&self, name: &str) -> Result<Project, Error> {
        let listed: Listed = as_type(&self.call("project.list", Map::new())?)?;

        if let Some(project) = listed.projects.iter().find(|project| project.name == name) {
            return Ok(project.clone());
        }

        let names: Vec<&str> = listed.projects.iter().map(|project| project.name.as_str()).collect();

        Err(protocol::Error::new(ErrorCode::ProjectNotFound, t!("mcp.project.unknown", name))
            .with_fix(t!("mcp.project.unknown.fix", names.join(", ")))
            .into())
    }

    /// Limited commands only: sudo would ask the privileged session's password on a terminal this process does not have.
    fn call(&self, cmd: &str, params: Map<String, Value>) -> Result<Box<RawValue>, Error> {
        Ok(self.agent.call(cmd, &Value::Object(params), None)?)
    }

    fn relay(&self, cmd: &str, params: Map<String, Value>) -> Result<ToolResult, Error> {
        encoded(&self.call(cmd, params)?)
    }
}

const NO_PROCESS: &str = "This project has no process: there is nothing to start, stop or read the logs of.";

const READ_ONLY: Annotations = Annotations { read_only: true, destructive: false, idempotent: true, open_world: false };

fn tool(
    name: &str,
    title: &str,
    description: &str,
    input_schema: Value,
    annotations: Annotations,
    run: impl Fn(&str) -> Result<ToolResult, Error> + Send + Sync + 'static,
) -> Tool {
    Tool { name: name.into(), title: title.into(), description: description.into(), input_schema, annotations, run: Arc::new(run) }
}

fn processes_of(project: &Project) -> &[ProjectProcess] {
    project.processes.as_deref().unwrap_or_default()
}

fn exposure(project: &Project, process: &ProjectProcess) -> &'static str {
    if process.protected.unwrap_or(project.protected) { "behind Pupitre's access gate" } else { "public" }
}

fn chosen(project: &Project, process: &str) -> Result<Vec<ProjectProcess>, Error> {
    let processes = processes_of(project);

    if process.is_empty() {
        return Ok(processes.to_vec());
    }

    if let Some(found) = processes.iter().find(|candidate| candidate.id == process) {
        return Ok(vec![found.clone()]);
    }

    let ids: Vec<&str> = processes.iter().map(|candidate| candidate.id.as_str()).collect();

    Err(protocol::Error::new(ErrorCode::ProjectNotFound, t!("mcp.process.unknown", process, project.name.clone()))
        .with_fix(t!("mcp.process.unknown.fix", ids.join(", ")))
        .into())
}

fn wait_of(asked: Option<i64>) -> Duration {
    let seconds = asked.map_or(DEFAULT_WAIT, |asked| asked.clamp(0, MAX_WAIT));

    Duration::from_secs(seconds.unsigned_abs())
}

/// A state as the contract spells it on the wire.
fn name_of<T: Serialize>(state: &T) -> String {
    match json::to_value(state) {
        Value::String(name) => name,
        _ => String::new(),
    }
}

fn named(project: &str) -> Map<String, Value> {
    params(&[("name", Value::from(project))])
}

fn params(pairs: &[(&str, Value)]) -> Map<String, Value> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.clone())).collect()
}

/// json.MarshalIndent of what the agent answered: its own field order, HTML-escaped, two spaces.
fn encoded(answer: &RawValue) -> Result<ToolResult, Error> {
    let compact = escaped(answer.get());
    let raw = RawValue::from_string(compact)?;

    Ok(text(String::from_utf8_lossy(&json::marshal_indent(&raw, "", "  ")).into_owned()))
}

fn indented<T: Serialize>(value: &T) -> Result<ToolResult, Error> {
    Ok(text(String::from_utf8_lossy(&json::marshal_indent(value, "", "  ")).into_owned()))
}

/// Go's compact with HTML escaping: no space outside strings, and <, >, & and the two line separators escaped inside them.
fn escaped(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let (mut in_string, mut escaping) = (false, false);

    for char in raw.chars() {
        if !in_string && char.is_ascii_whitespace() {
            continue;
        }

        match char {
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            other => out.push(other),
        }

        if in_string && escaping {
            escaping = false;
        } else if in_string && char == '\\' {
            escaping = true;
        } else if char == '"' {
            in_string = !in_string;
        }
    }

    out
}

/// Go's DisallowUnknownFields decoder: one value read, nothing or null meaning no arguments.
fn decode<T: DeserializeOwned>(raw: &str) -> Result<T, Error> {
    let raw = match raw.trim() {
        "" | "null" => "{}",
        trimmed => trimmed,
    };

    T::deserialize(&mut serde_json::Deserializer::from_str(raw)).map_err(|error| t!("mcp.arguments.invalid", error.to_string()).into())
}

/// What the agent answered, read as T; null reads as T's zero value, as Go's json.Unmarshal leaves it.
fn as_type<T: DeserializeOwned + Default>(answer: &RawValue) -> Result<T, Error> {
    Ok(json::unmarshal::<Option<T>>(answer.get().as_bytes())?.unwrap_or_default())
}

fn project_property() -> Value {
    json!({"type": "string", "description": "The project's name, as project_list gives it; all for every project at once."})
}

fn process_property() -> Value {
    json!({"type": "string", "description": "One process of the project, by its id. Every process when left out."})
}

fn service_property() -> Value {
    json!({"type": "string", "description": "The service's id, as status lists it: db.postgres, db.redis, …"})
}

fn object(properties: &[(&str, Value)], required: &[&str]) -> Value {
    let mut schema = json!({"type": "object", "properties": params(properties), "additionalProperties": false});

    if !required.is_empty() {
        schema["required"] = json!(required);
    }

    schema
}

fn integer(description: &str, minimum: i64, maximum: i64) -> Value {
    json!({"type": "integer", "description": description, "minimum": minimum, "maximum": maximum})
}

#[cfg(test)]
mod tests;
