use std::collections::BTreeMap;
use std::io::{self, Cursor, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use contract::License;
use gocompat::json::Value;
use golden::Transcript;
use modules::{Engine, Registry, register_commands};
use protocol::Server;
use sys::fake::{EPOCH, FakeState, FakeSys, Proc, UnitState};

pub const SECRET: &str = "s3cret-de-test";

const AGENT_VERSION: &str = "0.0.0-test";
const INSTALL_PATH: &str = "/etc/pupitre/install.json";

/// Registers the commands a transcript drives beyond the engine's own.
pub type Register = Box<dyn Fn(&mut Server, &Arc<Engine>)>;

pub struct TranscriptOptions {
    pub registry: Arc<Registry>,
    pub register: Option<Register>,
}

/// Replays every transcript of a Go testdata folder: "> request", "$ secret line", "< expected output", "@directive".
/// Lines compare as JSON values, as Go compares them; the Go files stay the only record, never rewritten from here.
pub fn run_transcripts(folder: &str, options: &TranscriptOptions) {
    let paths = golden::transcripts(folder);
    assert!(!paths.is_empty(), "no transcript in {folder}");

    for path in paths {
        i18n::isolated(|| run_transcript(&path, options));
    }
}

fn run_transcript(path: &Path, options: &TranscriptOptions) {
    let transcript = Transcript::read(path);
    let name = transcript.name();

    let fake = FakeSys::new();
    let mut granted = License::Dev;
    let mut enrolled = true;

    {
        let mut state = fake.lock();

        for (directive, rest) in &transcript.directives {
            match directive.as_str() {
                "license" => granted = License::parse(rest).unwrap_or_else(|| panic!("{name}: unknown licence {rest:?}")),
                "unenrolled" => enrolled = false,
                _ => prepare(&mut state, &name, directive, rest),
            }
        }
    }

    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{name}: {error}"));
    let report_path = dir.path().join("report.json").to_string_lossy().into_owned();
    let log_path = dir.path().join("pupitre.log").to_string_lossy().into_owned();

    let mut engine = Engine::new(options.registry.clone(), Arc::new(fake.clone()));
    engine.now = Some(Arc::new(|| EPOCH));
    engine.license = Some(Arc::new(move || granted));
    engine.agent_version = AGENT_VERSION.into();
    engine.report_path = report_path.clone();
    engine.log_path = log_path.clone();
    engine.install_path = INSTALL_PATH.into();
    let engine = Arc::new(engine);

    let mut server = Server::new(protocol::Options {
        agent_version: AGENT_VERSION.into(),
        license: Some(Arc::new(move || license::State { license: granted, enrolled })),
        now: Arc::new(|| EPOCH),
        ..protocol::Options::default()
    });

    register_commands(&mut server, engine.clone());

    if let Some(register) = &options.register {
        register(&mut server, &engine);
    }

    let out = Buffer::default();
    server
        .serve(Cursor::new((transcript.input.join("\n") + "\n").into_bytes()), out.clone())
        .unwrap_or_else(|error| panic!("{name}: serve: {error}"));

    let written = out.text();
    let got: Vec<String> = written.trim_end_matches('\n').split('\n').map(str::to_string).collect();
    let commands = commands(&transcript.input);
    let mut failures = Vec::new();

    for line in &got {
        if let Err(violation) = contract_violation(line, &commands) {
            failures.push(violation);
        }
    }

    let produced: Vec<String> = got.iter().map(|line| line.replace(&report_path, "%REPORT_PATH%")).collect();
    failures.extend(divergences(&produced, &transcript.expected));

    failures.extend(leaked("protocol output", written.as_bytes()));

    for path in [&report_path, &log_path] {
        if let Ok(raw) = std::fs::read(path) {
            failures.extend(leaked(path, &raw));
        }
    }

    if !failures.is_empty() {
        let mutations = fake.lock().mutations.join("\n  ");

        panic!("{name}:\n{}\nmutations:\n  {mutations}", failures.join("\n"));
    }
}

fn prepare(fake: &mut FakeState, name: &str, directive: &str, rest: &str) {
    let fields: Vec<&str> = rest.split_whitespace().collect();
    let field = |at: usize| fields.get(at).copied().unwrap_or_default().to_string();

    match directive {
        "upgrade" => {
            fake.upgrades.insert(field(0), field(1));
        }
        "package" => {
            fake.packages.insert(field(0), field(1));
        }
        "unit" => {
            fake.units.insert(field(0), unit_state(&field(1)));
        }
        "user" => {
            fake.users.insert(field(0), format!("/home/{}", field(0)));
        }
        "tool" => {
            fake.tools.insert(field(0), field(1));
        }
        "version" => fake.add_version(&field(0), field(1)),
        "file" => {
            let (path, content) = rest.split_once(' ').unwrap_or((rest, ""));
            fake.files.insert(path.to_string(), format!("{}\n", unescape(content)).into_bytes());
        }
        "line" => {
            let (path, content) = rest.split_once(' ').unwrap_or((rest, ""));
            fake.files.entry(path.to_string()).or_default().extend(format!("{}\n", unescape(content)).into_bytes());
        }
        "serves" => fake.serves(&field(0), atoi(&field(1))),
        "listen" => {
            fake.listen.insert(atoi(&field(0)));
        }
        "reply" => {
            let (program, reply) = rest.split_once(' ').unwrap_or((rest, ""));
            fake.replies.insert(program.to_string(), format!("{}\n", unescape(reply)));
        }
        "answer" => {
            // " :: " separates a fragment holding spaces, which is how two git subcommands are told apart.
            let (fragment, answer) = cut_answer(rest);
            fake.answer(fragment, &format!("{}\n", unescape(answer)));
        }
        "archive" => {
            let (archive, entries) = rest.split_once(' ').unwrap_or((rest, ""));
            fake.archives.insert(archive.to_string(), entries.split_whitespace().map(str::to_string).collect());
        }
        "dir" => {
            fake.dirs.insert(rest.to_string());
        }
        "process" => fake.spawn(parse_proc(&fields, rest)),
        "fail" => {
            let (program, stderr) = rest.split_once(' ').unwrap_or((rest, ""));
            fake.fail_program(program, stderr);
        }
        "failline" => {
            let (fragment, stderr) = cut_answer(rest);
            fake.fail_line(fragment, stderr);
        }
        _ => panic!("{name}: unknown directive @{directive} {rest}"),
    }
}

fn unit_state(state: &str) -> UnitState {
    match state {
        "inactive" => UnitState::Inactive,
        "active" => UnitState::Active,
        "failed" => UnitState::Failed,
        _ => UnitState::Absent,
    }
}

/// Requests carry a cmd; the secret lines between them carry none and answer nothing.
fn commands(input: &[String]) -> BTreeMap<i64, String> {
    input
        .iter()
        .filter_map(|line| gocompat::json::decode(line.as_bytes()).ok())
        .filter_map(|request| Some((request.get("id")?.as_i64()?, request.get("cmd")?.as_str()?.to_string())))
        .collect()
}

fn divergences(got: &[String], want: &[String]) -> Vec<String> {
    if got.len() != want.len() {
        return vec![format!("got {} lines, want {}\n--- got\n{}\n--- want\n{}", got.len(), want.len(), got.join("\n"), want.join("\n"))];
    }

    got.iter()
        .zip(want)
        .enumerate()
        .filter(|(_, (got, want))| decoded(got) != decoded(want))
        .map(|(at, (got, want))| format!("line {}\n got: {got}\nwant: {want}", at + 1))
        .collect()
}

fn decoded(line: &str) -> Value {
    contract::decode(line.as_bytes()).unwrap_or_else(|error| panic!("invalid JSON {line:?}: {error}"))
}

/// A command or event the contract does not define is a violation too.
pub(crate) fn contract_violation(line: &str, commands: &BTreeMap<i64, String>) -> Result<(), String> {
    let value = contract::decode(line.as_bytes()).map_err(|error| format!("output {line:?} is not JSON: {error}"))?;

    let Value::Object(object) = &value else {
        return Err(format!("output {line:?} is not an object"));
    };

    if let Some(event) = object.get("event") {
        return event_violation(line, &value, event.as_str().unwrap_or_default());
    }

    contract::validate("Response", &value).map_err(|error| format!("output {line:?} violates Response: {error}"))?;

    if object.get("ok") != Some(&Value::Bool(true)) {
        return Ok(());
    }

    let id = object.get("id").and_then(Value::as_i64).unwrap_or_default();
    let Some(command) = commands.get(&id) else {
        return Err(format!("output {line:?} answers an id no request of the transcript carries"));
    };

    let definition = contract::result_definition(command);
    contract::validate(&definition, object.get("result").unwrap_or(&Value::Null))
        .map_err(|error| format!("result of {command} violates {definition}: {error}\n{line}"))
}

fn event_violation(line: &str, value: &Value, event: &str) -> Result<(), String> {
    contract::validate("Event", value).map_err(|error| format!("output {line:?} violates Event: {error}"))?;

    let definition = event_definition(event);

    contract::validate(&definition, value).map_err(|error| format!("output {line:?} violates {definition}: {error}"))
}

fn event_definition(event: &str) -> String {
    let mut chars = event.chars();

    match chars.next() {
        Some(first) => format!("{}{}Event", first.to_uppercase(), chars.as_str()),
        None => "Event".to_string(),
    }
}

fn leaked(label: &str, raw: &[u8]) -> Option<String> {
    String::from_utf8_lossy(raw).contains(SECRET).then(|| format!("secret leaked into {label}:\n{}", String::from_utf8_lossy(raw)))
}

fn atoi(value: &str) -> i64 {
    value.parse().unwrap_or_default()
}

fn cut_answer(rest: &str) -> (&str, &str) {
    rest.split_once(" :: ").or_else(|| rest.split_once(' ')).unwrap_or((rest, ""))
}

/// pid ppid user cpu rss etimes, then the command line.
fn parse_proc(fields: &[&str], rest: &str) -> Proc {
    let field = |at: usize| fields.get(at).copied().unwrap_or_default();
    let mut args = rest;

    for _ in 0..6 {
        args = args.trim_start_matches(' ').split_once(' ').map_or("", |(_, after)| after);
    }

    Proc {
        pid: atoi(field(0)),
        ppid: atoi(field(1)),
        user: field(2).to_string(),
        cpu: field(3).parse().unwrap_or_default(),
        rss: atoi(field(4)),
        etimes: atoi(field(5)),
        args: args.to_string(),
        ..Proc::default()
    }
}

/// One line per directive, so multi-line content arrives escaped.
fn unescape(value: &str) -> String {
    value.replace(r"\n", "\n").replace(r"\t", "\t")
}

#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Buffer {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())).into_owned()
    }
}

impl Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).extend_from_slice(bytes);

        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
