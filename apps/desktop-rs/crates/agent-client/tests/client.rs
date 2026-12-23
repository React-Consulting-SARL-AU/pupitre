use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use contract::{
    ActionResult, ProjectBranchesResult, ProjectGitStatusResult, ProjectLogsResult, ProjectsList,
    SnapshotResult,
};
use futures::executor::block_on;
use futures::future::{Either, select};
use pupitre_agent_client::{
    AgentClient, Backoff, Call, CallError, ChannelState, ClientOptions, Purpose, Refusal,
    SshLauncher, SshTarget, privileged_serve_as, serve_as,
};
use serde_json::json;
use tempfile::TempDir;

const SERVER: &str = "srv";

fn electron(name: &str) -> PathBuf {
    PathBuf::from(contract::schema::TRANSCRIPTS_DIR).join(name)
}

struct Harness {
    folder: TempDir,
    client: AgentClient,
}

impl Harness {
    fn new(transcripts: &[PathBuf], options: ClientOptions) -> Self {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let config = folder.path().join("config");
        let mut lines = vec![format!("State {}", folder.path().display())];

        lines.extend(
            transcripts
                .iter()
                .map(|path| format!("Transcript {}", path.display())),
        );
        std::fs::write(&config, lines.join("\n")).unwrap_or_else(|error| panic!("{error}"));

        let config = config.display().to_string();
        let launcher = SshLauncher::new(env!("CARGO_BIN_EXE_fake-ssh"), move |server, _| {
            (server == SERVER).then(|| SshTarget {
                args: vec!["-F".to_owned(), config.clone(), "pupitre-srv".to_owned()],
                remote: serve_as("dev"),
            })
        });

        Self {
            folder,
            client: AgentClient::new(Arc::new(launcher), options),
        }
    }

    fn electron(names: &[&str]) -> Self {
        Self::new(
            &names.iter().map(|name| electron(name)).collect::<Vec<_>>(),
            ClientOptions::default(),
        )
    }

    fn connections(&self) -> usize {
        std::fs::read_dir(self.folder.path())
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|entry| {
                        entry
                            .file_name()
                            .to_string_lossy()
                            .starts_with("connection-")
                    })
                    .count()
            })
            .unwrap_or_default()
    }

    fn argv(&self) -> String {
        std::fs::read_to_string(self.folder.path().join("argv.log")).unwrap_or_default()
    }

    fn say_on_stderr(&self, text: &str) {
        let config = self.folder.path().join("config");
        let held = std::fs::read_to_string(&config).unwrap_or_default();

        std::fs::write(&config, format!("{held}\nStderr {text}"))
            .unwrap_or_else(|error| panic!("{error}"));
    }
}

fn own(folder: &Path, name: &str, text: &str) -> PathBuf {
    let path = folder.join(name);

    std::fs::write(&path, text).unwrap_or_else(|error| panic!("{error}"));
    path
}

const HELLO: &str = r#"> {"id":1,"cmd":"hello","params":{"app_version":"0.1.0","locale":"en","protocol":3}}
< {"id":1,"ok":true,"result":{"agent_version":"0.0.0-test","protocol":3,"license":"dev","capabilities":[]}}
"#;

#[test]
fn greets_once_then_answers_with_the_ssh_line_of_the_app() {
    let harness = Harness::electron(&["hello-then-ping.jsonl"]);

    let answer = block_on(harness.client.request(SERVER, "ping", None, Call::new()));

    assert_eq!(answer, Ok(json!({ "ts": "2026-09-04T12:00:00Z" })));
    assert!(
        harness
            .argv()
            .starts_with("-o BatchMode=yes -o ServerAliveInterval=15 -F ")
    );
    assert!(
        harness
            .argv()
            .trim_end()
            .ends_with("pupitre-srv sudo -n pupitred serve")
    );
    assert_eq!(
        harness
            .client
            .session(SERVER)
            .map(|hello| hello.agent_version),
        Some("0.0.0-test".to_owned())
    );
}

