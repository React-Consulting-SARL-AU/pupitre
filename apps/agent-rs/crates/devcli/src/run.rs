use std::io::Write;
use std::sync::{Arc, Mutex};

use contract::{
    BackupRunResult, BackupStatusResult, DoctorCheck, ErrorCode, Project, ProjectActionResult, ProjectBranches, ProjectCheckout,
    ProjectState, ProjectSync, Status,
};
use gocompat::json::{Map, Value};
use gocompat::sprintf;
use i18n::t;
use protocol::{Raw, Sink};
use serde::Deserialize;
use serde_json::json;

use crate::grammar::{FOLLOW_FLAG, JSON_FLAG, usage};
use crate::remote::Caller;
use crate::render::{Failure, Printer, Stream, current, decode, first, mark, render, when};

pub struct Options<'a> {
    pub server: &'a dyn Caller,
    pub tmux: tmux::Options,
}

#[derive(Default)]
struct Request {
    verb: String,
    words: Vec<String>,
    json: bool,
    follow: bool,
    lines: i64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Lines {
    #[serde(deserialize_with = "gocompat::json::nullable")]
    lines: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Checks {
    #[serde(deserialize_with = "gocompat::json::nullable")]
    checks: Vec<DoctorCheck>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Listed {
    #[serde(deserialize_with = "gocompat::json::nullable")]
    projects: Vec<Project>,
}

type Handler = fn(&Options, &Request, &Printer) -> i32;

/// Every verb goes through the protocol handler the app calls, so a terminal and the app never see two different machines.
pub fn run(options: &Options, args: &[String], stdout: impl Write + Send + 'static, stderr: impl Write + Send + 'static) -> i32 {
    let out: Stream = Arc::new(Mutex::new(stdout));
    let err: Stream = Arc::new(Mutex::new(stderr));

    let asked = match parse(args) {
        Ok(asked) => asked,
        Err(refusal) => return Printer { out, err, json: false }.usage(&refusal),
    };

    let printer = Printer { out, err, json: asked.json };

    if asked.verb.is_empty() {
        let _ = printer.err.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).write_all(usage().as_bytes());

        return 2;
    }

    let Some(handler) = verb(&asked.verb) else {
        return printer.usage(&t!("devcli.command.unknown", asked.verb.as_str()));
    };

    handler(options, &asked, &printer)
}

fn parse(args: &[String]) -> Result<Request, String> {
    let mut asked = Request::default();
    let mut index = 0;

    while index < args.len() {
        let argument = args[index].as_str();

        match argument {
            JSON_FLAG => asked.json = true,
            FOLLOW_FLAG | "--follow" => asked.follow = true,
            "-n" | "--lines" => {
                index += 1;
                asked.lines = at(args, index).parse().map_err(|_| t!("devcli.lines.expected"))?;
            }
            _ if argument.starts_with('-') => return Err(t!("cli.option.unknown", argument)),
            _ if asked.verb.is_empty() => asked.verb = argument.to_string(),
            _ => asked.words.push(argument.to_string()),
        }

        index += 1;
    }

    Ok(asked)
}

fn verb(name: &str) -> Option<Handler> {
    let handler: Handler = match name {
        "up" => |options, asked, out| action(options, asked, out, "project.up"),
        "down" => |options, asked, out| action(options, asked, out, "project.down"),
        "restart" => |options, asked, out| action(options, asked, out, "project.restart"),
        "status" => run_status,
        "logs" => run_logs,
        "sync" => run_sync,
        "attach" => run_attach,
        "branch" => run_branch,
        "db" => run_db,
        "doctor" => run_doctor,
        "backup" => run_backup,
        _ => return None,
    };

    Some(handler)
}

fn call(options: &Options, cmd: &str, params: Value, emit: Option<Sink>) -> Result<Raw, protocol::Error> {
    options.server.call(cmd, &params, emit)
}

fn action(options: &Options, asked: &Request, out: &Printer, cmd: &str) -> i32 {
    let name = match target(asked) {
        Ok(name) => name,
        Err(refusal) => return out.usage(&refusal),
    };

    let mut params = Map::new();
    params.insert("name".into(), json!(name));

    let process = at(&asked.words, 1);
    if !process.is_empty() {
        params.insert("process".into(), json!(process));
    }

    match call(options, cmd, Value::Object(params), None) {
        Ok(result) => render(out, &result, |value: ProjectActionResult| out.project_action(name, &value, &bare_of(options, &value))),
        Err(error) => out.failure(&error),
    }
}

fn run_status(options: &Options, _: &Request, out: &Printer) -> i32 {
    match call(options, "status", Value::Null, None) {
        Ok(result) => render(out, &result, |value: Status| out.status(&value)),
        Err(error) => out.failure(&error),
    }
}

fn run_logs(options: &Options, asked: &Request, out: &Printer) -> i32 {
    let name = match target(asked) {
        Ok(name) => name,
        Err(refusal) => return out.usage(&refusal),
    };

    let process = match process_of(options, name, at(&asked.words, 1)) {
        Ok(process) => process,
        Err(error) => return out.failure(&*error),
    };

    let mut params = Map::new();
    params.insert("name".into(), json!(name));
    params.insert("process".into(), json!(process));
    params.insert("follow".into(), json!(asked.follow));

    if asked.lines > 0 {
        params.insert("lines".into(), json!(asked.lines));
    }

    match call(options, "project.logs", Value::Object(params), Some(out.log_sink())) {
        Ok(result) => render(out, &result, |value: Lines| value.lines.iter().for_each(|line| out.line(line))),
        Err(error) => out.failure(&error),
    }
}

fn run_sync(options: &Options, asked: &Request, out: &Printer) -> i32 {
    let name = match target(asked) {
        Ok(name) => name,
        Err(refusal) => return out.usage(&refusal),
    };

    match call(options, "project.sync", json!({ "name": name }), None) {
        Ok(result) => render(out, &result, |value: ProjectSync| {
            let pulled = if value.pulled { t!("devcli.sync.pulled") } else { t!("devcli.sync.uptodate") };
            let installed = if value.installed { t!("devcli.sync.installed") } else { t!("devcli.sync.unchanged") };
            let state = gocompat::json::to_value(&value.state);

            out.line(&format!("{name} · {pulled} · {installed} · {}", state.as_str().unwrap_or_default()));
        }),
        Err(error) => out.failure(&error),
    }
}

/// Prints the command rather than attaching: pupitred answers on a channel that has no terminal.
fn run_attach(options: &Options, asked: &Request, out: &Printer) -> i32 {
    let name = match target(asked) {
        Ok(name) => name,
        Err(refusal) => return out.usage(&refusal),
    };

    let process = match process_of(options, name, at(&asked.words, 1)) {
        Ok(process) => process,
        Err(error) => return out.failure(&*error),
    };

    let command = format!("tmux attach-session -t {}", tmux::target(&options.tmux, &registry::window(name, &process)));

    if out.json {
        return out.raw(&json!({ "command": command }));
    }

    out.line(&command);

    0
}

fn run_branch(options: &Options, asked: &Request, out: &Printer) -> i32 {
    match asked.words.as_slice() {
        [] => branch_of_each(options, out),
        [name] => branches_of(options, name, out),
        [name, branch, ..] => checkout(options, name, branch, out),
    }
}

fn branch_of_each(options: &Options, out: &Printer) -> i32 {
    match call(options, "status", Value::Null, None) {
        Ok(result) => render(out, &result, |value: Status| {
            for project in value.projects.unwrap_or_default() {
                out.line(&sprintf!("%-24s %s", project.name, project.branch));
            }
        }),
        Err(error) => out.failure(&error),
    }
}

fn branches_of(options: &Options, name: &str, out: &Printer) -> i32 {
    match call(options, "project.branches", json!({ "name": name }), None) {
        Ok(result) => render(out, &result, |value: ProjectBranches| {
            if !value.repo {
                out.line(&t!("devcli.branch.norepo", name));

                return;
            }

            out.line(&format!("{name} · {}{}", value.current, when(value.dirty, &format!(" · {}", t!("devcli.branch.dirty")))));

            for branch in value.local.unwrap_or_default() {
                out.line(&format!("  {} {branch}", current(branch == value.current)));
            }
        }),
        Err(error) => out.failure(&error),
    }
}

fn checkout(options: &Options, name: &str, branch: &str, out: &Printer) -> i32 {
    match call(options, "project.checkout", json!({ "name": name, "branch": branch }), None) {
        Ok(result) => render(out, &result, |value: ProjectCheckout| out.line(&format!("{name} · {}", value.branch))),
        Err(error) => out.failure(&error),
    }
}

fn database_command(word: &str) -> Option<&'static str> {
    match word {
        "url" => Some("db.url"),
        "shell" => Some("db.shell"),
        "dump" => Some("db.dump"),
        "import" => Some("db.import"),
        _ => None,
    }
}

fn run_db(options: &Options, asked: &Request, out: &Printer) -> i32 {
    let Some(word) = asked.words.first() else {
        return out.usage(&t!("devcli.db.expected"));
    };

    let Some(cmd) = database_command(word) else {
        return out.usage(&t!("devcli.db.unknown", word.as_str()));
    };

    let engine = match engine_of(options, asked) {
        Ok(engine) => engine,
        Err(error) => return out.failure(&*error),
    };

    let mut params = Map::new();
    params.insert("engine".into(), json!(engine));

    if let Some(name) = asked.words.get(2) {
        params.insert("name".into(), json!(name));
    }

    match call(options, cmd, Value::Object(params), None) {
        Ok(result) => render(out, &result, |value: Option<Map<String, Value>>| {
            let value = value.unwrap_or_default();

            for key in ["url", "command", "path"] {
                if let Some(Value::String(text)) = value.get(key) {
                    out.line(text);
                }
            }

            if let Some(Value::Array(imported)) = value.get("imported") {
                imported.iter().for_each(|dump| out.line(&printed(dump)));
            }
        }),
        Err(error) => out.failure(&error),
    }
}

/// fmt.Sprint of what json.Unmarshal put into an any.
fn printed(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => sprintf!("%v", number.as_f64().unwrap_or_default()),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => "<nil>".into(),
        other => gocompat::json::marshal_string(other),
    }
}

