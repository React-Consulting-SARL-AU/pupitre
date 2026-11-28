use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_compact::{KeyPair, Seed};
use selfupdate::{Error, Options, Request, Staged, Upgraded, Upgrader, fingerprint, signed_message};
use sys::fake::{FakeSys, UnitState};

pub const BINARY: &str = "/usr/local/bin/pupitred";
pub const TOKEN: &str = "/etc/pupitre/server.token";
pub const UNIT: &str = "pupitred";
pub const OLDER_AGENT: &str = "0.9.0";
pub const CURRENT_AGENT: &str = "1.0.0";
pub const NEXT_AGENT: &str = "1.1.0";
pub const ARCH: &str = "amd64";

pub const OLD_BINARY: &[u8] = b"\x7fELF ancien agent";
pub const NEW_BINARY: &[u8] = b"\x7fELF nouvel agent";

/// What the fake platform serves, changed by each test before it upgrades.
pub struct Platform {
    pub private: KeyPair,
    pub signed_version: String,
    pub announced: String,
    pub served: Vec<u8>,
    pub status: u16,
    pub metadata_status: u16,
    pub state_status: u16,
    pub target: String,
    pub minimum: String,
    pub requested: Vec<String>,
}

impl Platform {
    fn fingerprint(&self) -> String {
        if self.announced.is_empty() { fingerprint(&self.served) } else { self.announced.clone() }
    }

    fn answer(&mut self, path: &str) -> (u16, Vec<u8>) {
        self.requested.push(path.to_string());

        if path == "/agent/state" {
            if self.state_status != 200 {
                return (self.state_status, Vec::new());
            }

            let body = serde_json::json!({"target_version": self.target, "minimum_version": self.minimum});

            return (200, body.to_string().into_bytes());
        }

        if let Some(version) = path.strip_prefix("/agent/release/").and_then(|rest| rest.strip_suffix("/metadata")) {
            if self.metadata_status != 200 {
                return (self.metadata_status, Vec::new());
            }

            let signed = if self.signed_version.is_empty() { version } else { &self.signed_version };
            let body = serde_json::json!({
                "version": version,
                "arch": ARCH,
                "sha256": self.fingerprint(),
                "signature": sign(&self.private, signed, ARCH, &fingerprint(NEW_BINARY)),
                "channel": "stable",
            });

            return (200, body.to_string().into_bytes());
        }

        if self.status != 200 {
            return (self.status, Vec::new());
        }

        (200, self.served.clone())
    }
}

pub struct Bench {
    pub fake: FakeSys,
    pub options: Options,
    pub signature: String,
    pub platform: Arc<Mutex<Platform>>,
}

pub fn pair(seed: u8) -> KeyPair {
    KeyPair::from_seed(Seed::new([seed; 32]))
}

pub fn sign(private: &KeyPair, version: &str, arch: &str, fingerprint: &str) -> String {
    STANDARD.encode(private.sk.sign(signed_message(version, arch, fingerprint), None).as_ref())
}

pub fn hello(ok: bool, version: &str, code: &str) -> String {
    if ok {
        return format!(
            "{{\"id\":1,\"ok\":true,\"result\":{{\"agent_version\":\"{version}\",\"protocol\":3,\"license\":\"restricted\",\"capabilities\":[\"hello\"]}}}}\n"
        );
    }

    format!("{{\"id\":1,\"ok\":false,\"error\":{{\"code\":\"{code}\",\"message\":\"refus de test\"}}}}\n")
}

impl Bench {
    pub fn new() -> Bench {
        let private = pair(1);

        let fake = FakeSys::new();
        {
            let mut state = fake.lock();
            state.files.insert(BINARY.into(), OLD_BINARY.to_vec());
            state.files.insert(TOKEN.into(), b"jeton-de-serveur\n".to_vec());
            state.units.insert(UNIT.into(), UnitState::Active);
            state.replies.insert(format!("{BINARY} serve"), hello(true, NEXT_AGENT, ""));
        }

        let signature = sign(&private, NEXT_AGENT, ARCH, &fingerprint(NEW_BINARY));
        let public = private.pk.to_vec();

        let platform = Arc::new(Mutex::new(Platform {
            private,
            signed_version: String::new(),
            announced: String::new(),
            served: NEW_BINARY.to_vec(),
            status: 200,
            metadata_status: 200,
            state_status: 200,
            target: NEXT_AGENT.into(),
            minimum: String::new(),
            requested: Vec::new(),
        }));

        let base_url = serve(platform.clone());

        let options = Options {
            version: CURRENT_AGENT.into(),
            arch: ARCH.into(),
            binary_path: BINARY.into(),
            token_path: TOKEN.into(),
            unit: UNIT.into(),
            platform: platform::Client { base_url, ..platform::Client::default() },
            public_key: public,
            ..Options::new(Arc::new(fake.clone()))
        };

        Bench { fake, options, signature, platform }
    }

    pub fn platform(&self) -> MutexGuard<'_, Platform> {
        self.platform.lock().unwrap()
    }

    pub fn upgrade(&self, version: &str) -> Result<Upgraded, Error> {
        self.upgrade_with(&Request { version: version.into(), ..Request::default() })
    }

    pub fn upgrade_with(&self, request: &Request) -> Result<Upgraded, Error> {
        i18n::isolated(|| Upgrader::new(self.options.clone()).upgrade(request))
    }

    pub fn place(&self, staged: &Staged) -> Result<Upgraded, Error> {
        i18n::isolated(|| Upgrader::new(self.options.clone()).place(staged))
    }

    pub fn binary(&self) -> Vec<u8> {
        self.fake.lock().files.get(BINARY).cloned().unwrap_or_default()
    }

    pub fn restarts(&self) -> usize {
        self.fake.lock().restarts.get(UNIT).copied().unwrap_or_default()
    }

    pub fn requested(&self) -> Vec<String> {
        self.platform().requested.clone()
    }

    pub fn snapshot(&self) -> BTreeMap<String, Vec<u8>> {
        self.fake.lock().files.clone()
    }

    pub fn assert_untouched(&self, before: &BTreeMap<String, Vec<u8>>) {
        assert_eq!(&self.snapshot(), before, "the machine changed");
        assert_eq!(self.restarts(), 0, "the unit was restarted");
    }
}

pub fn code_of<T: std::fmt::Debug>(result: Result<T, Error>) -> contract::ErrorCode {
    match result {
        Err(Error::Refused(refusal)) => refusal.code,
        other => panic!("expected a protocol error, got {other:?}"),
    }
}

/// An HTTP/1.1 platform on 127.0.0.1: one thread per connection, closed after its answer.
fn serve(platform: Arc<Mutex<Platform>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());

    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let platform = platform.clone();
            std::thread::spawn(move || answer(stream, &platform));
        }
    });

    url
}

fn answer(mut stream: TcpStream, platform: &Mutex<Platform>) {
    let mut reader = BufReader::new(&stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }

    let path = line.split_whitespace().nth(1).unwrap_or_default().to_string();

    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
            break;
        }
    }

    let (status, body) = platform.lock().unwrap().answer(&path);
    let head = format!("HTTP/1.1 {status} Status\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());

    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&body);
}