#[test]
fn a_hundred_polls_share_one_session_with_growing_ids() {
    let harness = Harness::electron(&["snapshot-loop.jsonl"]);

    for _ in 0..100 {
        let snapshot: Result<SnapshotResult, _> = block_on(harness.client.call(
            SERVER,
            "snapshot",
            (),
            Call::new().polled(),
        ));

        assert_eq!(
            snapshot.map(|s| s.machine.hostname),
            Ok("staging".to_owned())
        );
    }

    assert_eq!(harness.connections(), 1);
}

#[test]
fn a_followed_journal_streams_its_lines_before_the_answer() {
    let harness = Harness::electron(&["first-project-follow.jsonl"]);
    let lines = Arc::new(Mutex::new(Vec::new()));
    let heard = lines.clone();

    let answer: Result<ProjectLogsResult, _> = block_on(harness.client.call(
        SERVER,
        "project.logs",
        json!({ "name": "vite-starter", "process": "vite-starter", "lines": 200, "follow": true }),
        Call::new().on_event(move |event| {
            if let Ok(mut heard) = heard.lock() {
                heard.push(event.text("line").unwrap_or_default().to_owned());
            }
        }),
    ));

    assert_eq!(answer.map(|logs| logs.lines.len()), Ok(0));
    assert_eq!(
        lines.lock().map(|lines| lines.clone()).unwrap_or_default(),
        vec![
            "> vite-starter@0.0.0 dev",
            "VITE v7.3.5  ready in 312 ms",
            "Local: http://127.0.0.1:3000/"
        ]
    );
}

#[test]
fn an_agent_refusal_reaches_the_screen_with_its_fix() {
    let harness = Harness::electron(&["project-git-control.jsonl"]);
    let client = &harness.client;
    let project = json!({ "name": "flyleaf-api" });

    let list: Result<ProjectsList, _> =
        block_on(client.call(SERVER, "project.list", (), Call::new()));
    let branches: Result<ProjectBranchesResult, _> =
        block_on(client.call(SERVER, "project.branches", &project, Call::new()));

    assert_eq!(list.map(|list| list.projects.len()), Ok(1));
    assert_eq!(branches.map(|b| b.current), Ok("main".to_owned()));

    let _ = block_on(client.request(
        SERVER,
        "project.working_tree",
        Some(project.clone()),
        Call::new(),
    ));
    let _ = block_on(client.request(
        SERVER,
        "project.diff",
        Some(json!({ "name": "flyleaf-api", "path": "src/tva.ts" })),
        Call::new(),
    ));

    let checkout = block_on(client.request(
        SERVER,
        "project.checkout",
        Some(json!({ "name": "flyleaf-api", "branch": "feat/tarifs" })),
        Call::new(),
    ));

    let Err(CallError::Agent(refused)) = checkout else {
        panic!("expected the agent's refusal, got {checkout:?}");
    };

    assert_eq!(refused.code, "bad_request");
    assert_eq!(
        refused.fix.as_deref(),
        Some("Commite ou remise tes changements, puis réessaie.")
    );

    let restart: Result<ActionResult, _> =
        block_on(client.call(SERVER, "project.restart", &project, Call::new()));

    assert_eq!(restart.map(|r| r.state), Ok(contract::ProjectState::Online));
}

#[test]
fn a_git_read_rides_the_work_channel_beside_the_gestures() {
    let harness = Harness::electron(&["project-git-control.jsonl", "project-git-work.jsonl"]);
    let client = &harness.client;

    let list: Result<ProjectsList, _> =
        block_on(client.call(SERVER, "project.list", (), Call::new()));
    let git: Result<ProjectGitStatusResult, _> = block_on(client.call(
        SERVER,
        "project.git_status",
        json!({ "name": "flyleaf-api" }),
        Call::new(),
    ));

    assert!(list.is_ok());
    assert_eq!(git.map(|git| git.behind), Ok(3));
    assert_eq!(harness.connections(), 2);
}

#[test]
fn a_protocol_mismatch_is_final_and_never_retried() {
    let harness = Harness::electron(&["protocol-mismatch.jsonl"]);

    for _ in 0..3 {
        let answer = block_on(harness.client.request(SERVER, "ping", None, Call::new()));

        assert_eq!(
            answer.as_ref().map_err(CallError::code),
            Err("protocol_mismatch")
        );
    }

    assert_eq!(harness.connections(), 1);
}

