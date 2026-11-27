use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use agent_client::agent_binary::{CarriedAgent, CarriedRelease};
use agent_client::probe::ProbeFailure;
use agent_client::replay::{Transcript, TranscriptLauncher};
use agent_client::{AgentClient, Backoff, Call, CallError, ClientOptions};
use contract::compat::Compatibility;
use contract::schema::ProbeResult;
use futures::executor::block_on;
use pupitre_platform::{
    AgentRequests, AgentUpdateDeps, LatestAgentRelease, OfferSource, SharedReads, UpdateError,
    VersionOrder, judged_for_app, order_of, read_agent_update, run_agent_upgrade,
    run_module_upgrade,
};
use serde_json::json;

const SERVER: &str = "staging";
const SIGNATURE: &str = "c2lnbmF0dXJlLWVkMjU1MTktZGUtdGVzdA==";

fn fixture(name: &str) -> Transcript {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../desktop/src/main/__tests__/fixtures")
        .join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));

    Transcript::parse(&text).unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn client(names: &[&str]) -> (AgentClient, Arc<TranscriptLauncher>) {
    let launcher = Arc::new(TranscriptLauncher::new(
        names.iter().map(|name| fixture(name)).collect(),
    ));
    let options = ClientOptions {
        backoff: Backoff {
            first: std::time::Duration::from_millis(5),
            max: std::time::Duration::from_millis(20),
            attempts: 2,
        },
        ..ClientOptions::default()
    };

    (AgentClient::new(launcher.clone(), options), launcher)
}

fn release(signature: Option<&str>) -> CarriedRelease {
    CarriedRelease {
        agent: CarriedAgent {
            version: "0.4.0".to_owned(),
            arch: "amd64".to_owned(),
            notes: vec!["Mise à jour de l'agent sans terminal.".to_owned()],
            signed: signature.is_some(),
        },
        signature: signature.map(str::to_owned),
    }
}

fn probe_result() -> ProbeResult {
    serde_json::from_value(json!({
        "agent_version": "0.2.0", "arch": "arm64", "disk_free_gb": 38, "docker": false, "installed_modules": [],
        "os": "ubuntu", "panel": null, "ports": [], "ram_mb": 8192, "sudo": true, "version": "24.04",
        "verdict": { "fixes": [], "kind": "managed", "level": "ready", "reasons": [] },
    }))
    .unwrap_or_else(|error| panic!("{error}"))
}

struct Setup {
    carried: Option<&'static str>,
    signed: bool,
    published: Option<&'static str>,
    probed: Arc<Mutex<usize>>,
}

impl Setup {
    fn new() -> Self {
        Self {
            carried: Some("amd64"),
            signed: true,
            published: None,
            probed: Arc::default(),
        }
    }

