use agent_client::{ChannelState, Purpose, Refusal};
use contract::AgentError;
use gpui::TestAppContext;
use serde_json::json;

use super::*;
use crate::i18n::Locale;
use crate::testing;
use crate::views::catalog::fixtures::{catalog, strings};

const SERVER: &str = "demo-atelier";

fn step(module: &str, step: &str, status: &str, ms: u64) -> Event {
    let mut fields = Map::new();

    fields.insert("module".to_owned(), json!(module));
    fields.insert("step".to_owned(), json!(step));
    fields.insert("status".to_owned(), json!(status));
    fields.insert("ms".to_owned(), json!(ms));

    Event {
        id: 2,
        event: "step".to_owned(),
        fields,
    }
}

fn with(mut event: Event, key: &str, value: &str) -> Event {
    event.fields.insert(key.to_owned(), json!(value));
    event
}

fn store(cx: &mut TestAppContext) -> Entity<Install> {
    cx.update(|cx| {
        testing::app(Locale::Fr, cx);

        let catalog_store = Catalog::get(cx);

        catalog_store.update(cx, |store, cx| {
            store.show(SERVER, catalog(), Vec::new(), None, cx);
        });
        Install::get(cx)
    })
}

fn result(failed: &[&str], warned: &[&str]) -> InstallResult {
    InstallResult {
        failed: strings(failed),
        warned: strings(warned),
        report_path: "/var/lib/pupitre/report.json".to_owned(),
    }
}

fn agent_error(code: &str, remedy: Option<Value>) -> CallError {
    let mut error = AgentError::new(code, "refused by the agent").with_fix("do this");

    error.remedy = remedy;
    CallError::Agent(Box::new(error))
}

#[gpui::test]
fn each_module_gets_its_steps_and_durations(cx: &mut TestAppContext) {
    let install = store(cx);
    let modules = strings(&["core.system", "runtime.node"]);

    install.update(cx, |install, cx| {
        install.begin(&modules, false);
        install.note(&step("core.system", "create-user", "start", 0), cx);
        install.note(&step("core.system", "create-user", "ok", 1200), cx);
        install.note(&step("runtime.node", "install-mise", "start", 0), cx);
    });

    install.read_with(cx, |install, _| {
        assert_eq!(install.modules[0].status, ModuleStatus::Ok);
        assert_eq!(install.modules[0].ms, 1200);
        assert_eq!(install.modules[1].status, ModuleStatus::Running);
        assert_eq!(install.counts(), (1, 2));
        assert!(install.touched());
        assert_eq!(install.log, vec!["core.system · create-user · ok · 1,2 s"]);
    });

    install.update(cx, |install, cx| {
        let ending = Ending {
            answer: Ok(result(&[], &[])),
            vault_held: false,
        };

        install.finish(SERVER, &modules, ending, cx);
    });

    install.read_with(cx, |install, _| {
        assert!(matches!(install.state, InstallState::Done { .. }));
        assert_eq!(
            install.modules[1].status,
            ModuleStatus::Ok,
            "no module left running"
        );
        assert!(install.failed().is_empty());
    });
}

#[gpui::test]
fn nothing_counts_until_a_module_starts(cx: &mut TestAppContext) {
    let install = store(cx);

    install.update(cx, |install, _| {
        install.begin(&strings(&["core.system"]), false)
    });
    install.read_with(cx, |install, _| {
        assert!(!install.touched());
        assert!(install.working());
    });
}

#[gpui::test]
fn a_failure_stays_on_its_module_with_the_replay_command(cx: &mut TestAppContext) {
    let install = store(cx);
    let modules = strings(&["db.mysql", "runtime.node"]);
    let replay = "sudo pupitred install db.mysql";

    install.update(cx, |install, cx| {
        install.begin(&modules, false);
        install.note(
            &with(
                with(
                    step("db.mysql", "install-engine", "fail", 3000),
                    "replay",
                    replay,
                ),
                "message",
                "E: Unable to locate package mysql-server",
            ),
            cx,
        );
        install.note(&step("runtime.node", "install-mise", "ok", 800), cx);
        install.finish(
            SERVER,
            &modules,
            Ending {
                answer: Ok(result(&["db.mysql"], &[])),
                vault_held: false,
            },
            cx,
        );
    });

    install.read_with(cx, |install, _| {
        assert_eq!(install.failed(), strings(&["db.mysql"]));
        assert_eq!(install.modules[0].steps[0].replay.as_deref(), Some(replay));
        assert_eq!(install.modules[1].status, ModuleStatus::Ok);
    });
}