#[test]
fn a_command_the_agent_does_not_name_is_refused_here() {
    let harness = Harness::electron(&["hello-reduced.jsonl"]);

    let snapshot = block_on(
        harness
            .client
            .request(SERVER, "snapshot", None, Call::new()),
    );
    let ping = block_on(harness.client.request(SERVER, "ping", None, Call::new()));

    assert_eq!(
        snapshot,
        Err(CallError::Refused(Refusal::Missing {
            cmd: "snapshot".to_owned(),
            agent: "0.0.0-test".to_owned()
        }))
    );
    assert!(ping.is_ok());
}

#[test]
fn a_silent_read_expires_without_poisoning_the_next() {
    let mut options = ClientOptions::default();

    options
        .timeouts
        .insert("snapshot".to_owned(), Duration::from_millis(300));

    let harness = Harness::new(
        &[
            electron("snapshot-timeout.jsonl"),
            electron("snapshot-loop.jsonl"),
        ],
        options,
    );

    let first = block_on(
        harness
            .client
            .request(SERVER, "snapshot", None, Call::new().polled()),
    );
    let second: Result<SnapshotResult, _> = block_on(harness.client.call(
        SERVER,
        "snapshot",
        (),
        Call::new().polled(),
    ));

    assert_eq!(first.as_ref().map_err(CallError::code), Err("timeout"));
    assert!(second.is_ok());
    assert_eq!(harness.connections(), 2);
}

#[test]
fn a_server_that_drops_at_hello_is_tried_a_few_times_then_reported() {
    let options = ClientOptions {
        backoff: Backoff {
            first: Duration::from_millis(10),
            max: Duration::from_millis(40),
            attempts: 4,
        },
        ..ClientOptions::default()
    };
    let harness = Harness::new(&[electron("dies-at-hello.jsonl")], options);

    let answer = block_on(harness.client.request(SERVER, "ping", None, Call::new()));

    assert_eq!(
        answer.as_ref().map_err(CallError::code),
        Err("disconnected")
    );
    assert_eq!(harness.connections(), 4);
}

#[test]
fn an_unknown_server_is_refused_without_any_ssh() {
    let harness = Harness::electron(&["hello-then-ping.jsonl"]);

    let answer = block_on(
        harness
            .client
            .request("elsewhere", "ping", None, Call::new()),
    );

    assert_eq!(answer, Err(CallError::Refused(Refusal::UnknownServer)));
    assert_eq!(harness.connections(), 0);
}

#[test]
fn an_install_rides_the_root_channel_with_its_secrets_on_the_next_line() {
    let harness = Harness::electron(&["install-secrets.jsonl"]);
    let steps = Arc::new(Mutex::new(0));
    let counted = steps.clone();

    let params = json!({
        "modules": ["db.postgres"],
        "config": { "db.postgres": { "version": "17" } },
        "secrets_stdin": true,
    });
    let call = Call::new()
        .secrets(json!({ "db.postgres": { "app_password": "s3cret-de-test" } }))
        .on_event(move |_| *counted.lock().unwrap_or_else(|e| e.into_inner()) += 1);

    let answer = block_on(
        harness
            .client
            .request(SERVER, "install", Some(params), call),
    );

    assert_eq!(
        answer.map(|result| result["report_path"].clone()),
        Ok(json!("/var/lib/pupitre/report.json"))
    );
    assert_eq!(*steps.lock().unwrap_or_else(|e| e.into_inner()), 4);
    assert!(!harness.argv().contains("s3cret"));
}

#[test]
fn a_wrong_secrets_line_is_refused_by_the_transcript() {
    let harness = Harness::electron(&["install-secrets.jsonl"]);

    let params = json!({
        "modules": ["db.postgres"],
        "config": { "db.postgres": { "version": "17" } },
        "secrets_stdin": true,
    });
    let call = Call::new().secrets(json!({ "db.postgres": { "app_password": "other" } }));

    let answer = block_on(
        harness
            .client
            .request(SERVER, "install", Some(params), call),
    );

    assert_eq!(answer.as_ref().map_err(CallError::code), Err("internal"));
}