fn engine_of(options: &Options, asked: &Request) -> Result<String, Failure> {
    if let Some(engine) = asked.words.get(1) {
        return Ok(engine.clone());
    }

    let result = call(options, "status", Value::Null, None)?;
    let status: Status = decode(&result)?;

    let engines: Vec<String> =
        status.services.unwrap_or_default().iter().filter_map(|service| service.id.strip_prefix("db.").map(str::to_string)).collect();

    match engines.as_slice() {
        [engine] => Ok(engine.clone()),
        _ => Err(protocol::Error::new(ErrorCode::BadRequest, t!("devcli.engine.expected"))
            .with_fix(t!("devcli.engine.expected.fix", asked.words[0].as_str()))
            .into()),
    }
}

fn run_backup(options: &Options, asked: &Request, out: &Printer) -> i32 {
    match at(&asked.words, 0) {
        "now" => match call(options, "backup.run", Value::Null, Some(out.step_sink())) {
            Ok(result) => render(out, &result, |value: BackupRunResult| out.backup_run(&value)),
            Err(error) => out.failure(&error),
        },
        "status" => match call(options, "backup.status", Value::Null, None) {
            Ok(result) => render(out, &result, |value: BackupStatusResult| out.backup_status(&value)),
            Err(error) => out.failure(&error),
        },
        _ => out.usage(&t!("devcli.backup.expected")),
    }
}

