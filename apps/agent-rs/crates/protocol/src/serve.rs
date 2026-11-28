use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};

use gocompat::context::{Cancel, Context as Channel};
use gocompat::json::{RawValue, Value};
use i18n::t;
use serde::{Deserialize, Serialize};

use crate::errors::{hello_required, missing_secrets, secrets_fix, unknown_command};
use crate::{Context, Error, Fields, Raw, Server};

/// Mirrors the desktop's flood cap so a peer that lost its own cannot grow this root process.
pub const LINE_LIMIT: usize = 4 << 20;

#[derive(Serialize)]
struct Success<'a> {
    id: i64,
    ok: bool,
    result: &'a RawValue,
}

#[derive(Serialize)]
struct Failure<'a> {
    id: i64,
    ok: bool,
    error: &'a Error,
}

enum Received {
    Line(Vec<u8>),
    End(Vec<u8>, io::Error),
}

struct Output {
    writer: Box<dyn Write + Send>,
    failed: Option<io::ErrorKind>,
}

/// What every handler of a session shares: the output, and the cancellation of its channel.
#[derive(Clone)]
struct Shared {
    output: Arc<Mutex<Output>>,
    closed: Cancel,
}

impl Shared {
    fn write<T: Serialize + ?Sized>(&self, line: &T) {
        let mut output = self.output.lock().unwrap_or_else(|poisoned| poisoned.into_inner());

        if output.failed.is_some() {
            return;
        }

        let bytes = gocompat::json::line(line);
        let written = output.writer.write_all(&bytes).and_then(|()| output.writer.flush());

        if let Err(error) = written {
            output.failed = Some(error.kind());
            drop(output);
            self.closed.cancel();
        }
    }

    fn fail(&self, id: i64, error: &Error) {
        self.write(&Failure { id, ok: false, error });
    }

    // The reader thread writes too when it refuses an oversized line.
    fn write_failure(&self) -> io::Result<()> {
        let output = self.output.lock().unwrap_or_else(|poisoned| poisoned.into_inner());

        match output.failed {
            Some(kind) => Err(io::Error::from(kind)),
            None => Ok(()),
        }
    }
}

struct Session<'a> {
    server: &'a Server,
    shared: Shared,
    channel: Channel,
    lines: Receiver<Received>,
    pushback: Option<Vec<u8>>,
    finished: bool,
    last_id: i64,
    greeted: Arc<AtomicBool>,
}

impl Server {
    /// One SSH session: JSON lines in, JSON lines out, until the input ends.
    pub fn serve(&self, input: impl Read + Send + 'static, output: impl Write + Send + 'static) -> io::Result<()> {
        let (channel, closed) = Channel::background().with_cancel();
        let shared = Shared { output: Arc::new(Mutex::new(Output { writer: Box::new(output), failed: None })), closed };

        let (sender, lines) = sync_channel(0);
        {
            let shared = shared.clone();
            std::thread::spawn(move || read(BufReader::new(input), &sender, &shared));
        }

        let mut session = Session {
            server: self,
            shared,
            channel,
            lines,
            pushback: None,
            finished: false,
            last_id: -1,
            greeted: Arc::new(AtomicBool::new(false)),
        };

        loop {
            let (line, ended) = session.next_line();

            if !line.trim_ascii().is_empty() {
                session.handle(&line)?;
            }

            match ended {
                None => continue,
                Some(_) if session.pushback.is_some() => continue,
                Some(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
                Some(error) => return Err(error),
            }
        }
    }
}

// Not read_until: it would gather whatever the peer sends, and this reader runs as root.
fn read_line(input: &mut impl BufRead) -> Result<(Vec<u8>, bool), io::Error> {
    let mut line = Vec::new();

    loop {
        let available = match input.fill_buf() {
            Ok(available) => available,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };

        if available.is_empty() {
            return Ok((line, true));
        }

        let (chunk, complete) = match available.iter().position(|&byte| byte == b'\n') {
            Some(end) => (&available[..=end], true),
            None => (available, false),
        };

        line.extend_from_slice(chunk);
        let consumed = chunk.len();
        input.consume(consumed);

        if line.len() > LINE_LIMIT {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "protocol: line over the limit"));
        }

        if complete {
            return Ok((line, false));
        }
    }
}

// Reads one line ahead, never more, so end of input is seen even while a handler holds the loop.
fn read(mut input: impl BufRead, lines: &SyncSender<Received>, shared: &Shared) {
    loop {
        let read = match read_line(&mut input) {
            Ok((line, false)) => Received::Line(line),
            Ok((line, true)) => Received::End(line, io::Error::from(io::ErrorKind::UnexpectedEof)),
            Err(error) => {
                if error.kind() == io::ErrorKind::InvalidData {
                    shared.fail(0, &Error::bad_request(t!("protocol.line.too_long")));
                }

                Received::End(Vec::new(), error)
            }
        };

        let ended = matches!(read, Received::End(..));
        if ended {
            shared.closed.cancel();
        }

        if lines.send(read).is_err() || ended {
            return;
        }
    }
}

#[derive(Deserialize)]
struct Envelope<'a> {
    #[serde(borrow, default)]
    params: Option<&'a RawValue>,
}