#[test]
fn walking_away_from_a_follow_cuts_its_session() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let endless = own(
        folder.path(),
        "endless.jsonl",
        &format!(
            "{HELLO}@loop\n@pace 5\n> {{\"id\":2,\"cmd\":\"project.logs\",\"params\":{{\"name\":\"a\",\"process\":\"a\",\"follow\":true}}}}\n< {{\"id\":2,\"event\":\"log\",\"line\":\"tick\"}}\n"
        ),
    );
    let harness = Harness::new(&[endless.clone(), endless], ClientOptions::default());
    let ticks = Arc::new(Mutex::new(0));
    let counted = ticks.clone();
    let follow = || {
        harness.client.request(
            SERVER,
            "project.logs",
            Some(json!({ "name": "a", "process": "a", "follow": true })),
            Call::new().on_event({
                let counted = counted.clone();

                move |_| {
                    if let Ok(mut ticks) = counted.lock() {
                        *ticks += 1;
                    }
                }
            }),
        )
    };

    let outcome = block_on(select(
        Box::pin(follow()),
        Box::pin(async_io::Timer::after(Duration::from_millis(300))),
    ));

    let walked_away = matches!(outcome, Either::Right(_));

    drop(outcome);

    assert!(walked_away);
    assert!(ticks.lock().map(|ticks| *ticks).unwrap_or_default() > 5);

    let again = block_on(select(
        Box::pin(follow()),
        Box::pin(async_io::Timer::after(Duration::from_millis(200))),
    ));
    let walked_away = matches!(again, Either::Right(_));

    drop(again);

    assert!(walked_away);
    assert_eq!(harness.connections(), 2);
}

#[test]
fn an_event_alone_never_answers_the_request() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let stray = own(
        folder.path(),
        "stray.jsonl",
        &format!(
            "{HELLO}> {{\"id\":2,\"cmd\":\"ping\"}}\n< {{\"id\":2,\"event\":\"log\",\"line\":\"x\"}}\n"
        ),
    );
    let mut options = ClientOptions::default();

    options
        .timeouts
        .insert("ping".to_owned(), Duration::from_millis(300));

    let harness = Harness::new(&[stray], options);

    let answer = block_on(harness.client.request(SERVER, "ping", None, Call::new()));

    assert_eq!(answer.as_ref().map_err(CallError::code), Err("timeout"));
}

#[test]
fn a_line_past_four_mebibytes_cuts_the_channel() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let flood: String = "x".repeat(5 * 1024 * 1024);
    let flooding = own(
        folder.path(),
        "flood.jsonl",
        &format!(
            "{HELLO}> {{\"id\":2,\"cmd\":\"ping\"}}\n< {{\"id\":2,\"ok\":true,\"result\":{{\"ts\":\"{flood}\"}}}}\n"
        ),
    );
    let harness = Harness::new(&[flooding], ClientOptions::default());

    let answer = block_on(harness.client.request(SERVER, "ping", None, Call::new()));

    assert_eq!(
        answer,
        Err(CallError::Refused(Refusal::Flooded { limit_mib: 4 }))
    );
}

#[test]
fn a_second_sudo_prompt_refuses_the_root_channel_for_good() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let silent = own(
        folder.path(),
        "silent.jsonl",
        "@hang\n> {\"id\":1,\"cmd\":\"hello\",\"params\":\"*\"}\n",
    );
    let options = ClientOptions {
        sudo_held: Arc::new(|_| false),
        ..ClientOptions::default()
    };
    let harness = Harness::new(&[silent], options);

    harness.say_on_stderr("[sudo] pupitre-sudo: Sorry, try again. pupitre-sudo:");

    let first = block_on(harness.client.request(SERVER, "install", None, Call::new()));
    let again = block_on(harness.client.request(SERVER, "install", None, Call::new()));

    assert_eq!(
        first,
        Err(CallError::Refused(Refusal::SudoRefused { held: false }))
    );
    assert_eq!(
        first.map_err(|error| error.code().to_owned()),
        Err("privilege_required".to_owned())
    );
    assert_eq!(
        again,
        Err(CallError::Refused(Refusal::SudoRefused { held: false }))
    );
    assert_eq!(harness.connections(), 1);
}

