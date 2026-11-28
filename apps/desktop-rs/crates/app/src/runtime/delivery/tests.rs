use std::cell::{Cell, RefCell};

use agent_client::Refusal;
use agent_client::agent_binary::{agent_ssh_args, install_command_as, pushed_input};
use futures::channel::mpsc::unbounded;
use futures::executor::block_on;
use futures::future::{pending, ready};
use platform::ReleaseChannel;

use super::*;

const TOKEN: &str = "enrol-token-secret";
const PASSWORD: &str = "k7m2-pq4x-sudo-secret";

fn disconnected() -> CallError {
    CallError::from(Refusal::Dropped {
        detail: "the channel dropped".to_owned(),
    })
}

fn payload() -> AgentPayload {
    AgentPayload {
        arch: "amd64".to_owned(),
        version: "2.7.0".to_owned(),
        signature: None,
        path: "pupitred 2.7.0".to_owned(),
        sha256: "0".repeat(64),
        content: b"agent bytes".to_vec(),
    }
}

/// Steps that answer as told and note each call, so the order is read back.
struct Fake {
    calls: RefCell<Vec<&'static str>>,
    refuse_prepare: bool,
    enrol_disconnects: Cell<usize>,
    enrolled_after_ping: bool,
    stall_prepare: bool,
    grant_noted: Cell<bool>,
}

impl Fake {
    fn new() -> Self {
        Self {
            calls: RefCell::new(Vec::new()),
            refuse_prepare: false,
            enrol_disconnects: Cell::new(0),
            enrolled_after_ping: false,
            stall_prepare: false,
            grant_noted: Cell::new(false),
        }
    }

    fn note(&self, call: &'static str) {
        self.calls.borrow_mut().push(call);
    }

    fn count(&self, call: &str) -> usize {
        self.calls
            .borrow()
            .iter()
            .filter(|held| **held == call)
            .count()
    }
}

impl Steps for Fake {
    fn probe(&self) -> LocalBoxFuture<'_, Result<String, CallError>> {
        self.note("probe");
        ready(Ok("amd64".to_owned())).boxed_local()
    }

    fn prepare(&self, _: String) -> LocalBoxFuture<'_, Result<Prepared, CallError>> {
        self.note("prepare");

        if self.stall_prepare {
            return pending().boxed_local();
        }

        if self.refuse_prepare {
            return ready(Err(refused(
                "bad_signature",
                "the agent release does not match its signature",
            )))
            .boxed_local();
        }

        self.grant_noted.set(true);
        ready(Ok(Prepared {
            user: "dev".to_owned(),
            payload: payload(),
            enrollment: Some(EnrollmentSummary {
                server_id: "plat-1".to_owned(),
                version: "2.7.0".to_owned(),
                channel: ReleaseChannel::Stable,
                available: true,
            }),
        }))
        .boxed_local()
    }

    fn send(&self, prepared: &Prepared) -> LocalBoxFuture<'_, Result<AgentDelivery, CallError>> {
        self.note("send");
        ready(Ok(AgentDelivery {
            arch: prepared.payload.arch.clone(),
            sha256: prepared.payload.sha256.clone(),
            bytes: prepared.payload.content.len(),
            path: "/usr/local/bin/pupitred".to_owned(),
        }))
        .boxed_local()
    }

    fn token(&self, platform_server_id: &str) -> Option<String> {
        (platform_server_id == "plat-1").then(|| TOKEN.to_owned())
    }

    fn enrolled(&self) -> bool {
        self.enrolled_after_ping && self.count("ping") > 0
    }

    fn enrol(&self, token: &str) -> LocalBoxFuture<'_, Result<(), CallError>> {
        assert_eq!(token, TOKEN);
        self.note("enrol");

        let left = self.enrol_disconnects.get();

        if left > 0 {
            self.enrol_disconnects.set(left - 1);
            return ready(Err(disconnected())).boxed_local();
        }

        ready(Ok(())).boxed_local()
    }

    fn ping(&self) -> LocalBoxFuture<'_, Result<(), CallError>> {
        self.note("ping");
        ready(Ok(())).boxed_local()
    }

    fn pause(&self) -> LocalBoxFuture<'_, ()> {
        self.note("pause");
        ready(()).boxed_local()
    }

    fn device_key(&self) -> Option<String> {
        Some("ssh-ed25519 AAAAC3device laptop@home".to_owned())
    }

    fn trust(&self, public_key: &str) -> LocalBoxFuture<'_, Result<(), CallError>> {
        assert_eq!(public_key, "ssh-ed25519 AAAAC3device");
        self.note("trust");
        ready(Ok(())).boxed_local()
    }
}

fn run(fake: &Fake) -> (Result<Delivered, CallError>, Vec<SendPhase>) {
    let (sender, mut phases) = unbounded();
    let answer = block_on(deliver(fake, &sender));
    let mut seen = Vec::new();

    drop(sender);

    while let Ok(phase) = phases.try_recv() {
        seen.push(phase);
    }

    (answer, seen)
}