impl Session<'_> {
    fn next_line(&mut self) -> (Vec<u8>, Option<io::Error>) {
        if let Some(line) = self.pushback.take() {
            return (line, None);
        }

        if self.finished {
            return (Vec::new(), Some(io::Error::from(io::ErrorKind::UnexpectedEof)));
        }

        match self.lines.recv() {
            Ok(Received::Line(line)) => (line, None),
            Ok(Received::End(line, error)) => {
                self.finished = true;
                (line, Some(error))
            }
            Err(_) => {
                self.finished = true;
                (Vec::new(), Some(io::Error::from(io::ErrorKind::UnexpectedEof)))
            }
        }
    }

    fn handle(&mut self, line: &[u8]) -> io::Result<()> {
        let value = match contract::decode(line) {
            Ok(Value::Object(object)) => object,
            _ => {
                self.shared.fail(0, &Error::bad_request(t!("protocol.request.unreadable")));
                return self.shared.write_failure();
            }
        };

        let Some(id) = request_id(object_id(&value)) else {
            self.shared.fail(0, &Error::bad_request(t!("protocol.id.invalid")));
            return self.shared.write_failure();
        };

        if id <= self.last_id {
            self.shared.fail(id, &Error::bad_request(t!("protocol.id.not_increasing", id, self.last_id)));
            return self.shared.write_failure();
        }

        self.last_id = id;

        let request = Value::Object(value);
        if let Err(error) = contract::validate("Request", &request) {
            self.shared.fail(id, &Error::bad_request(t!("protocol.request.invalid", error.to_string())));
            return self.shared.write_failure();
        }

        let cmd = request["cmd"].as_str().unwrap_or_default().to_string();
        let params = request.get("params").cloned().unwrap_or_else(|| Value::Object(Default::default()));

        match self.dispatch(id, &cmd, &params, line) {
            Ok(result) => self.shared.write(&Success { id, ok: true, result: &result }),
            Err(error) => self.shared.fail(id, &error),
        }

        self.shared.write_failure()
    }

    // The secrets line is consumed before any refusal: left on the input, root would read it as a request.
    fn dispatch(&mut self, id: i64, cmd: &str, params: &Value, line: &[u8]) -> Result<Raw, Error> {
        let secrets = wants_secrets(params).then(|| self.read_secrets());

        if !self.greeted.load(std::sync::atomic::Ordering::SeqCst) && cmd != "hello" {
            return Err(hello_required());
        }

        if !self.server.has(cmd) {
            return Err(unknown_command(cmd));
        }

        self.server.admit(cmd, params)?;

        let secrets = secrets.transpose()?;

        let (channel, release) = self.channel.with_cancel();
        let shared = self.shared.clone();
        let sink = Arc::new(move |event: &str, fields: Fields| {
            let mut line = fields.0;
            line.insert("id".into(), gocompat::json::raw(&id));
            line.insert("event".into(), gocompat::json::raw(event));
            shared.write(&line);
        });

        let ctx = Context { id, secrets, sink: Some(sink), channel, greeted: Some(self.greeted.clone()) };
        let result = self.server.invoke(cmd, &ctx, &raw_params(line));
        release.cancel();

        result
    }

    // Same stream as the request: ssh forwards descriptors 0, 1 and 2 and nothing else.
    fn read_secrets(&mut self) -> Result<String, Error> {
        loop {
            let (raw, ended) = self.next_line();
            let line = raw.trim_ascii();

            if !line.is_empty() {
                return self.decode_secret_line(line);
            }

            if ended.is_some() {
                return Err(missing_secrets(t!("protocol.secrets.stdin_closed")));
            }
        }
    }

    // A request in place of the secret line goes back to the loop, so a client that forgot its secrets still gets answers.
    fn decode_secret_line(&mut self, line: &[u8]) -> Result<String, Error> {
        let value = match contract::decode(line) {
            Ok(value @ Value::Object(_)) => value,
            _ => return Err(Error::bad_request(t!("protocol.secrets.unreadable")).with_fix(secrets_fix())),
        };

        if contract::validate("Request", &value).is_ok() {
            self.pushback = Some(line.to_vec());

            return Err(missing_secrets(t!("protocol.secrets.next_is_request")));
        }

        Ok(gocompat::utf8::lossy(line).into_owned())
    }
}

fn object_id(object: &gocompat::json::Map<String, Value>) -> Option<&Value> {
    object.get("id")
}

fn request_id(value: Option<&Value>) -> Option<i64> {
    let Some(Value::Number(number)) = value else {
        return None;
    };

    number.to_string().parse::<i64>().ok().filter(|id| *id >= 0)
}

fn wants_secrets(params: &Value) -> bool {
    params.get("secrets_stdin").and_then(Value::as_bool) == Some(true)
}

fn raw_params(line: &[u8]) -> String {
    let text = gocompat::utf8::lossy(line);

    match gocompat::json::unmarshal::<Envelope>(text.as_bytes()) {
        Ok(Envelope { params: Some(params) }) => params.get().to_string(),
        _ => "{}".to_string(),
    }
}