fn install_through(transcripts: &[&str]) -> (Result<serde_json::Value, CallError>, Vec<String>) {
    let options = ClientOptions {
        now: Arc::new(|| UNIX_EPOCH + Duration::from_secs(1_788_523_200)),
        poll: Duration::from_millis(5),
        backoff: Backoff {
            first: Duration::from_millis(10),
            max: Duration::from_millis(40),
            attempts: 4,
        },
        ..ClientOptions::default()
    };
    let paths: Vec<PathBuf> = transcripts.iter().map(|name| electron(name)).collect();
    let harness = Harness::new(&paths, options);
    let steps = Arc::new(Mutex::new(Vec::new()));
    let seen = steps.clone();
    let params = json!({
        "modules": ["db.postgres"],
        "config": { "db.postgres": { "version": "17" } },
        "secrets_stdin": true,
    });
    let call = Call::new()
        .secrets(json!({ "db.postgres": { "app_password": "s3cret-de-test" } }))
        .on_event(move |event| {
            let step = format!(
                "{} {} {}",
                event.text("module").unwrap_or_default(),
                event.text("step").unwrap_or_default(),
                event.text("status").unwrap_or_default()
            );
            seen.lock().unwrap_or_else(|e| e.into_inner()).push(step);
        });

    let answer = block_on(
        harness
            .client
            .request(SERVER, "install", Some(params), call),
    );
    let steps = steps.lock().unwrap_or_else(|e| e.into_inner()).clone();

    (answer, steps)
}

#[test]
fn an_install_cut_midway_is_finished_from_the_report() {
    let (answer, steps) = install_through(&["install-cut.jsonl", "install-resume.jsonl"]);

    assert_eq!(
        steps,
        [
            "db.postgres apt start",
            "db.postgres apt ok",
            "db.postgres cluster start",
            "db.postgres cluster ok",
        ]
    );
    assert_eq!(
        answer,
        Ok(json!({
            "failed": [],
            "warned": ["db.postgres"],
            "report_path": "/var/lib/pupitre/report.json",
        }))
    );
}

#[test]
fn a_resume_reopens_the_channel_as_often_as_it_drops() {
    let (answer, _) = install_through(&[
        "install-cut.jsonl",
        "install-resume-cut-again.jsonl",
        "install-resume.jsonl",
    ]);

    assert_eq!(
        answer.map(|result| result["warned"].clone()),
        Ok(json!(["db.postgres"]))
    );
}

#[test]
fn a_cut_with_no_report_of_this_run_stays_a_cut() {
    for resumed in [
        "install-resume-none.jsonl",
        "install-resume-stale.jsonl",
        "install-resume-earlier.jsonl",
    ] {
        let (answer, _) = install_through(&["install-cut.jsonl", resumed]);

        assert_eq!(
            answer.as_ref().map_err(CallError::code),
            Err("disconnected"),
            "{resumed}"
        );
    }
}

#[test]
fn a_resume_follows_the_report_while_the_machine_still_works_and_trusts_a_slightly_early_clock() {
    let (running, steps) = install_through(&["install-cut.jsonl", "install-resume-running.jsonl"]);
    let (early, _) = install_through(&["install-cut.jsonl", "install-resume-close.jsonl"]);

    assert_eq!(steps.len(), 4);
    assert_eq!(
        running.map(|result| result["warned"].clone()),
        Ok(json!(["db.postgres"]))
    );
    assert_eq!(
        early.map(|result| result["warned"].clone()),
        Ok(json!(["db.postgres"]))
    );
}