#[gpui::test]
fn a_replay_keeps_the_other_failures_and_merges_its_verdict(cx: &mut TestAppContext) {
    let install = store(cx);
    let modules = strings(&["db.mysql", "db.postgres"]);

    install.update(cx, |install, cx| {
        install.start(SERVER, modules.clone(), Map::new(), Vec::new(), cx);
        install.finish(
            SERVER,
            &modules,
            Ending {
                answer: Ok(result(&["db.mysql", "db.postgres"], &[])),
                vault_held: false,
            },
            cx,
        );

        let replayed = strings(&["db.mysql"]);

        install.begin(&replayed, true);
        install.finish(
            SERVER,
            &replayed,
            Ending {
                answer: Ok(result(&[], &["db.mysql"])),
                vault_held: false,
            },
            cx,
        );
    });

    install.read_with(cx, |install, _| {
        assert_eq!(install.failed(), strings(&["db.postgres"]));
        assert_eq!(install.warned(), strings(&["db.mysql"]));
    });
}

#[gpui::test]
fn a_module_outside_the_selection_is_not_replayed(cx: &mut TestAppContext) {
    let install = store(cx);

    install.update(cx, |install, cx| {
        install.start(SERVER, strings(&["db.mysql"]), Map::new(), Vec::new(), cx);
        install.replay(SERVER, "db.postgres", None, cx);
    });

    install.read_with(cx, |install, _| {
        assert_eq!(install.modules.len(), 1);
        assert_eq!(install.modules[0].id, "db.mysql");
    });
}

#[gpui::test]
fn a_retyped_configuration_is_kept_for_the_next_replay(cx: &mut TestAppContext) {
    let install = store(cx);
    let first = json!({ "db.mysql": { "engine": "mysql" } });
    let retyped = json!({ "db.mysql": { "engine": "mariadb" } });

    install.update(cx, |install, cx| {
        install.start(
            SERVER,
            strings(&["db.mysql"]),
            first.as_object().cloned().unwrap_or_default(),
            strings(&["db.mysql"]),
            cx,
        );
        install.replay(SERVER, "db.mysql", retyped.as_object().cloned(), cx);
    });

    install.read_with(cx, |install, _| {
        assert_eq!(
            install.requested.config["db.mysql"]["engine"],
            json!("mariadb")
        );
        assert_eq!(install.requested.defer, strings(&["db.mysql"]));
    });
}

#[gpui::test]
fn a_refusal_that_emptied_the_vault_clears_the_marks_and_says_so(cx: &mut TestAppContext) {
    let install = store(cx);
    let modules = strings(&["db.postgres"]);

    cx.update(|cx| {
        Catalog::get(cx).update(cx, |catalog, cx| catalog.toggle("db.postgres", cx));
    });

    install.update(cx, |install, cx| {
        install.begin(&modules, false);
        install.finish(
            SERVER,
            &modules,
            Ending {
                answer: Err(agent_error("invalid_config", None)),
                vault_held: false,
            },
            cx,
        );
    });

    install.read_with(cx, |install, _| assert!(install.secrets_dropped));
    cx.update(|cx| assert!(!Catalog::get(cx).read(cx).typed_secrets()));
}

#[gpui::test]
fn the_marks_stay_when_the_vault_still_holds_the_secrets(cx: &mut TestAppContext) {
    let install = store(cx);
    let modules = strings(&["db.postgres"]);

    cx.update(|cx| {
        Catalog::get(cx).update(cx, |catalog, cx| catalog.toggle("db.postgres", cx));
    });

    install.update(cx, |install, cx| {
        install.begin(&modules, false);
        install.finish(
            SERVER,
            &modules,
            Ending {
                answer: Err(CallError::Refused(Refusal::Dropped {
                    detail: String::new(),
                })),
                vault_held: true,
            },
            cx,
        );
    });

    install.read_with(cx, |install, _| assert!(!install.secrets_dropped));
    cx.update(|cx| assert!(Catalog::get(cx).read(cx).typed_secrets()));
}

#[gpui::test]
fn a_refusal_keeps_the_agent_words_and_lands_on_the_fields(cx: &mut TestAppContext) {
    let install = store(cx);
    let modules = strings(&["core.system"]);
    let remedy = json!({
        "code": "invalid_fields",
        "problems": [{ "module": "core.system", "field": "git_email", "code": "format",
                       "expected": "email", "message": "not an address" }]
    });

    install.update(cx, |install, cx| {
        install.begin(&modules, false);
        install.finish(
            SERVER,
            &modules,
            Ending {
                answer: Err(agent_error("invalid_config", Some(remedy))),
                vault_held: false,
            },
            cx,
        );
    });

    install.read_with(cx, |install, _| match &install.state {
        InstallState::Failed {
            error: CallError::Agent(error),
            ..
        } => {
            assert_eq!(error.message, "refused by the agent");
            assert_eq!(error.fix.as_deref(), Some("do this"));
        }
        _ => panic!("the refusal is kept as the agent wrote it"),
    });
    cx.update(|cx| {
        let refused = Catalog::get(cx).read(cx).refused().to_vec();

        assert_eq!(refused.len(), 1);
        assert_eq!(refused[0].message.as_deref(), Some("not an address"));
    });
}

