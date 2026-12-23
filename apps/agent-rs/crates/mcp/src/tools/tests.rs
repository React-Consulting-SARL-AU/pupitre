use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use contract::{ErrorCode, ProcessState, Project, ProjectProcess, ProjectState};
use devcli::Caller;
use gocompat::json::{Map, RawValue, Value};
use protocol::{Raw, Sink};
use serde_json::json;

use super::{INSTRUCTIONS, MAX_LINES, Toolbox};
use crate::server::{ToolResult, refusal};

#[derive(Default)]
struct Script {
    calls: Vec<(String, Map<String, Value>)>,
    states: Vec<[ProcessState; 2]>,
    listed: usize,
    answers: BTreeMap<String, Value>,
    refuse: BTreeMap<String, protocol::Error>,
    declared: Option<Vec<Project>>,
    /// Answers sent as written, keys in the order the agent chose.
    verbatim: BTreeMap<String, String>,
}

/// Answers project.list from a script of states, one step per poll, and every other command from a table.
#[derive(Default)]
struct Agent(Mutex<Script>);

impl Agent {
    fn with(script: Script) -> Arc<Agent> {
        Arc::new(Agent(Mutex::new(script)))
    }

    fn script(&self) -> std::sync::MutexGuard<'_, Script> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn calls(&self) -> Vec<(String, Map<String, Value>)> {
        self.script().calls.clone()
    }

    fn commands(&self) -> Vec<String> {
        self.calls().into_iter().map(|(cmd, _)| cmd).collect()
    }
}

impl Caller for Agent {
    fn call(&self, cmd: &str, params: &Value, _: Option<Sink>) -> Result<Raw, protocol::Error> {
        let Value::Object(asked) = params else {
            return Err(protocol::Error::bad_request("invalid request: /params: must be an object"));
        };

        let mut script = self.script();
        script.calls.push((cmd.to_string(), asked.clone()));

        if let Some(refused) = script.refuse.get(cmd) {
            return Err(refused.clone());
        }

        if let Some(written) = script.verbatim.get(cmd) {
            return Ok(RawValue::from_string(written.clone()).unwrap());
        }

        let answer = match (cmd, &script.declared) {
            ("project.list", Some(declared)) => json!({"projects": declared}),
            ("project.list", None) => script.projects(),
            _ => script.answers.get(cmd).cloned().unwrap_or_else(|| json!({"done": true})),
        };

        Ok(gocompat::json::raw(&answer))
    }
}

impl Script {
    fn projects(&mut self) -> Value {
        let states = match self.states.get(self.listed.min(self.states.len().saturating_sub(1))) {
            Some(states) => {
                self.listed += 1;
                *states
            }
            None => [ProcessState::Stopped, ProcessState::Stopped],
        };

        let project = Project {
            name: "flyleaf".into(),
            state: project_state(states[0]),
            processes: Some(vec![
                ProjectProcess { id: "api".into(), host: "127.0.0.1".into(), port: 5173, state: states[0], ..ProjectProcess::default() },
                ProjectProcess { id: "web".into(), host: "127.0.0.1".into(), port: 5174, state: states[1], ..ProjectProcess::default() },
            ]),
            ..Project::default()
        };

        json!({"projects": [project]})
    }
}

fn project_state(state: ProcessState) -> ProjectState {
    serde_json::from_value(serde_json::to_value(state).unwrap()).unwrap()
}

#[derive(Clone)]
struct Clock {
    start: Instant,
    slept: Arc<Mutex<Duration>>,
}

impl Clock {
    fn new() -> Clock {
        Clock { start: Instant::now(), slept: Arc::default() }
    }

    fn slept(&self) -> Duration {
        *self.slept.lock().unwrap()
    }
}

fn toolbox(agent: &Arc<Agent>, clock: &Clock) -> Toolbox {
    let (sleeping, reading) = (clock.clone(), clock.clone());

    Toolbox {
        agent: agent.clone(),
        sleep: Arc::new(move |step| *sleeping.slept.lock().unwrap() += step),
        now: Arc::new(move || reading.start + reading.slept()),
    }
}

fn run(toolbox: &Toolbox, name: &str, arguments: &str) -> ToolResult {
    let tool = toolbox.tools().into_iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("no tool {name}"));

    (tool.run)(arguments).unwrap_or_else(|error| refusal(&*error))
}

fn said(result: &ToolResult) -> &str {
    &result.content[0].text
}