#[test]
fn a_resume_keeps_trying_past_the_connection_window_while_the_command_has_time() {
    let options = ClientOptions {
        now: Arc::new(|| UNIX_EPOCH + Duration::from_secs(1_788_523_200)),
        poll: Duration::from_millis(5),
        backoff: Backoff {
            first: Duration::from_millis(1),
            max: Duration::from_millis(5),
            attempts: 2,
        },
        connect: Duration::from_secs(2),
        ..ClientOptions::default()
    };
    let names = [
        "install-cut.jsonl",
        "dies-at-hello.jsonl",
        "dies-at-hello.jsonl",
        "dies-at-hello.jsonl",
        "dies-at-hello.jsonl",
        "install-resume.jsonl",
    ];
    let harness = Harness::new(&names.map(electron), options);
    let params = json!({
        "modules": ["db.postgres"],
        "config": { "db.postgres": { "version": "17" } },
        "secrets_stdin": true,
    });
    let call = Call::new()
        .timeout(Duration::from_secs(10))
        .secrets(json!({ "db.postgres": { "app_password": "s3cret-de-test" } }));

    let answer = block_on(
        harness
            .client
            .request(SERVER, "install", Some(params), call),
    );

    assert_eq!(
        answer.map(|result| result["warned"].clone()),
        Ok(json!(["db.postgres"]))
    );
    assert_eq!(harness.connections(), 6);
}

#[test]
fn a_failure_message_survives_the_replay_from_the_report() {
    let options = ClientOptions {
        now: Arc::new(|| UNIX_EPOCH + Duration::from_secs(1_788_523_200)),
        poll: Duration::from_millis(5),
        ..ClientOptions::default()
    };
    let names = [
        "install-fail-message-cut.jsonl",
        "install-fail-message-resume.jsonl",
    ];
    let harness = Harness::new(&names.map(electron), options);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let noted = seen.clone();
    let params =
        json!({ "modules": ["db.mysql"], "config": { "db.mysql": {} }, "secrets_stdin": false });
    let call = Call::new().on_event(move |event| {
        let line = format!(
            "{} {} {}",
            event.text("step").unwrap_or_default(),
            event.text("status").unwrap_or_default(),
            event.text("message").unwrap_or_default()
        );
        noted
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(line.trim().to_owned());
    });

    let answer = block_on(
        harness
            .client
            .request(SERVER, "install", Some(params), call),
    );

    assert_eq!(
        answer.map(|result| result["failed"].clone()),
        Ok(json!(["db.mysql"]))
    );
    assert_eq!(
        *seen.lock().unwrap_or_else(|e| e.into_inner()),
        [
            "apt start",
            "apt fail E: Unable to locate package mysql-server"
        ]
    );
}

#[test]
fn a_cut_harden_is_not_resumed_from_an_install_report() {
    let harness = Harness::electron(&["harden-cut.jsonl", "install-resume.jsonl"]);

    let answer = block_on(harness.client.request(
        SERVER,
        "harden",
        Some(json!({ "user": "dev" })),
        Call::new(),
    ));

    assert_eq!(
        answer.as_ref().map_err(CallError::code),
        Err("disconnected")
    );
    assert_eq!(harness.connections(), 1);
}

const REPEATED: &str = r#"> {"id":1,"cmd":"hello","params":{"app_version":"0.1.0","locale":"en","protocol":3}}
< {"id":1,"ok":true,"result":{"agent_version":"0.0.0-test","protocol":3,"license":"dev","capabilities":[]}}
@repeat
> {"id":2,"cmd":"reboot"}
< {"id":2,"ok":true,"result":{}}
"#;

fn resting(rests: bool) -> (Harness, Arc<Mutex<Vec<ChannelState>>>, TempDir) {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let transcript = own(
        folder.path(),
        "repeated.jsonl",
        &REPEATED.replace("reboot", if rests { "snapshot" } else { "reboot" }),
    );
    let changes = Arc::new(Mutex::new(Vec::new()));
    let noted = changes.clone();
    let options = ClientOptions {
        idle: Duration::from_millis(20),
        rests: Arc::new(move || rests),
        on_channel: Arc::new(move |_, _, state| {
            noted.lock().unwrap_or_else(|e| e.into_inner()).push(state);
        }),
        ..ClientOptions::default()
    };
    let harness = Harness::new(&[transcript], options);

    (harness, changes, folder)
}