fn report(finished: bool) -> ReportResult {
    serde_json::from_value(json!({
        "agent_version": "2.7.0",
        "started_at": "2026-11-27T10:00:00Z",
        "finished_at": if finished { "2026-11-27T10:03:00Z" } else { "" },
        "failed": [],
        "warned": [],
        "report_path": "/var/lib/pupitre/report.json",
        "modules": [{
            "id": "core.system", "status": "ok",
            "steps": [{ "step": "create-user", "status": "ok", "ms": 900 },
                      { "step": "set-timezone", "status": if finished { "ok" } else { "start" }, "ms": 0 }]
        }]
    }))
    .unwrap_or_else(|error| panic!("{error}"))
}

#[gpui::test]
fn a_report_still_being_written_reads_as_running_then_done(cx: &mut TestAppContext) {
    let install = store(cx);

    install.update(cx, |install, _| {
        assert!(!install.read_report(SERVER, Ok(report(false))));
        assert!(install.working());
        assert_eq!(install.modules[0].status, ModuleStatus::Running);

        assert!(install.read_report(SERVER, Ok(report(true))));
        assert!(matches!(install.state, InstallState::Done { .. }));
        assert_eq!(install.modules[0].status, ModuleStatus::Ok);
    });
}

#[gpui::test]
fn a_report_that_cannot_be_read_stops_the_reading(cx: &mut TestAppContext) {
    let install = store(cx);

    install.update(cx, |install, cx| {
        install.poll_every(Duration::from_millis(1));
        install.follow(SERVER, cx);
    });
    cx.run_until_parked();

    install.read_with(cx, |install, _| {
        assert!(matches!(install.state, InstallState::Failed { .. }));
    });
}

fn cut_then_back(server: &str, cx: &mut TestAppContext) {
    let channels = cx.update(|cx| Channels::get(cx));

    channels.update(cx, |channels, cx| {
        channels.note(server, Purpose::Privileged, ChannelState::Open, cx);
        channels.note(server, Purpose::Privileged, ChannelState::Lost, cx);
        channels.note(server, Purpose::Privileged, ChannelState::Open, cx);
    });
}

fn dropped(install: &mut Install, server: &str) {
    install.state = InstallState::Failed {
        server: server.to_owned(),
        error: Refusal::Dropped {
            detail: String::new(),
        }
        .into(),
    };
}

#[gpui::test]
fn a_link_that_returns_after_a_cut_run_reads_its_report_back(cx: &mut TestAppContext) {
    let install = store(cx);

    install.update(cx, |install, cx| {
        install.begin(&strings(&["core.system"]), false);
        install.note(&step("core.system", "install-packages", "start", 0), cx);
        dropped(install, SERVER);
    });

    let before = install.read_with(cx, |install, _| install.turn);

    cut_then_back("demo-labo", cx);
    assert_eq!(install.read_with(cx, |install, _| install.turn), before);

    cut_then_back(SERVER, cx);
    assert_eq!(install.read_with(cx, |install, _| install.turn), before + 1);
}

#[gpui::test]
fn a_link_that_returns_before_anything_ran_starts_nothing(cx: &mut TestAppContext) {
    let install = store(cx);

    install.update(cx, |install, _| {
        install.begin(&strings(&["core.system"]), false);
        dropped(install, SERVER);
    });

    let before = install.read_with(cx, |install, _| install.turn);

    cut_then_back(SERVER, cx);

    assert_eq!(install.read_with(cx, |install, _| install.turn), before);
}

#[gpui::test]
fn a_reset_forgets_the_run(cx: &mut TestAppContext) {
    let install = store(cx);

    install.update(cx, |install, cx| {
        install.begin(&strings(&["core.system"]), false);
        install.reset(cx);
    });

    install.read_with(cx, |install, _| {
        assert!(matches!(install.state, InstallState::Idle));
        assert!(install.modules.is_empty());
    });
}

#[gpui::test]
fn no_secret_reaches_the_state_or_the_journal(cx: &mut TestAppContext) {
    let install = store(cx);

    cx.update(|cx| {
        Catalog::get(cx).update(cx, |catalog, cx| {
            catalog.toggle("ai.hermes", cx);
            catalog.set_secret("ai.hermes", "providers.0", "sk-secret-typed", cx);
        });
    });

    install.update(cx, |install, cx| {
        install.start_chosen(SERVER, cx);
    });
    cx.run_until_parked();

    install.read_with(cx, |install, _| {
        let dumped = format!(
            "{:?} {:?} {:?}",
            install.log, install.modules, install.requested
        );

        assert!(!dumped.contains("sk-secret-typed"));
        assert!(install.requested.modules.contains(&"ai.hermes".to_owned()));
        assert!(matches!(install.state, InstallState::Failed { .. }));
    });
}
