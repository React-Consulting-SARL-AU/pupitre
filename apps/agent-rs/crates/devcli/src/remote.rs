use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use contract::ErrorCode;
use gocompat::json::{RawValue, Value};
use i18n::t;
use protocol::{Fields, Raw, Sink};
use serde::{Deserialize, Serialize};

use crate::grammar::BINARY;

/// What a verb runs through: the protocol server in this process, or the one a sudo session opened.
pub trait Caller: Send + Sync {
    fn call(&self, cmd: &str, params: &Value, emit: Option<Sink>) -> Result<Raw, protocol::Error>;
}

impl Caller for protocol::Server {
    fn call(&self, cmd: &str, params: &Value, emit: Option<Sink>) -> Result<Raw, protocol::Error> {
        protocol::Server::call(self, cmd, params, emit)
    }
}

pub struct Pipe {
    pub input: Box<dyn Write + Send>,
    pub output: Box<dyn Read + Send>,
    pub wait: Option<Box<dyn FnOnce() -> io::Result<()> + Send>>,
}

pub type Launch = Arc<dyn Fn(&[String]) -> io::Result<Pipe> + Send + Sync>;

/// A command the contract keeps for --privileged opens a second session, whose password sudo asks on the terminal.
pub struct Remote {
    pub sudo: String,
    pub version: String,
    pub launch: Launch,
    sessions: Mutex<BTreeMap<bool, Session>>,
}

struct Session {
    input: Option<Box<dyn Write + Send>>,
    output: BufReader<Box<dyn Read + Send>>,
    wait: Option<Box<dyn FnOnce() -> io::Result<()> + Send>>,
    next: i64,
}

#[derive(Serialize)]
struct Request<'a> {
    cmd: &'a str,
    id: i64,
    params: &'a Value,
}

#[derive(Deserialize)]
struct Response {
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    result: Option<Box<RawValue>>,
    #[serde(default)]
    error: Option<protocol::Error>,
}

impl Remote {
    pub fn new(sudo: &str, version: &str, launch: Launch) -> Remote {
        Remote { sudo: sudo.to_string(), version: version.to_string(), launch, sessions: Mutex::new(BTreeMap::new()) }
    }

    pub fn close(&self) {
        let sessions = std::mem::take(&mut *self.lock());

        for (_, mut session) in sessions {
            session.input.take();

            if let Some(wait) = session.wait.take() {
                let _ = wait();
            }
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<bool, Session>> {
        self.sessions.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn open(&self, privileged: bool) -> Result<Session, protocol::Error> {
        let argv: Vec<String> = if privileged {
            vec![self.sudo.clone(), BINARY.into(), "serve".into(), "--privileged".into()]
        } else {
            vec![self.sudo.clone(), "-n".into(), BINARY.into(), "serve".into()]
        };

        let pipe = (self.launch)(&argv).map_err(|_| unopened(privileged))?;

        let mut opened = Session { input: Some(pipe.input), output: BufReader::new(pipe.output), wait: pipe.wait, next: 0 };

        let hello = serde_json::json!({
            "app_version": self.version,
            "locale": i18n::current().as_str(),
            "protocol": contract::protocol_version(),
        });

        if let Err(refusal) = opened.call("hello", &hello, None) {
            opened.input.take();

            if refusal.code == ErrorCode::ProtocolMismatch {
                return Err(refusal);
            }

            return Err(unopened(privileged));
        }

        Ok(opened)
    }
}

impl Caller for Remote {
    fn call(&self, cmd: &str, params: &Value, emit: Option<Sink>) -> Result<Raw, protocol::Error> {
        let params = if params.is_null() { Value::Object(Default::default()) } else { params.clone() };
        let privileged = contract::requires_privilege(cmd, &params);

        let mut sessions = self.lock();

        let session = match sessions.entry(privileged) {
            Entry::Occupied(held) => held.into_mut(),
            Entry::Vacant(missing) => missing.insert(self.open(privileged)?),
        };

        session.call(cmd, &params, emit)
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.close();
    }
}

impl Session {
    fn call(&mut self, cmd: &str, params: &Value, emit: Option<Sink>) -> Result<Raw, protocol::Error> {
        self.next += 1;

        let mut request = gocompat::json::marshal(&Request { cmd, id: self.next, params });
        request.push(b'\n');

        let input = self.input.as_mut().ok_or_else(|| lost(&io::Error::from(io::ErrorKind::BrokenPipe)))?;
        input.write_all(&request).and_then(|()| input.flush()).map_err(|error| lost(&error))?;

        loop {
            let mut line = Vec::new();
            let read = self.output.read_until(b'\n', &mut line);

            if let Some(answer) = self.take(&line, emit.as_ref()) {
                return answer;
            }

            match read {
                Ok(0) => return Err(lost_text("EOF")),
                Ok(_) => {}
                Err(error) => return Err(lost(&error)),
            }
        }
    }

    fn take(&self, line: &[u8], emit: Option<&Sink>) -> Option<Result<Raw, protocol::Error>> {
        let Ok(Value::Object(mut fields)) = gocompat::json::decode(line.trim_ascii()) else {
            return None;
        };

        if fields.get("id").and_then(Value::as_f64).unwrap_or_default() as i64 != self.next {
            return None;
        }

        if let Some(Value::String(event)) = fields.get("event").cloned() {
            if let Some(emit) = emit {
                fields.remove("id");
                fields.remove("event");

                let carried = fields.iter().fold(Fields::new(), |carried, (key, value)| carried.with(key, value));
                emit(&event, carried);
            }

            return None;
        }

        let response: Response = match gocompat::json::unmarshal(line) {
            Ok(response) => response,
            Err(error) => return Some(Err(lost_text(&error.to_string()))),
        };

        if !response.ok {
            return Some(Err(response.error.unwrap_or_else(|| lost_text("a failure without its error"))));
        }

        Some(Ok(response.result.unwrap_or_else(gocompat::json::null)))
    }
}

fn unopened(privileged: bool) -> protocol::Error {
    if privileged {
        return protocol::Error::new(ErrorCode::PrivilegeRequired, t!("devcli.elevate.privileged"))
            .with_fix(t!("devcli.elevate.privileged.fix"));
    }

    protocol::Error::new(ErrorCode::LicenseRequired, t!("devcli.elevate.required")).with_fix(t!("devcli.elevate.password.fix"))
}

fn lost(error: &io::Error) -> protocol::Error {
    lost_text(&gocompat::errno::io_text(error))
}

fn lost_text(cause: &str) -> protocol::Error {
    protocol::Error::new(ErrorCode::Internal, t!("devcli.elevate.lost", cause))
}

/// Stderr stays the terminal's, so sudo's password prompt and pupitred's own errors reach the reader.
pub fn launch_sudo(argv: &[String]) -> io::Result<Pipe> {
    let mut child = std::process::Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;

    let input = child.stdin.take().ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?;
    let output = child.stdout.take().ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?;

    Ok(Pipe { input: Box::new(input), output: Box::new(output), wait: Some(Box::new(move || child.wait().map(drop))) })
}
