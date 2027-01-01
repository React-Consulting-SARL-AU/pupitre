use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use contract::{BackupDeclaration, BackupLocation, BackupPart, BackupRunResult, BackupSecrets, License};
use gocompat::json::Value;
use modules::{Engine, Registry};
use s3::fake::{ACCESS_KEY, Fake, NOW, SECRET};
use serde_json::json;
use sys::fake::FakeSys;
use tempfile::TempDir;
use time::{OffsetDateTime, UtcOffset};

use crate::part::open_part;
use crate::seal::decode_key;
use crate::{Options, Overrides, Paths, Service, setup};

mod commands;
mod links;
mod prune;
mod restore;
mod run;
mod schedule;
mod selection;

/// The keys and salt the laptop derives from "correct horse battery staple".
const PRIVATE_KEY: &str = "3/kJOuP+i9Ij0TrB+P4qgR/v3lb1+P8Tc5eNFVeKsEk=";
const RECIPIENT: &str = "A10gydBSR5g4m/L8q8Msuz7sSJNSPyytp4QgelrXxEw=";
const SALT: &str = "lneDgZnxLTb17pcdSfaKvA==";
const OTHER_PRIVATE_KEY: &str = "/sWQHRA2t2CN8zBMbx/nzyyryS0TWLuQPJaLdUAW88w=";

const SERVER_ID: &str = "srv_42";
const BUCKET: &str = "backups";
const REDIS_PASSWORD: &str = "redis-password-of-the-bench";
const INSTALL_PATH: &str = "/etc/pupitre/install.json";
const LEDGER_PATH: &str = "/etc/pupitre/migrations.json";
const SERVER_ID_PATH: &str = "/etc/pupitre/server.id";
const STATE_PATH: &str = "/var/lib/pupitre/backup.json";
const MARKER_PATH: &str = "/var/lib/pupitre/restore.json";
const PG_DUMP: &str = "PGDMP custom dump of shop";
const PG_ROLES: &str = "CREATE ROLE reporting;";
const REDIS_SNAPSHOT: &str = "REDIS0011 snapshot";
const PROJECT: &str = "intranet";
const PROJECT_REPO: &str = "git@github.com:pupitre/intranet.git";
const RUNNING_WINDOWS: &str = r#"{"windows":["intranet/app"]}"#;

#[derive(Default)]
pub(crate) struct PlatformFake {
    declared: Mutex<Vec<BackupDeclaration>>,
    forgotten: Mutex<Vec<String>>,
    down: AtomicBool,
}

impl PlatformFake {
    fn answer(&self, method: &str, path: &str, body: &[u8]) -> u16 {
        if self.down.load(Ordering::SeqCst) {
            return 503;
        }

        match (method, path.strip_prefix("/agent/backups")) {
            ("POST", Some("")) => {
                self.declared.lock().unwrap().push(serde_json::from_slice(body).unwrap());

                201
            }
            ("DELETE", Some(id)) if id.starts_with('/') => {
                self.forgotten.lock().unwrap().push(id[1..].to_string());

                204
            }
            _ => 404,
        }
    }

    pub(crate) fn declarations(&self) -> Vec<BackupDeclaration> {
        self.declared.lock().unwrap().clone()
    }

    pub(crate) fn forgotten(&self) -> Vec<String> {
        self.forgotten.lock().unwrap().clone()
    }

    pub(crate) fn set_down(&self, down: bool) {
        self.down.store(down, Ordering::SeqCst);
    }
}