    fn run<T>(
        &self,
        client: &AgentClient,
        work: impl FnOnce(&AgentUpdateDeps<'_, AgentClient>) -> T,
    ) -> T {
        let probed = self.probed.clone();
        let probe = move |_: &str| -> Result<ProbeResult, ProbeFailure> {
            *probed.lock().unwrap_or_else(|e| e.into_inner()) += 1;
            Ok(probe_result())
        };
        let (carried_arch, signed) = (self.carried, self.signed);
        let carried = move |arch: &str| {
            (Some(arch) == carried_arch).then(|| release(signed.then_some(SIGNATURE)))
        };
        let published_version = self.published;
        let published = move |arch: &str| {
            published_version.map(|version| LatestAgentRelease {
                version: version.to_owned(),
                arch: arch.to_owned(),
                sha256: String::new(),
                signature: SIGNATURE.to_owned(),
            })
        };
        let declared = |_: &str| -> Result<Vec<String>, CallError> {
            Ok(vec!["runtime.node".to_owned(), "db.postgres".to_owned()])
        };

        work(&AgentUpdateDeps {
            client,
            probe: &probe,
            carried: &carried,
            published: &published,
            declared: &declared,
            app_version: "0.2.0",
        })
    }
}

#[test]
fn the_carried_agent_is_announced_when_it_is_newer_with_the_sheet_verdict() {
    let (client, _) = client(&["agent-update-control.jsonl"]);

    let state = Setup::new()
        .run(&client, |deps| block_on(read_agent_update(SERVER, deps)))
        .unwrap_or_else(|error| panic!("{error}"));

    assert_eq!(state.installed.as_deref(), Some("0.3.0"));
    assert_eq!(
        state.offer.as_ref().map(|offer| (
            offer.source,
            offer.agent.version.as_str(),
            offer.agent.signed
        )),
        Some((OfferSource::App, "0.4.0", true))
    );
    assert_eq!(state.order, VersionOrder::Ahead);
    assert_eq!(state.floor, Some("0.2.0"));
    assert_eq!(state.verdict, Compatibility::Ok);
    assert!(!state.platform);
}

#[test]
fn the_published_version_wins_unless_the_carried_one_is_ahead() {
    let newer = Setup {
        published: Some("0.5.0"),
        ..Setup::new()
    };
    let older = Setup {
        published: Some("0.2.0"),
        ..Setup::new()
    };
    let (live, _) = client(&["agent-update-live.jsonl"]);
    let (again, _) = client(&["agent-update-live.jsonl"]);

    let platform = newer.run(&live, |deps| block_on(read_agent_update(SERVER, deps)));
    let carried = older.run(&again, |deps| block_on(read_agent_update(SERVER, deps)));

    assert_eq!(
        platform
            .ok()
            .and_then(|state| state.offer)
            .map(|offer| (offer.source, offer.agent.version)),
        Some((OfferSource::Platform, "0.5.0".to_owned()))
    );
    assert_eq!(
        carried.as_ref().ok().map(|state| state.platform),
        Some(true)
    );
    assert_eq!(
        carried
            .ok()
            .and_then(|state| state.offer)
            .map(|offer| offer.source),
        Some(OfferSource::App)
    );
}

#[test]
fn an_agent_ahead_of_the_app_or_an_architecture_not_carried_compares_as_it_should() {
    let (ahead, _) = client(&["agent-update-ahead.jsonl"]);
    let (control, _) = client(&["agent-update-control.jsonl"]);

    let behind = Setup::new().run(&ahead, |deps| block_on(read_agent_update(SERVER, deps)));
    let nothing = Setup {
        carried: None,
        ..Setup::new()
    }
    .run(&control, |deps| block_on(read_agent_update(SERVER, deps)));

    assert_eq!(
        behind.map(|state| (state.installed, state.order)),
        Ok((Some("0.9.0".to_owned()), VersionOrder::Behind))
    );
    assert_eq!(
        nothing.map(|state| (state.offer, state.order)),
        Ok((None, VersionOrder::Unknown))
    );
}

#[test]
fn the_timer_never_probes_but_a_gesture_does() {
    let setup = Setup {
        carried: Some("arm64"),
        ..Setup::new()
    };
    let (timer, _) = client(&["protocol-mismatch.jsonl"]);
    let (gesture, _) = client(&["protocol-mismatch.jsonl"]);

    let read = setup.run(&timer, |deps| block_on(read_agent_update(SERVER, deps)));

    assert_eq!(
        read.map_err(|error| error.code().to_owned()).map(drop),
        Err("protocol_mismatch".to_owned())
    );
    assert_eq!(*setup.probed.lock().unwrap_or_else(|e| e.into_inner()), 0);

    let upgraded = setup.run(&gesture, |deps| {
        block_on(run_agent_upgrade(SERVER, |_| {}, deps))
    });

    assert_eq!(*setup.probed.lock().unwrap_or_else(|e| e.into_inner()), 1);
    assert_eq!(
        upgraded.map_err(|error| error.code().to_owned()).map(drop),
        Err("protocol_mismatch".to_owned())
    );
}

#[test]
fn an_upgrade_sends_the_carried_signature_then_migrates_on_a_new_session() {
    let (client, launcher) = client(&[
        "agent-update-control.jsonl",
        "agent-upgrade-ok.jsonl",
        "agent-migrate-ok.jsonl",
    ]);
    let events = Arc::new(Mutex::new(0));
    let counted = events.clone();

    let outcome = Setup::new()
        .run(&client, |deps| {
            block_on(run_agent_upgrade(
                SERVER,
                move |_| *counted.lock().unwrap_or_else(|e| e.into_inner()) += 1,
                deps,
            ))
        })
        .unwrap_or_else(|error| panic!("{error}"));

    assert_eq!(outcome.upgrade.previous_version, "0.3.0");
    assert!(outcome.upgrade.restarting);
    assert_eq!(
        outcome
            .migration
            .map(|migration| (migration.revision, migration.applied[0].slug.clone())),
        Some((2, "rename-tz".to_owned()))
    );
    assert_eq!(*events.lock().unwrap_or_else(|e| e.into_inner()), 2);
    assert_eq!(launcher.started(), 3);
}

#[test]
fn a_pre_ledger_agent_has_nothing_to_migrate_and_a_refusal_comes_back_as_is() {
    let (plain, _) = client(&["agent-update-control.jsonl", "agent-upgrade-ok.jsonl"]);
    let (refused, _) = client(&["agent-update-control.jsonl", "agent-upgrade-refused.jsonl"]);

    let outcome = Setup::new().run(&plain, |deps| {
        block_on(run_agent_upgrade(SERVER, |_| {}, deps))
    });
    let failure = Setup::new().run(&refused, |deps| {
        block_on(run_agent_upgrade(SERVER, |_| {}, deps))
    });

    assert_eq!(outcome.map(|outcome| outcome.migration), Ok(None));

    let Err(UpdateError::Agent(CallError::Agent(error))) = failure else {
        panic!("the refusal did not come back from the agent");
    };

    assert_eq!(error.code, "bad_signature");
    assert!(
        error
            .fix
            .is_some_and(|fix| fix.starts_with("Relance la mise à jour"))
    );
}

#[test]
fn without_a_signature_only_a_platform_that_answers_lets_the_upgrade_go() {
    let unsigned = Setup {
        signed: false,
        ..Setup::new()
    };
    let (live, _) = client(&["agent-update-live.jsonl", "agent-upgrade-unsigned.jsonl"]);
    let (cut, cut_launcher) = client(&["agent-update-control.jsonl"]);

    let upgraded = unsigned.run(&live, |deps| {
        block_on(run_agent_upgrade(SERVER, |_| {}, deps))
    });
    let refused = unsigned.run(&cut, |deps| {
        block_on(run_agent_upgrade(SERVER, |_| {}, deps))
    });

    assert_eq!(
        upgraded.map(|outcome| outcome.upgrade.version),
        Ok("0.4.0".to_owned())
    );
    assert_eq!(
        refused,
        Err(UpdateError::Unsigned {
            arch: "amd64".to_owned(),
            version: "0.4.0".to_owned()
        })
    );
    assert_eq!(cut_launcher.started(), 1);
}

#[test]
fn a_module_upgrade_replays_declared_modules_and_refuses_a_stranger() {
    let (client, _) = client(&["module-upgrade.jsonl"]);
    let (unused, launcher) = self::client(&["hello-only.jsonl"]);
    let modules = ["runtime.node".to_owned(), "db.postgres".to_owned()];

    let report = Setup::new().run(&client, |deps| {
        block_on(run_module_upgrade(SERVER, &modules, |_| {}, deps))
    });
    let stranger = Setup::new().run(&unused, |deps| {
        block_on(run_module_upgrade(
            SERVER,
            &["db.mongodb".to_owned()],
            |_| {},
            deps,
        ))
    });

    assert_eq!(
        report.map(|report| (report.failed, report.warned)),
        Ok((
            vec!["db.postgres".to_owned()],
            vec!["runtime.node".to_owned()]
        ))
    );
    assert_eq!(
        stranger.map_err(|error| error.code().to_owned()).map(drop),
        Err("module_not_found".to_owned())
    );
    assert_eq!(launcher.started(), 0);
}

#[test]
fn a_managed_machine_of_an_older_generation_is_judged_outdated() {
    let judged = judged_for_app(probe_result(), "2.0.0");

    assert_eq!(judged.verdict.up_to_date, Some(false));
    assert_eq!(judged.verdict.level.as_str(), "warning");
    assert_eq!(judged_for_app(probe_result(), "0.2.0"), probe_result());
    assert_eq!(
        order_of(Some("v0.4.0"), Some("0.4.0-3-gabc")),
        VersionOrder::Same
    );
    assert_eq!(order_of(Some("dev"), Some("0.4.0")), VersionOrder::Unknown);
}

/// Answers once polled twice, so a second read can land while the first is in flight.
struct Slow {
    snapshots: Arc<Mutex<usize>>,
}

struct YieldOnce(bool);

impl Future for YieldOnce {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.0 {
            return Poll::Ready(());
        }