fn run_doctor(options: &Options, _: &Request, out: &Printer) -> i32 {
    let result = match call(options, "doctor", Value::Null, None) {
        Ok(result) => result,
        Err(error) => return out.failure(&error),
    };

    let checks: Checks = match decode(&result) {
        Ok(checks) => checks,
        Err(error) => return out.failure(&*error),
    };

    if out.json {
        return out.raw(&result);
    }

    for check in &checks.checks {
        out.line(&sprintf!("%s %-32s %s", mark(check.ok), check.name.as_str(), first(&[&check.message, &check.fix])));
    }

    i32::from(checks.checks.iter().any(|check| !check.ok))
}

fn target(asked: &Request) -> Result<&str, String> {
    asked.words.first().map(String::as_str).ok_or_else(|| t!("devcli.project.expected", asked.verb.as_str()))
}

/// The projects with no process among those an action left stopped: "stopped" alone would read as a start that failed.
fn bare_of(options: &Options, result: &ProjectActionResult) -> Vec<String> {
    let stopped = |state: &ProjectState| *state == ProjectState::Stopped;
    if !stopped(&result.state) && !result.projects.iter().any(|project| stopped(&project.state)) {
        return Vec::new();
    }

    let Ok(answer) = call(options, "project.list", Value::Null, None) else {
        return Vec::new();
    };

    let listed: Listed = decode(&answer).unwrap_or_default();

    listed
        .projects
        .into_iter()
        .filter(|project| project.processes.as_deref().is_some_and(<[_]>::is_empty))
        .map(|project| project.name)
        .collect()
}

fn process_of(options: &Options, name: &str, process: &str) -> Result<String, Failure> {
    if !process.is_empty() {
        return Ok(process.to_string());
    }

    let result = call(options, "project.list", Value::Null, None)?;
    let listed: Listed = decode(&result)?;

    let declared = listed.projects.iter().find(|project| project.name == name);
    let first = declared.and_then(|project| project.processes.as_deref()?.first());

    match first {
        Some(process) => Ok(process.id.clone()),
        None if declared.is_some() => {
            Err(protocol::Error::new(ErrorCode::BadRequest, t!("devcli.project.bare", name)).with_fix(t!("devcli.project.bare.fix")).into())
        }
        None => Err(protocol::Error::new(ErrorCode::ProjectNotFound, t!("registry.project.unknown", name))
            .with_fix(t!("devcli.project.unknown.fix"))
            .into()),
    }
}

fn at(args: &[String], index: usize) -> &str {
    args.get(index).map_or("", String::as_str)
}