fn serve_platform(platform: Arc<PlatformFake>) -> String {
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

fn answer(mut stream: TcpStream, platform: &PlatformFake) {
    let mut reader = BufReader::new(&stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }

    let mut parts = line.split_whitespace();
    let (method, path) = (parts.next().unwrap_or_default().to_string(), parts.next().unwrap_or_default().to_string());
    let mut length = 0;

    loop {
        line.clear();
        if reader.read_line(&mut line).is_err() || line.trim_end().is_empty() {
            break;
        }

        if let Some((name, value)) = line.trim_end().split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
    }

    let mut body = vec![0; length];
    let _ = reader.read_exact(&mut body);

    let status = platform.answer(&method, &path, &body);
    let reply = if status == 201 { r#"{"data":{}}"# } else { "" };

    let _ = write!(stream, "HTTP/1.1 {status} Fake\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len());
}

pub(crate) struct Bench {
    pub(crate) temp: TempDir,
    pub(crate) fake: FakeSys,
    pub(crate) bucket: Arc<Fake>,
    pub(crate) platform: Arc<PlatformFake>,
    pub(crate) engine: Arc<Engine>,
    pub(crate) service: Service,
    pub(crate) home: PathBuf,
    pub(crate) projects: PathBuf,
    pub(crate) log_path: PathBuf,
    pub(crate) paths: registry::Paths,
    pub(crate) clock: Arc<Mutex<BenchClock>>,
}

/// Frozen unless a test makes it tick: then every reading moves it on, as a real clock between two readings.
pub(crate) struct BenchClock {
    at: OffsetDateTime,
    tick: time::Duration,
}

impl BenchClock {
    fn read(&mut self) -> OffsetDateTime {
        let now = self.at;
        self.at += self.tick;

        now
    }
}

pub(crate) fn current_user() -> String {
    std::env::var("USER").ok().filter(|name| !name.is_empty()).unwrap_or_else(|| "root".into())
}

impl Bench {
    pub(crate) fn new(bucket: &Arc<Fake>) -> Bench {
        let temp = TempDir::new().unwrap();
        let root = temp.path().to_path_buf();
        let fake = FakeSys::new();
        let platform = Arc::new(PlatformFake::default());
        let platform_url = serve_platform(platform.clone());

        let home = root.join("home");
        let projects = home.join("projects");
        std::fs::create_dir_all(&projects).unwrap();

        let mut catalog = Registry::new();
        catalog.register(core_modules::backup::Module);
        catalog.register(db::postgres::Module);
        catalog.register(db::redis::Module);

        let mut engine = Engine::new(Arc::new(catalog), Arc::new(fake.clone()));
        engine.now = Some(modtest::clock(time::Duration::milliseconds(1)));
        engine.license = Some(Arc::new(|| License::Dev));
        engine.report_path = text(&root.join("report.json"));
        engine.log_path = text(&root.join("pupitre.log"));
        engine.install_path = INSTALL_PATH.into();
        engine.lock_path = text(&root.join("install.lock"));
        let engine = Arc::new(engine);

        let paths = registry::Paths { projects: text(&projects), ..registry::Paths::default() }.resolved();
        let reader = Arc::new(state::Reader::from_engine(&engine, state::Options { paths: paths.clone(), ..state::Options::default() }));

        let clock = Arc::new(Mutex::new(BenchClock { at: NOW, tick: time::Duration::ZERO }));
        let reading = clock.clone();
        let reach = bucket.client(true);
        let machine = fake.clone();

        let service = Service::new(Options {
            engine: engine.clone(),
            reader,
            migrate: Arc::new(move || migrate::Options {
                agent_version: "0.8.0-test".into(),
                paths: migrate::Paths { install: INSTALL_PATH.into(), ledger: LEDGER_PATH.into(), ..migrate::Paths::default() },
                ..migrate::Options::new(Arc::new(machine.clone()))
            }),
            platform: Arc::new(move || {
                Ok(platform::Client { base_url: platform_url.clone(), token: "server-token".into(), ..platform::Client::default() })
            }),
            agent_version: "0.8.0-test".into(),
            paths: Paths {
                state: STATE_PATH.into(),
                marker: MARKER_PATH.into(),
                staging: text(&root.join("staging")),
                server_id: SERVER_ID_PATH.into(),
                home: text(&home),
                setup: setup(INSTALL_PATH, &paths.local, &paths.conf, LEDGER_PATH, sys::env::PATH, &paths.running),
            },
            owner: current_user(),
            now: Some(Arc::new(move || reading.lock().unwrap().read())),
            zone: Some(Arc::new(|_| UtcOffset::UTC)),
            reach: Some(Arc::new(move |client| s3::Client {
                endpoint: reach.endpoint.clone(),
                agent: reach.agent.clone(),
                backoff: reach.backoff.clone(),
                ..client
            })),
        });

        Bench {
            temp,
            fake,
            bucket: bucket.clone(),
            platform,
            engine,
            service,
            home,
            projects,
            log_path: root.join("pupitre.log"),
            paths,
            clock,
        }
    }

    pub(crate) fn configured(self) -> Bench {
        let port = self.bucket.client(true).endpoint.rsplit(':').next().unwrap().to_string();

        self.install(json!({
            "modules": ["core.system", core_modules::backup::ID, db::postgres::ID, db::redis::ID],
            "config": {
                core_modules::backup::ID: {
                    "endpoint": format!("https://s3.pupitre.test:{port}"), "region": "auto", "bucket": BUCKET, "prefix": "pupitre", "path_style": true,
                    "access_key_id": ACCESS_KEY, "recipient": RECIPIENT, "kdf_salt": SALT, "keep": 2,
                    "extra_paths": ["notes"],
                },
                db::redis::ID: {"persistence": false},
            },
            "secrets": {
                core_modules::backup::ID: {"secret_access_key": SECRET},
                db::redis::ID: {"password": REDIS_PASSWORD},
            },
        }));

        {
            let mut machine = self.fake.lock();
            machine.files.insert(SERVER_ID_PATH.into(), format!("{SERVER_ID}\n").into_bytes());
            machine.files.insert(LEDGER_PATH.into(), br#"{"revision": 5, "applied": []}"#.to_vec());
            machine.files.insert(sys::env::PATH.into(), format!("REDIS_PASSWORD={REDIS_PASSWORD}\n").into_bytes());
            machine.files.insert(self.paths.running.clone(), RUNNING_WINDOWS.as_bytes().to_vec());
            machine.files.insert(self.paths.local.clone(), registry_of(PROJECT, PROJECT_REPO));
            machine.packages.insert("postgresql-17".into(), "17.2".into());
            machine.packages.insert("redis-server".into(), "7.0.15".into());

            machine.answer("FROM pg_database", "shop\n");
            machine.answer("pg_dump --format=custom --dbname=shop", PG_DUMP);
            machine.answer("pg_dumpall --roles-only", PG_ROLES);
            machine.answer("CONFIG GET dir", "dir\n/var/lib/redis\n");
            machine.answer("CONFIG GET dbfilename", "dbfilename\ndump.rdb\n");
            machine.answer("LASTSAVE", "100\n");
            machine.answer("BGSAVE", "Background saving started\n");
            machine.answer("INFO persistence", "rdb_bgsave_in_progress:0\nrdb_last_bgsave_status:ok\n");
            machine.answer("cat /var/lib/redis/dump.rdb", REDIS_SNAPSHOT);
        }

        self.tree();

        self
    }

    pub(crate) fn install(&self, document: Value) {
        self.fake.lock().files.insert(INSTALL_PATH.into(), serde_json::to_vec(&document).unwrap());
    }

    fn tree(&self) {
        let project = self.projects.join(PROJECT);

        for (rel, content) in [
            (".ssh/id_ed25519", "private key of dev"),
            (".ssh/authorized_keys", "the platform's own block"),
            (".claude.json", r#"{"session":"signed in"}"#),
            (".claude/settings.json", r#"{"model":"opus"}"#),
            (".claude/remote/ccd-cli/2.1.280", "a binary Claude downloads again"),
            (".t3/userdata/state.sqlite", "threads and paired devices"),
            (".t3/runtime/versions/0.1.15/t3", "a runtime the launcher downloads again"),
            (".t3/caches/models.json", "rebuilt on start"),
            (".t3/worktrees/intranet/fix/src/a.ts", "a working copy of a repository"),
            ("notes/todo.md", "- restore everything"),
            ("projects/intranet/src/a.ts", "export const a = 1"),
            ("projects/intranet/.git/HEAD", "ref: refs/heads/feature\n"),
            ("projects/intranet/.env.local", "SECRET=1"),
            ("projects/intranet/node_modules/x/i.js", "rebuilt by bun install"),
        ] {
            write(&self.home.join(rel), content);
        }

        let mut machine = self.fake.lock();
        machine.dirs.insert(text(&project));
        machine.answer("rev-parse --show-toplevel", &format!("{}\n\n", text(&project)));
        machine.answer("rev-parse --abbrev-ref HEAD", "feature\n");
        machine.answer("status --porcelain", " M src/a.ts\n?? draft.md\n");
        machine.answer("rev-list --count HEAD --not --remotes", "2\n");
    }

    pub(crate) fn run(&self, trigger: &str) -> BackupRunResult {
        self.service.run(None, trigger, &Overrides::default()).unwrap_or_else(|error| panic!("run: {error}"))
    }

    pub(crate) fn secrets(&self) -> BackupSecrets {
        BackupSecrets { access_key_id: ACCESS_KEY.into(), secret_access_key: SECRET.into(), private_key: PRIVATE_KEY.into() }
    }

    pub(crate) fn location(&self) -> BackupLocation {
        self.platform.declarations().last().expect("nothing was declared").location.clone()
    }

    pub(crate) fn file(&self, path: &str) -> Option<Vec<u8>> {
        self.fake.lock().files.get(path).cloned()
    }

    pub(crate) fn advance(&self, by: time::Duration) {
        self.clock.lock().unwrap().at += by;
    }

    /// Every later reading of the service's clock comes `by` after the one before.
    pub(crate) fn ticking(self, by: time::Duration) -> Bench {
        self.clock.lock().unwrap().tick = by;

        self
    }

    pub(crate) fn temp_dir(&self) -> PathBuf {
        let made = self.temp.path().join(format!("elsewhere-{}", self.temp.path().read_dir().unwrap().count()));
        std::fs::create_dir_all(&made).unwrap();

        made
    }
}

pub(crate) fn registry_of(name: &str, repo: &str) -> Vec<u8> {
    format!(
        r#"{{"projects":[{{"name":"{name}","dir":"{name}","repo":"{repo}","boot":false,"runtimes":{{}},"processes":[{{"id":"app","dir":".","pkgmgr":"bun","host":"127.0.0.1","port":3000,"routes":[],"cmd":"bun run dev"}}]}}]}}"#
    )
    .into_bytes()
}

pub(crate) fn write(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

pub(crate) fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub(crate) fn opened(bucket: &Fake, key: &str) -> Vec<u8> {
    let sealed = bucket.object(key).unwrap_or_else(|| panic!("{key} is not in the bucket"));
    let mut plain = Vec::new();

    open_part(Cursor::new(sealed), &decode_key(PRIVATE_KEY).unwrap()).unwrap().read_to_end(&mut plain).unwrap();

    plain
}

pub(crate) fn part_named<'a>(parts: &'a [BackupPart], key: &str) -> Option<&'a BackupPart> {
    parts.iter().find(|part| part.key == key)
}

pub(crate) fn keys(parts: &[BackupPart]) -> Vec<String> {
    parts.iter().map(|part| part.key.clone()).collect()
}

pub(crate) fn refusal_code(error: &modules::Error) -> Option<contract::ErrorCode> {
    error.downcast_ref::<protocol::Error>().map(|refusal| refusal.code)
}

pub(crate) fn holds(bucket: &Fake, id: &str) -> bool {
    bucket.keys().iter().any(|key| key.contains(&format!("/{id}/")))
}

pub(crate) fn backed_up() -> (Arc<Fake>, Bench, BackupRunResult) {
    let bucket = Arc::new(Fake::new(BUCKET));
    let source = Bench::new(&bucket).configured();
    let made = source.run(contract::BACKUP_TRIGGER_MANUAL);

    (bucket, source, made)
}

pub(crate) fn fresh_bucket() -> Arc<Fake> {
    Arc::new(Fake::new(BUCKET))
}