#[test]
fn an_idle_root_session_closes_quietly_and_reopens_on_the_next_gesture() {
    let (harness, changes, _transcripts) = resting(false);

    assert!(block_on(harness.client.request(SERVER, "reboot", None, Call::new())).is_ok());
    std::thread::sleep(Duration::from_millis(150));
    assert!(block_on(harness.client.request(SERVER, "reboot", None, Call::new())).is_ok());

    assert_eq!(harness.connections(), 2);
    assert_eq!(
        *changes.lock().unwrap_or_else(|e| e.into_inner()),
        [ChannelState::Open, ChannelState::Open]
    );
}

#[test]
fn a_passwordless_session_stays_open_unless_the_app_rests() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let awake = Harness::new(
        &[own(
            folder.path(),
            "awake.jsonl",
            &REPEATED.replace("reboot", "snapshot"),
        )],
        ClientOptions {
            idle: Duration::from_millis(20),
            ..ClientOptions::default()
        },
    );
    let (asleep, _, _transcripts) = resting(true);

    for harness in [&awake, &asleep] {
        assert!(
            block_on(
                harness
                    .client
                    .request(SERVER, "snapshot", None, Call::new())
            )
            .is_ok()
        );
    }
    std::thread::sleep(Duration::from_millis(150));
    for harness in [&awake, &asleep] {
        assert!(
            block_on(
                harness
                    .client
                    .request(SERVER, "snapshot", None, Call::new())
            )
            .is_ok()
        );
    }

    assert_eq!(awake.connections(), 1);
    assert_eq!(asleep.connections(), 2);
}

#[test]
fn a_command_waiting_its_turn_says_so_and_one_that_leaves_at_once_does_not() {
    let harness = Harness::electron(&["snapshot-loop.jsonl"]);
    let queued = Arc::new(Mutex::new(Vec::new()));
    let note = |name: &'static str| {
        let queued = queued.clone();
        Call::new().on_queued(move || queued.lock().unwrap_or_else(|e| e.into_inner()).push(name))
    };

    let (first, second) = block_on(futures::future::join(
        harness
            .client
            .request(SERVER, "snapshot", None, note("first")),
        harness
            .client
            .request(SERVER, "snapshot", None, note("second")),
    ));
    let third = block_on(
        harness
            .client
            .request(SERVER, "snapshot", None, note("third")),
    );

    assert!(first.is_ok() && second.is_ok() && third.is_ok());
    assert_eq!(
        *queued.lock().unwrap_or_else(|e| e.into_inner()),
        ["second"]
    );
}

#[test]
fn a_folder_being_emptied_holds_neither_a_listing_nor_another_removal() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = folder.path().to_owned();
    let launched = Arc::new(Mutex::new(Vec::new()));
    let noted = launched.clone();
    let launcher = SshLauncher::new(env!("CARGO_BIN_EXE_fake-ssh"), move |_, purpose| {
        let mut held = noted.lock().unwrap_or_else(|e| e.into_inner());
        let state = root.join(held.len().to_string());
        let exchange = match purpose {
            Purpose::Removal(_) => {
                "@hang\n> {\"id\":2,\"cmd\":\"fs.remove\",\"params\":{\"path\":\"deps\",\"recursive\":true}}\n"
            }
            _ => {
                "> {\"id\":2,\"cmd\":\"fs.list\",\"params\":{\"path\":\"\"}}\n< {\"id\":2,\"ok\":true,\"result\":{\"path\":\"\",\"entries\":[],\"truncated\":false}}\n"
            }
        };

        held.push(purpose);
        std::fs::create_dir_all(&state).ok()?;

        let transcript = own(&state, "lane.jsonl", &format!("{HELLO}{exchange}"));
        let config = own(
            &state,
            "config",
            &format!(
                "State {}\nTranscript {}",
                state.display(),
                transcript.display()
            ),
        );

        Some(SshTarget {
            args: vec![
                "-F".to_owned(),
                config.display().to_string(),
                "srv".to_owned(),
            ],
            remote: serve_as("dev"),
        })
    });
    let client = AgentClient::new(Arc::new(launcher), ClientOptions::default());
    let remove = || {
        client.request(
            SERVER,
            "fs.remove",
            Some(json!({ "path": "deps", "recursive": true })),
            Call::new(),
        )
    };
    let removals = futures::future::join(remove(), remove());
    let listing = client.request(SERVER, "fs.list", Some(json!({ "path": "" })), Call::new());

    let Either::Right((listed, removals)) = block_on(select(Box::pin(removals), Box::pin(listing)))
    else {
        panic!("a removal ended before the listing");
    };

    assert!(listed.is_ok(), "{listed:?}");
    drop(removals);
    assert_eq!(
        *launched.lock().unwrap_or_else(|e| e.into_inner()),
        [Purpose::Removal(0), Purpose::Removal(1), Purpose::Files(0)]
    );
}

