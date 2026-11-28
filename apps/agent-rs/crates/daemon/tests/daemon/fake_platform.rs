use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};

use contract::AgentStateKey;
use platform::{Enrollment, Heartbeat};
use serde_json::json;
use time::OffsetDateTime;

use crate::devices::SERVER_ID;
use crate::support::NOON;

pub type Refused = Box<dyn Fn() + Send>;

/// What the platform answers, changed by each test, and what it received.
pub struct State {
    pub legacy: Option<Vec<String>>,
    pub keys: Option<Vec<AgentStateKey>>,
    pub license: String,
    pub valid_until: OffsetDateTime,
    pub target: String,
    pub refuse: u16,
    pub refuse_code: String,
    pub refused: Option<Refused>,
    pub echo: bool,
    pub server_id: String,
    pub closed: bool,

    pub states: usize,
    pub beats: Vec<Heartbeat>,
    pub raw_beats: Vec<String>,
    pub traded: Vec<Enrollment>,
}

/// An HTTP/1.1 platform on 127.0.0.1, one thread per connection, every connection closed after its answer.
#[derive(Clone)]
pub struct Platform {
    pub url: String,
    state: Arc<Mutex<State>>,
}

impl Platform {
    pub fn start() -> Platform {
        let state = State {
            legacy: None,
            keys: None,
            license: "valid".to_string(),
            valid_until: NOON + time::Duration::hours(24),
            target: "1.4.0".to_string(),
            refuse: 0,
            refuse_code: String::new(),
            refused: None,
            echo: false,
            server_id: SERVER_ID.to_string(),
            closed: false,
            states: 0,
            beats: Vec::new(),
            raw_beats: Vec::new(),
            traded: Vec::new(),
        };

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let platform = Platform { url: format!("http://{}", listener.local_addr().unwrap()), state: Arc::new(Mutex::new(state)) };

        let serving = platform.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let serving = serving.clone();
                std::thread::spawn(move || serving.answer(stream));
            }
        });

        platform
    }

    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn want(&self, entries: Vec<AgentStateKey>) {
        self.lock().keys = Some(entries);
    }

    /// A platform older than approvals: bare lines the agent no longer reads.
    pub fn allow(&self, lines: &[&str]) {
        let mut state = self.lock();
        state.legacy = Some(lines.iter().map(|line| line.to_string()).collect());
        state.keys = None;
    }

    pub fn suspend(&self, status: u16) {
        self.refuse_with(status, "invalid_server_token");
    }

    pub fn refuse_with(&self, status: u16, code: &str) {
        let mut state = self.lock();
        state.refuse = status;
        state.refuse_code = code.to_string();
    }

    pub fn close(&self) {
        self.lock().closed = true;
    }

    pub fn count(&self) -> usize {
        self.lock().states
    }

    pub fn heartbeats(&self) -> Vec<Heartbeat> {
        self.lock().beats.clone()
    }

    pub fn traded(&self) -> Vec<Enrollment> {
        self.lock().traded.clone()
    }

    fn answer(&self, mut stream: TcpStream) {
        let Some((path, body)) = read(&stream) else {
            return;
        };

        let Some((status, reply)) = self.reply(&path, &body) else {
            return;
        };

        let head = format!("HTTP/1.1 {status} Status\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", reply.len());
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(reply.as_bytes());
    }

    fn reply(&self, path: &str, body: &[u8]) -> Option<(u16, String)> {
        let mut state = self.lock();

        if state.closed {
            return None;
        }

        if state.refuse != 0 {
            if let Some(refused) = &state.refused {
                refused();
            }

            let refusal = json!({"error": {"code": state.refuse_code, "message": "jeton inconnu"}});

            return Some((state.refuse, refusal.to_string()));
        }

        match path {
            "/agent/state" => {
                state.states += 1;

                let mut answer = json!({
                    "license": state.license,
                    "valid_until": gocompat::time::rfc3339_nano(state.valid_until),
                    "authorized_keys": state.legacy,
                    "target_version": state.target,
                    "hostname": "vps",
                    "server_id": state.server_id,
                });

                if let Some(keys) = &state.keys {
                    answer["keys"] = serde_json::to_value(keys).unwrap();
                }

                Some((200, answer.to_string()))
            }
            "/agent/heartbeat" => {
                state.beats.push(gocompat::json::unmarshal(body).unwrap());
                state.raw_beats.push(String::from_utf8_lossy(body).into_owned());

                Some((204, String::new()))
            }
            "/agent/exchange" => {
                let enrollment: Enrollment = gocompat::json::unmarshal(body).unwrap();
                let token = enrollment.token.clone();
                state.traded.push(enrollment);

                if state.echo {
                    let refusal = json!({"error": {"code": "invalid_enrollment_token", "message": format!("jeton {token} inconnu")}});

                    return Some((401, refusal.to_string()));
                }

                Some((200, r#"{"server_token":"jeton-de-serveur"}"#.to_string()))
            }
            _ => Some((404, String::new())),
        }
    }
}

fn read(stream: &TcpStream) -> Option<(String, Vec<u8>)> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;

    let path = line.split_whitespace().nth(1)?.to_string();
    let mut length = 0;

    loop {
        line.clear();
        reader.read_line(&mut line).ok()?;

        let header = line.trim_end();
        if header.is_empty() {
            break;
        }

        if let Some((name, value)) = header.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().ok()?;
        }
    }

    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;

    Some((path, body))
}