#[test]
fn each_step_follows_the_one_before_and_the_phases_say_so() {
    let fake = Fake::new();
    let (answer, phases) = run(&fake);

    assert!(answer.is_ok());
    assert_eq!(
        *fake.calls.borrow(),
        ["probe", "prepare", "send", "enrol", "trust"]
    );
    assert_eq!(phases, SendPhase::ALL);
}

#[test]
fn a_release_that_fails_verification_stops_before_anything_is_sent() {
    let fake = Fake {
        refuse_prepare: true,
        ..Fake::new()
    };
    let (answer, _) = run(&fake);

    assert!(answer.is_err_and(|error| error.code() == "bad_signature"));
    assert_eq!(*fake.calls.borrow(), ["probe", "prepare"]);
    assert!(!fake.grant_noted.get());
}

#[test]
fn a_dropped_enrolment_is_tried_again_four_times_and_no_more() {
    let fake = Fake {
        enrol_disconnects: Cell::new(10),
        ..Fake::new()
    };
    let (answer, _) = run(&fake);

    assert!(answer.is_err_and(|error| error.is_disconnected()));
    assert_eq!(fake.count("enrol"), 1 + ENROL_RETRIES);
    assert_eq!(fake.count("pause"), ENROL_RETRIES);
    assert_eq!(fake.count("trust"), 0);
}

#[test]
fn a_machine_enrolled_before_the_cut_is_not_sent_its_spent_token_again() {
    let fake = Fake {
        enrol_disconnects: Cell::new(10),
        enrolled_after_ping: true,
        ..Fake::new()
    };
    let (answer, _) = run(&fake);

    assert!(answer.is_ok());
    assert_eq!(fake.count("enrol"), 1);
    assert_eq!(fake.count("trust"), 1);
}

#[test]
fn a_delivery_dropped_mid_way_leaves_no_grant_half_noted() {
    let fake = Fake {
        stall_prepare: true,
        ..Fake::new()
    };
    let (sender, _phases) = unbounded();

    assert!(deliver(&fake, &sender).now_or_never().is_none());
    assert!(!fake.grant_noted.get());
    assert_eq!(fake.count("send"), 0);
}

#[test]
fn a_noted_grant_is_written_whole() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let file = folder.path().join(SERVERS_FILE);

    std::fs::write(
        &file,
        r#"{"servers":[{"id":"srv-1","name":"Atelier","host":"203.0.113.10","port":22,"user":"root"}]}"#,
    )
    .unwrap_or_else(|error| panic!("{error}"));

    note_grant(folder.path(), "srv-1", "plat-1");

    let store = ServersStore::open(&file).unwrap_or_else(|error| panic!("{error}"));
    let grant = store
        .by_id("srv-1")
        .and_then(|server| server.grant.clone())
        .unwrap_or_default();

    assert_eq!(grant.get("id"), Some(&json!("plat-1")));
    assert_eq!(grant.get("status"), Some(&json!("enrolling")));
    assert_eq!(grant.get("listed"), Some(&json!(true)));
    assert_eq!(grant.get("keyReady"), Some(&json!(false)));
}

#[test]
fn the_sudo_password_rides_stdin_and_never_the_command_line() {
    let command = install_command_as("dev", "2.7.0", None).unwrap_or_default();
    let args = agent_ssh_args(
        &[
            "-F".to_owned(),
            "config".to_owned(),
            "pupitre-srv-1".to_owned(),
        ],
        &command,
    );
    let input = pushed_input("dev", &payload(), Some(PASSWORD));

    assert!(args.iter().all(|arg| !arg.contains(PASSWORD)));
    assert!(input.starts_with(format!("{PASSWORD}\n").as_bytes()));
}

#[test]
fn no_refusal_carries_a_secret() {
    let refusing = [
        Fake {
            refuse_prepare: true,
            ..Fake::new()
        },
        Fake {
            enrol_disconnects: Cell::new(10),
            ..Fake::new()
        },
    ];

    for fake in &refusing {
        let (answer, _) = run(fake);
        let said = answer
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();

        assert!(!said.is_empty());
        assert!(!said.contains(TOKEN));
        assert!(!said.contains(PASSWORD));
    }
}

#[test]
fn a_build_without_a_published_release_is_refused_with_a_remedy_and_never_falls_back() {
    let CallError::Agent(said) = enrolment_refused(&EnrollmentError::Unpublished) else {
        panic!("an agent refusal");
    };

    assert_eq!(said.code, "release_not_found");
    assert!(said.fix.is_some_and(|fix| !fix.is_empty()));
}

#[test]
fn a_development_build_carries_the_rust_agent() {
    if std::env::var_os("PUPITRE_AGENT_DIST").is_some() {
        return;
    }

    assert!(agent_dist().is_some_and(|dist| dist.ends_with("agent-rs/dist")));
}