#[test]
fn a_result_off_the_contract_is_refused_only_where_it_becomes_a_command_line() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let transcript = own(
        folder.path(),
        "shape.jsonl",
        &format!(
            "{HELLO}@repeat\n> {{\"id\":2,\"cmd\":\"snapshot\"}}\n< {{\"id\":2,\"ok\":true,\"result\":{{\"command\":[\"sh\",\"-c\"]}}}}\n"
        ),
    );
    let enforced = Harness::new(
        std::slice::from_ref(&transcript),
        ClientOptions {
            enforced_results: ["snapshot".to_owned()].into(),
            ..ClientOptions::default()
        },
    );
    let traced = Harness::new(
        &[transcript],
        ClientOptions {
            validate_results: true,
            ..ClientOptions::default()
        },
    );

    assert!(matches!(
        block_on(enforced.client.request(SERVER, "snapshot", None, Call::new())),
        Err(CallError::Shape { cmd, .. }) if cmd == "snapshot"
    ));
    assert_eq!(
        block_on(traced.client.request(SERVER, "snapshot", None, Call::new())),
        Ok(json!({ "command": ["sh", "-c"] }))
    );
}

#[test]
fn a_channel_the_app_closed_is_neither_reopened_nor_resumed() {
    let harness = Arc::new(Harness::electron(&["install-hangs.jsonl"]));
    let running = harness.clone();
    let install = std::thread::spawn(move || {
        let params = json!({
            "modules": ["db.postgres"],
            "config": { "db.postgres": { "version": "17" } },
            "secrets_stdin": true,
        });
        let call =
            Call::new().secrets(json!({ "db.postgres": { "app_password": "s3cret-de-test" } }));

        block_on(
            running
                .client
                .request(SERVER, "install", Some(params), call),
        )
    });

    while harness.connections() == 0 || harness.client.session(SERVER).is_none() {
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(100));
    harness.client.close(SERVER);

    let answer = install
        .join()
        .unwrap_or_else(|_| panic!("the install thread panicked"));

    assert_eq!(answer, Err(CallError::Refused(Refusal::Closed)));
    assert_eq!(harness.connections(), 1);
}

#[test]
fn the_privileged_serve_line_swallows_the_password_when_sudo_needs_none() {
    assert_eq!(privileged_serve_as("root"), "pupitred serve --privileged");
    assert_eq!(
        privileged_serve_as("dev"),
        "if sudo -n true 2>/dev/null; then IFS= read -r p; exec sudo -n pupitred serve --privileged; fi; exec sudo -S -p 'pupitre-sudo:' pupitred serve --privileged"
    );
}

#[test]
fn a_session_opened_before_the_app_rests_closes_once_it_does() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let resting = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let read = resting.clone();
    let harness = Harness::new(
        &[own(
            folder.path(),
            "rested.jsonl",
            &REPEATED.replace("reboot", "snapshot"),
        )],
        ClientOptions {
            idle: Duration::from_millis(20),
            rests: Arc::new(move || read.load(std::sync::atomic::Ordering::SeqCst)),
            ..ClientOptions::default()
        },
    );
    let snapshot = || {
        block_on(
            harness
                .client
                .request(SERVER, "snapshot", None, Call::new()),
        )
    };

    assert!(snapshot().is_ok());

    resting.store(true, std::sync::atomic::Ordering::SeqCst);
    harness.client.rest();
    std::thread::sleep(Duration::from_millis(150));

    assert!(snapshot().is_ok());
    assert_eq!(harness.connections(), 2);
}
