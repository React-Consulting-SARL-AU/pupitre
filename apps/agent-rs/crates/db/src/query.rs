use std::io::{self, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use contract::{DB_QUERY, FIELD_BOOLEAN, Field};
use gocompat::json::Value;
use i18n::t;
use runtime::shell;
use serde::Serialize;
use sys::{Command, Context, Output, user};

pub const ACCESS_KEY: &str = "ai_access";

/// Past the engine's own statement timeout, so the engine cancels the statement and says so before the client is killed.
const CLIENT_GRACE: Duration = Duration::from_secs(5);

pub fn access_field() -> Field {
    Field {
        key: ACCESS_KEY.to_string(),
        kind: FIELD_BOOLEAN.to_string(),
        label: t!("module.db.ai_access.label"),
        help: t!("module.db.ai_access.help"),
        default: Some(Value::from(true)),
        ..Field::default()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct QueryResult {
    pub output: String,
    pub truncated: bool,
    pub failed: bool,
}

/// What a database's own client is handed; the statement rides stdin unless the client only reads it from argv.
#[derive(Default)]
pub struct Client {
    pub argv: Vec<String>,
    pub stdin: String,
    pub env: Vec<String>,
}

pub fn timeout() -> Duration {
    Duration::from_millis(DB_QUERY.timeout_ms as u64)
}

/// As dev, never root: psql's \!, mysql's system and mongosh's require each open a shell for whoever runs the client.
pub fn run(ctx: &dyn Context, client: Client) -> QueryResult {
    let output = Capped::new(DB_QUERY.output_max_bytes as usize);
    let mut env = user::environment(shell::USER);
    env.extend(client.env);

    let answer = sys::exec(
        ctx,
        Command {
            user: shell::USER.to_string(),
            argv: client.argv,
            dir: user::home(shell::USER),
            stdin: client.stdin.into_bytes(),
            env,
            output: Some(Box::new(output.clone())),
            timeout: Some(timeout() + CLIENT_GRACE),
            ..Command::default()
        },
    );

    let (text, cut) = output.taken();
    let mut result = QueryResult { output: text, truncated: cut, failed: false };

    let Err(error) = answer else {
        return result;
    };

    result.failed = true;
    result.output = joined(&result.output, &failure(&error));

    result
}

fn failure(error: &sys::Error) -> String {
    let stderr = error.output().map(|out: &Output| out.stderr.clone()).unwrap_or_default();
    if error.exit().is_some() && !stderr.trim().is_empty() {
        return stderr;
    }

    error.to_string()
}

fn joined(output: &str, failure: &str) -> String {
    if output.trim().is_empty() {
        return failure.trim().to_string();
    }

    format!("{}\n{}", output.trim_end_matches('\n'), failure.trim())
}

/// Keeps draining past the cap: a client blocked on a full pipe would hold the call until the timeout.
#[derive(Clone)]
struct Capped(Arc<Mutex<CappedState>>);

struct CappedState {
    kept: Vec<u8>,
    room: usize,
    cut: bool,
}

impl Capped {
    fn new(room: usize) -> Capped {
        Capped(Arc::new(Mutex::new(CappedState { kept: Vec::new(), room, cut: false })))
    }

    /// The cap may fall inside a character.
    fn taken(&self) -> (String, bool) {
        let state = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let text = state.kept.utf8_chunks().map(|chunk| chunk.valid()).collect();

        (text, state.cut)
    }
}

impl Write for Capped {
    fn write(&mut self, chunk: &[u8]) -> io::Result<usize> {
        let mut state = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let left = state.room.saturating_sub(state.kept.len());

        if chunk.len() > left {
            state.kept.extend_from_slice(&chunk[..left]);
            state.cut = true;

            return Ok(chunk.len());
        }

        state.kept.extend_from_slice(chunk);

        Ok(chunk.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