        self.0 = true;
        cx.waker().wake_by_ref();
        Poll::Pending
    }
}

impl AgentRequests for Slow {
    fn request(
        &self,
        _server: &str,
        _cmd: &str,
        _params: Option<serde_json::Value>,
        _call: Call,
    ) -> impl Future<Output = Result<serde_json::Value, CallError>> {
        *self.snapshots.lock().unwrap_or_else(|e| e.into_inner()) += 1;

        async {
            YieldOnce(false).await;
            Ok(json!({
                "machine": { "hostname": "staging", "os": "ubuntu", "version": "24.04", "arch": "amd64", "cores": 4, "uptime_s": 1, "load": [0.1, 0.2, 0.1], "ram_total_mb": 8192, "ram_used_mb": 2048, "swap_mb": 0, "disk_total_gb": 80, "disk_free_gb": 38, "agent_version": "0.3.0" },
                "services": [], "projects": [], "sessions": [], "license": "restricted",
            }))
        }
    }

    fn close(&self, _server: &str) {}

    fn session(&self, _server: &str) -> Option<contract::HelloResult> {
        None
    }
}

#[test]
fn a_read_landing_during_another_shares_its_answer_and_the_next_one_reads_again() {
    let snapshots = Arc::new(Mutex::new(0));
    let slow = Slow {
        snapshots: snapshots.clone(),
    };
    let reads = SharedReads::default();
    let probe = |_: &str| -> Result<ProbeResult, ProbeFailure> { Ok(probe_result()) };
    let carried = |_: &str| None;
    let published = |_: &str| None;
    let declared = |_: &str| -> Result<Vec<String>, CallError> { Ok(Vec::new()) };
    let deps = AgentUpdateDeps {
        client: &slow,
        probe: &probe,
        carried: &carried,
        published: &published,
        declared: &declared,
        app_version: "0.2.0",
    };

    let (first, second) = block_on(futures::future::join(
        reads.read(SERVER, &deps),
        reads.read(SERVER, &deps),
    ));

    assert_eq!(first, second);
    assert_eq!(
        first.map(|state| state.installed),
        Ok(Some("0.3.0".to_owned()))
    );
    assert_eq!(*snapshots.lock().unwrap_or_else(|e| e.into_inner()), 1);

    assert!(block_on(reads.read(SERVER, &deps)).is_ok());
    assert_eq!(*snapshots.lock().unwrap_or_else(|e| e.into_inner()), 2);
}