#[test]
fn starting_a_project_waits_until_its_processes_settle() {
    use ProcessState::{Online, Starting};

    let agent = Agent::with(Script { states: vec![[Starting, Starting], [Online, Starting], [Online, Online]], ..Script::default() });
    let clock = Clock::new();

    let result = run(&toolbox(&agent, &clock), "project_start", r#"{"project":"flyleaf"}"#);
    assert!(!result.is_error, "refused: {}", said(&result));

    let calls = agent.calls();
    assert!(calls[0].0 == "project.up" && calls[0].1["name"] == "flyleaf", "calls = {calls:?}");
    assert!(!calls[0].1.contains_key("process"), "no process named means the whole project");

    assert_eq!(clock.slept(), Duration::from_secs(2), "one poll per second until nothing is starting");

    let text = said(&result);
    assert!(text.contains(r#""state": "online""#) && !text.contains("starting"), "report = {text}");
}

#[test]
fn a_failed_process_comes_back_with_the_end_of_its_log() {
    let agent = Agent::with(Script {
        states: vec![[ProcessState::Failed, ProcessState::Online]],
        answers: BTreeMap::from([("project.logs".into(), json!({"lines": ["=== pupitre up ===", "Error: Cannot find module 'vite'"]}))]),
        ..Script::default()
    });

    let result = run(&toolbox(&agent, &Clock::new()), "project_restart", r#"{"project":"flyleaf","process":"api"}"#);

    let calls = agent.calls();
    assert!(calls[0].0 == "project.restart" && calls[0].1["process"] == "api", "calls = {calls:?}");

    let (cmd, logs) = calls.last().unwrap();
    assert!(cmd == "project.logs" && logs["process"] == "api" && logs["lines"] == 40, "the failed process's tail is read: {logs:?}");

    assert!(said(&result).contains("Cannot find module 'vite'"), "report = {}", said(&result));
}

#[test]
fn the_wait_stops_at_its_limit() {
    let starting = [ProcessState::Starting, ProcessState::Starting];
    let agent = Agent::with(Script { states: vec![starting], ..Script::default() });
    let clock = Clock::new();

    let result = run(&toolbox(&agent, &clock), "project_start", r#"{"project":"flyleaf","wait_seconds":5}"#);

    assert!(
        clock.slept() == Duration::from_secs(5) && said(&result).contains("starting"),
        "slept {:?}, report {}",
        clock.slept(),
        said(&result)
    );
    assert!(
        said(&result).contains("project_start again"),
        "a process still starting tells the model how to keep waiting: {}",
        said(&result)
    );

    let none = Agent::with(Script { states: vec![starting], ..Script::default() });
    run(&toolbox(&none, &Clock::new()), "project_start", r#"{"project":"flyleaf","wait_seconds":0}"#);

    assert!(!none.commands()[1..].iter().any(|cmd| cmd == "project.up"), "one start only");
}

#[test]
fn all_projects_are_started_without_waiting_on_a_name_that_is_no_project() {
    let agent = Agent::with(Script { answers: BTreeMap::from([("project.up".into(), json!({"state": "online"}))]), ..Script::default() });

    let result = run(&toolbox(&agent, &Clock::new()), "project_start", r#"{"project":"all"}"#);

    assert!(!result.is_error && agent.commands() == ["project.up"], "calls = {:?}, result {result:?}", agent.commands());
}

#[test]
fn logs_read_every_process_unless_one_is_named() {
    let agent = Agent::with(Script {
        answers: BTreeMap::from([("project.logs".into(), json!({"lines": ["ready on 5173"]}))]),
        ..Script::default()
    });

    let result = run(&toolbox(&agent, &Clock::new()), "project_logs", r#"{"project":"flyleaf","lines":50}"#);

    let text = said(&result);
    assert!(text.contains("flyleaf/api") && text.contains("flyleaf/web") && text.matches("ready on 5173").count() == 2, "logs = {text}");

    for (cmd, params) in &agent.calls()[1..] {
        assert!(cmd == "project.logs" && params["lines"] == 50, "calls = {:?}", agent.calls());
    }

    let big = Agent::with(Script::default());
    run(&toolbox(&big, &Clock::new()), "project_logs", r#"{"project":"flyleaf","process":"web","lines":99999}"#);

    let calls = big.calls();
    assert!(calls.len() == 2 && calls[1].1["lines"] == MAX_LINES && calls[1].1["process"] == "web", "calls = {calls:?}");
}

#[test]
fn logs_read_as_the_terminal_last_showed_them() {
    let redrawn = ["<==> 16% EXECUTING [1s]\x1b[0K", "\x1b[1A\x1b[2K\x1b[31;1m> Task :server:compileGroovy\x1b[0;39m FAILED"];
    let agent = Agent::with(Script {
        states: vec![[ProcessState::Failed, ProcessState::Online]],
        answers: BTreeMap::from([("project.logs".into(), json!({"lines": redrawn}))]),
        ..Script::default()
    });

    let logs = said(&run(&toolbox(&agent, &Clock::new()), "project_logs", r#"{"project":"flyleaf","process":"api"}"#)).to_string();
    let restarted = said(&run(&toolbox(&agent, &Clock::new()), "project_restart", r#"{"project":"flyleaf","process":"api"}"#)).to_string();

    for text in [logs, restarted] {
        assert!(
            !text.contains('\x1b') && !text.contains("\\u001b") && !text.contains("EXECUTING"),
            "terminal sequences reached the model: {text:?}"
        );
        assert!(text.contains("Task :server:compileGroovy FAILED"), "the last frame is lost: {text:?}");
    }
}

fn intranet() -> Vec<Project> {
    vec![Project {
        name: "intranet".into(),
        path: "/home/dev/projects/intranet".into(),
        repo: "https://github.com/eapc-dev/intranet.git".into(),
        branch: "feat/member-messaging".into(),
        state: ProjectState::Failed,
        protected: true,
        processes: Some(vec![
            ProjectProcess {
                id: "server".into(),
                host: "127.0.0.1".into(),
                port: 8081,
                state: ProcessState::Failed,
                url: "https://api-intranet.example.dev".into(),
                ..ProjectProcess::default()
            },
            ProjectProcess {
                id: "client".into(),
                host: "127.0.0.1".into(),
                port: 3001,
                state: ProcessState::Online,
                url: "https://intranet.example.dev".into(),
                protected: Some(false),
                ..ProjectProcess::default()
            },
            ProjectProcess {
                id: "worker".into(),
                host: "127.0.0.1".into(),
                port: 3002,
                state: ProcessState::Stopped,
                ..ProjectProcess::default()
            },
        ]),
        ..Project::default()
    }]
}

#[test]
fn the_instructions_name_each_project_and_where_its_code_comes_from() {
    let text = toolbox(&Agent::with(Script { declared: Some(intranet()), ..Script::default() }), &Clock::new()).instructions();

    for expected in [
        INSTRUCTIONS,
        "intranet",
        "https://github.com/eapc-dev/intranet.git",
        "feat/member-messaging",
        "project_pull",
        "server: 127.0.0.1:8081, https://api-intranet.example.dev, behind Pupitre's access gate",
        "client: 127.0.0.1:3001, https://intranet.example.dev, public",
    ] {
        assert!(text.contains(expected), "instructions miss {expected:?}:\n{text}");
    }

    assert!(text.ends_with("- worker: 127.0.0.1:3002"), "a process without an address names only its port:\n{text}");
    assert!(
        !text.contains("failed") && !text.contains("online"),
        "a state read at the session's start would be stale by the first call:\n{text}"
    );

    let refused = protocol::Error::new(ErrorCode::LicenseRequired, "a licence is required");
    let unreachable = Agent::with(Script { refuse: BTreeMap::from([("project.list".into(), refused)]), ..Script::default() });

    assert_eq!(toolbox(&unreachable, &Clock::new()).instructions(), INSTRUCTIONS, "an agent that does not answer leaves the fixed text");
}

#[test]
fn pulling_restarts_what_was_running() {
    let agent = Agent::with(Script {
        declared: Some(intranet()),
        answers: BTreeMap::from([
            ("project.pull".into(), json!({"pulled": true, "state": "failed"})),
            (
                "project.git_status".into(),
                json!({"repo": true, "current": "feat/member-messaging", "subject": "fix: rename the private markRead", "dirty": false}),
            ),
        ]),
        ..Script::default()
    });

    let result = run(&toolbox(&agent, &Clock::new()), "project_pull", r#"{"project":"intranet"}"#);
    assert!(!result.is_error, "refused: {}", said(&result));

    let calls = agent.calls();
    let restarted: Vec<&Value> = calls.iter().filter(|(cmd, _)| cmd == "project.restart").map(|(_, params)| &params["process"]).collect();
    assert_eq!(restarted, [&json!("server"), &json!("client")], "the processes that were not stopped");

    assert!(calls[1].0 == "project.pull" && calls[1].1["name"] == "intranet", "calls = {:?}", agent.commands());

    let text = said(&result);
    for expected in [
        r#""pulled": true"#,
        r#""branch": "feat/member-messaging""#,
        r#""commit": "fix: rename the private markRead""#,
        r#""restarted": ["#,
    ] {
        assert!(text.contains(expected), "report misses {expected}: {text}");
    }
}

#[test]
fn pulling_without_a_restart_leaves_the_processes() {
    let agent = Agent::with(Script { declared: Some(intranet()), ..Script::default() });

    run(&toolbox(&agent, &Clock::new()), "project_pull", r#"{"project":"intranet","restart":false}"#);

    assert!(!agent.commands().iter().any(|cmd| cmd == "project.restart"), "calls = {:?}", agent.commands());

    let failed = protocol::Error::new(ErrorCode::Internal, "git pull failed").with_fix("Commit or drop the changes.");
    let refused =
        Agent::with(Script { declared: Some(intranet()), refuse: BTreeMap::from([("project.pull".into(), failed)]), ..Script::default() });

    let result = run(&toolbox(&refused, &Clock::new()), "project_pull", r#"{"project":"intranet"}"#);

    assert!(
        result.is_error && !refused.commands().iter().any(|cmd| cmd == "project.restart") && said(&result).contains("Commit or drop"),
        "a refused pull restarts nothing: {:?}, {result:?}",
        refused.commands()
    );
}

#[test]
fn git_status_is_the_agents() {
    let agent = Agent::with(Script { answers: BTreeMap::from([("project.git_status".into(), json!({"behind": 2}))]), ..Script::default() });

    let result = run(&toolbox(&agent, &Clock::new()), "project_git_status", r#"{"project":"flyleaf"}"#);

    let calls = agent.calls();
    assert!(
        calls[0].0 == "project.git_status" && calls[0].1["name"] == "flyleaf" && said(&result).contains(r#""behind": 2"#),
        "calls = {calls:?}, result {result:?}"
    );
}

#[test]
fn an_unknown_project_names_the_ones_there() {
    let result = run(&toolbox(&Agent::with(Script::default()), &Clock::new()), "project_logs", r#"{"project":"shop"}"#);
    assert!(result.is_error && said(&result).contains("shop") && said(&result).contains("flyleaf"), "result = {result:?}");

    let process = run(
        &toolbox(&Agent::with(Script::default()), &Clock::new()),
        "project_stop",
        r#"{"project":"flyleaf","process":"worker","extra":1}"#,
    );
    assert!(process.is_error && said(&process).contains("extra"), "an argument the tool does not name is refused: {process:?}");
}

#[test]
fn service_tools_name_the_service_by_id() {
    let agent = Agent::with(Script {
        answers: BTreeMap::from([("service.logs".into(), json!({"lines": ["ready to accept connections"]}))]),
        ..Script::default()
    });
    let toolbox = toolbox(&agent, &Clock::new());

    run(&toolbox, "service_restart", r#"{"service":"db.postgres"}"#);
    let logs = run(&toolbox, "service_logs", r#"{"service":"db.postgres"}"#);

    let calls = agent.calls();
    assert!(calls[0].0 == "service.restart" && calls[0].1["id"] == "db.postgres", "calls = {calls:?}");
    assert!(
        calls[1].1["lines"] == super::DEFAULT_LINES && said(&logs) == "ready to accept connections",
        "calls = {calls:?}, logs {logs:?}"
    );
}

#[test]
fn a_query_reaches_the_database_named_by_its_engine() {
    let output = " ?column? \n----------\n        1\n";
    let agent = Agent::with(Script {
        answers: BTreeMap::from([("db.query".into(), json!({"output": output, "truncated": false, "failed": false}))]),
        ..Script::default()
    });

    let result = run(&toolbox(&agent, &Clock::new()), "db_query", r#"{"engine":"postgres","database":"shop","query":"SELECT 1"}"#);

    let calls = agent.calls();
    let want: Map<String, Value> = serde_json::from_value(json!({"engine": "postgres", "name": "shop", "query": "SELECT 1"})).unwrap();
    assert!(calls[0].0 == "db.query" && calls[0].1 == want, "calls = {calls:?}");

    assert!(!result.is_error && said(&result) == output, "result = {result:?}");
}

#[test]
fn a_refused_statement_is_an_error_with_the_engine_sentence() {
    let agent = Agent::with(Script {
        answers: BTreeMap::from([(
            "db.query".into(),
            json!({"output": r#"ERROR:  relation "ordres" does not exist"#, "truncated": false, "failed": true}),
        )]),
        ..Script::default()
    });

    let result = run(&toolbox(&agent, &Clock::new()), "db_query", r#"{"engine":"postgres","query":"SELECT * FROM ordres"}"#);

    assert!(result.is_error && said(&result).contains(r#"relation "ordres" does not exist"#), "result = {result:?}");
    assert!(!agent.calls()[0].1.contains_key("name"), "no database named, the engine's default: {:?}", agent.calls()[0].1);
}

#[test]
fn a_cut_output_says_so() {
    let agent = Agent::with(Script {
        answers: BTreeMap::from([("db.query".into(), json!({"output": "row 1\nrow 2", "truncated": true, "failed": false}))]),
        ..Script::default()
    });

    let result = run(&toolbox(&agent, &Clock::new()), "db_query", r#"{"engine":"mysql","query":"SELECT * FROM orders"}"#);

    assert!(!result.is_error && said(&result).starts_with("row 1\nrow 2\n") && said(&result).contains("LIMIT"), "result = {result:?}");
}

#[test]
fn a_statement_that_prints_nothing_still_answers() {
    let agent = Agent::with(Script {
        answers: BTreeMap::from([("db.query".into(), json!({"output": "", "truncated": false, "failed": false}))]),
        ..Script::default()
    });

    let result = run(&toolbox(&agent, &Clock::new()), "db_query", r#"{"engine":"mysql","query":"CREATE DATABASE shop"}"#);

    assert!(!result.is_error && !said(&result).trim().is_empty(), "an empty text reaches the model as no answer at all: {result:?}");
}

#[test]
fn the_databases_are_listed_for_an_agent_the_owner_lets_in() {
    let agent = Agent::with(Script {
        answers: BTreeMap::from([
            ("module.config".into(), json!({"id": "db.postgres", "values": {"ai_access": true}, "secrets": []})),
            ("db.list".into(), json!({"databases": [{"name": "shop", "size_bytes": 8192, "tables": 3}]})),
        ]),
        ..Script::default()
    });

    let result = run(&toolbox(&agent, &Clock::new()), "db_list", r#"{"engine":"postgres"}"#);

    assert!(!result.is_error && said(&result).contains("\"tables\": 3"), "result = {result:?}");
    assert_eq!(agent.commands(), ["module.config", "db.list"]);
}

#[test]
fn a_database_closed_to_agents_does_not_name_what_it_holds() {
    let agent = Agent::with(Script {
        answers: BTreeMap::from([("module.config".into(), json!({"id": "db.mysql", "values": {"ai_access": false}, "secrets": []}))]),
        ..Script::default()
    });

    let result = run(&toolbox(&agent, &Clock::new()), "db_list", r#"{"engine":"mysql"}"#);

    assert!(result.is_error && !agent.commands().contains(&"db.list".to_string()), "result = {result:?}");
}

#[test]
fn deleting_a_database_is_sent_to_the_app() {
    let tools = toolbox(&Agent::with(Script::default()), &Clock::new()).tools();
    let listed = tools.iter().find(|tool| tool.name == "db_list").unwrap();

    assert!(tools.iter().all(|tool| tool.name != "db_drop"));
    assert!(listed.description.contains("db_drop") && listed.description.contains("owner"));
}

#[test]
fn the_ports_come_with_the_next_free_span() {
    let agent = Agent::with(Script {
        answers: BTreeMap::from([(
            "status".into(),
            json!({"projects": [{"name": "shop", "processes": [{"id": "web", "port": 3000, "port_span": 10, "state": "online"}]}],
                "services": [{"id": "db.mysql", "port": 3306, "state": "running"}, {"id": "runtime.node"}]}),
        )]),
        ..Script::default()
    });

    let result = run(&toolbox(&agent, &Clock::new()), "port_list", "{}");
    let answer: Value = serde_json::from_str(said(&result)).unwrap();

    assert_eq!(answer["ports"].as_array().map(Vec::len), Some(2));
    assert_eq!(answer["next_free"], json!({"port": 3010, "last_port": 3019}));
}

#[test]
fn the_instructions_send_database_work_to_the_query_tool() {
    assert!(
        INSTRUCTIONS.contains("db_query") && INSTRUCTIONS.contains("sudo"),
        "the instructions must spare the owner a password: {INSTRUCTIONS}"
    );
}

#[test]
fn status_gives_the_machine_its_services_and_its_projects() {
    let answer = json!({
        "machine": {"cores": 4, "cpu_percent": 23.4, "ram_total_mb": 8192, "ram_used_mb": 2048, "disk_total_gb": 80.0, "disk_free_gb": 60.0},
        "services": [{"id": "db.redis"}],
        "projects": [],
        "sessions": [{"pid": 12}],
        "license": "valid",
    });
    let agent = Agent::with(Script { answers: BTreeMap::from([("snapshot".into(), answer)]), ..Script::default() });

    let result = run(&toolbox(&agent, &Clock::new()), "status", "{}");
    let read: Value = serde_json::from_str(said(&result)).expect("status is JSON");

    assert_eq!(read["machine"]["cpu_percent"], 23.4);
    assert_eq!(read["machine"]["ram_used_mb"], 2048);
    assert_eq!(read["machine"]["disk_free_gb"], 60.0);
    assert_eq!(read["services"][0]["id"], "db.redis");
    assert!(read.get("sessions").is_none() && read.get("license").is_none(), "{read}");
}

#[test]
fn an_agent_refusal_reaches_the_model_with_its_fix() {
    let refused = protocol::Error::new(ErrorCode::LicenseRequired, "a licence is required").with_fix("Ask the owner.");
    let agent = Agent::with(Script { refuse: BTreeMap::from([("snapshot".into(), refused)]), ..Script::default() });

    let result = run(&toolbox(&agent, &Clock::new()), "status", "{}");

    assert!(result.is_error && said(&result) == "a licence is required\nAsk the owner.", "result = {result:?}");
}

#[test]
fn the_pages_are_the_browsers_to_show() {
    let tools = toolbox(&Agent::with(Script::default()), &Clock::new()).tools();

    assert!(tools.iter().all(|tool| tool.name != "screenshot"), "pages are looked at through the playwright server, not through pupitre");
    assert!(INSTRUCTIONS.contains("playwright"), "the instructions must send the model to the browser: {INSTRUCTIONS}");
}

#[test]
fn no_tool_opens_the_privileged_session() {
    let agent = Agent::with(Script::default());
    let toolbox = toolbox(&agent, &Clock::new());
    let values = json!({"project": "flyleaf", "service": "db.postgres", "engine": "postgres", "query": "SELECT 1"});

    for tool in toolbox.tools() {
        let mut arguments = Map::new();

        for key in tool.input_schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            arguments.insert(key.into(), values[key].clone());
        }

        let raw = Value::Object(arguments).to_string();
        let before = agent.calls().len();

        let result = run(&toolbox, &tool.name, &raw);
        assert!(!result.is_error, "{} refused {raw}: {}", tool.name, said(&result));
        assert!(agent.calls().len() > before, "{} never reached the agent", tool.name);
    }

    for (cmd, params) in agent.calls() {
        assert!(
            !contract::requires_privilege(&cmd, &Value::Object(params)),
            "{cmd} reached the agent, and only the privileged session answers it"
        );
    }
}

#[test]
fn a_relayed_answer_keeps_the_agents_order_and_escapes_html() {
    let agent = Agent::with(Script {
        verbatim: BTreeMap::from([("doctor".into(), r#"{"zeta":"a <b> & c","alpha":[],"n":1.50}"#.into())]),
        ..Script::default()
    });

    let result = run(&toolbox(&agent, &Clock::new()), "doctor", "");

    assert_eq!(said(&result), "{\n  \"zeta\": \"a \\u003cb\\u003e \\u0026 c\",\n  \"alpha\": [],\n  \"n\": 1.50\n}");
}

fn kit() -> Vec<Project> {
    vec![Project {
        name: "ui-kit".into(),
        path: "/home/dev/projects/ui-kit".into(),
        state: ProjectState::Stopped,
        processes: Some(Vec::new()),
        ..Project::default()
    }]
}

#[test]
fn a_project_without_a_process_is_listed_as_such_and_starting_it_says_why_nothing_runs() {
    let agent = Agent::with(Script { declared: Some(kit()), ..Script::default() });
    let clock = Clock::new();
    let toolbox = toolbox(&agent, &clock);

    assert!(toolbox.instructions().contains("- ui-kit, in /home/dev/projects/ui-kit, no process: nothing to start"));

    for (tool, arguments) in [("project_start", r#"{"project":"ui-kit"}"#), ("project_logs", r#"{"project":"ui-kit"}"#)] {
        let result = run(&toolbox, tool, arguments);
        assert!(!result.is_error && said(&result).contains("has no process"), "{tool}: {}", said(&result));
    }

    assert_eq!(clock.slept(), Duration::ZERO);
}
