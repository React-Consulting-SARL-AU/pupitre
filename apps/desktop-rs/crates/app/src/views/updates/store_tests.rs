use std::cell::RefCell;

use agent_client::agent_binary::CarriedAgent;
use contract::schema::{AgentUpgradeResult, ConfigRevision};
use gpui::TestAppContext;
use platform::{AgentOffer, OfferSource};
use serde_json::json;

use super::*;
use crate::i18n::Locale;
use crate::testing;

fn state(order: VersionOrder, config: Option<ConfigState>) -> AgentUpdateState {
    AgentUpdateState {
        installed: Some("2.6.0".to_owned()),
        config: config.map(|state| ConfigRevision {
            revision: 9,
            expected: 10,
            state,
        }),
        offer: Some(AgentOffer {
            agent: CarriedAgent {
                version: "2.7.0".to_owned(),
                arch: "amd64".to_owned(),
                notes: vec!["Port spans".to_owned()],
                signed: true,
            },
            source: OfferSource::App,
        }),
        order,
        platform: true,
        verdict: Compatibility::Ok,
        floor: None,
    }
}

fn migration(state: ConfigState) -> AgentMigrateResult {
    serde_json::from_value(json!({
        "revision": 10, "expected": 10, "state": state, "applied": [], "pending": []
    }))
    .unwrap_or_else(|error| panic!("{error}"))
}

/// Answers as told and writes down every call, in order.
struct FakeRun {
    calls: Rc<RefCell<Vec<String>>>,
    owed: bool,
}

impl UpdateRun for FakeRun {
    fn read(&self, _: String) -> LocalBoxFuture<'static, Result<AgentUpdateState, UpdateError>> {
        self.calls.borrow_mut().push("read".to_owned());
        async { Ok(state(VersionOrder::Ahead, Some(ConfigState::Current))) }.boxed_local()
    }

    fn upgrade(
        &self,
        _: String,
        events: UnboundedSender<Event>,
    ) -> LocalBoxFuture<'static, Result<AgentUpgradeOutcome, UpdateError>> {
        let owed = self.owed;

        self.calls.borrow_mut().push("agent.upgrade".to_owned());
        let _ = events.unbounded_send(Event {
            id: 1,
            event: "log".to_owned(),
            fields: serde_json::from_value(json!({ "line": "swapping the binary" }))
                .unwrap_or_default(),
        });

        async move {
            Ok(AgentUpgradeOutcome {
                upgrade: AgentUpgradeResult {
                    previous_version: "2.6.0".to_owned(),
                    version: "2.7.0".to_owned(),
                    restarting: true,
                },
                migration: Some(migration(if owed {
                    ConfigState::Failed
                } else {
                    ConfigState::Current
                })),
            })
        }
        .boxed_local()
    }

    fn migrate(
        &self,
        _: String,
    ) -> LocalBoxFuture<'static, Result<Option<AgentMigrateResult>, UpdateError>> {
        self.calls.borrow_mut().push("agent.migrate".to_owned());
        async { Ok(Some(migration(ConfigState::Current))) }.boxed_local()
    }

    fn modules(
        &self,
        _: String,
        modules: Vec<String>,
        _: Vec<String>,
        _: UnboundedSender<Event>,
    ) -> LocalBoxFuture<'static, Result<InstallResult, UpdateError>> {
        self.calls
            .borrow_mut()
            .push(format!("upgrade {}", modules.join(",")));
        async {
            Ok(InstallResult {
                failed: Vec::new(),
                warned: Vec::new(),
                report_path: "/var/lib/pupitre/reports/upgrade.json".to_owned(),
            })
        }
        .boxed_local()
    }
}

fn with_claude(cx: &mut App) {
    let mut recording =
        crate::demo::recording("demo-atelier").unwrap_or_else(|| panic!("no recording"));
    let service = serde_json::from_value(
        json!({ "id": "ai.claude", "name": "Claude Code", "state": "running" }),
    )
    .unwrap_or_else(|error| panic!("{error}"));

    recording.snapshot.services.push(service);
    Snapshot::get(cx).update(cx, |snapshot, cx| {
        snapshot.show("demo-atelier", recording.snapshot, cx);
    });
}

fn update_on(
    owed: bool,
    cx: &mut TestAppContext,
) -> (Entity<AgentUpdate>, Rc<RefCell<Vec<String>>>) {
    let calls: Rc<RefCell<Vec<String>>> = Rc::default();
    let run = FakeRun {
        calls: calls.clone(),
        owed,
    };
    let update = cx.update(|cx| {
        testing::app(Locale::En, cx);
        with_claude(cx);
        AgentUpdate::with(Rc::new(run), cx)
    });

    testing::settle(&cx.executor());
    (update, calls)
}

#[gpui::test]
fn the_ai_modules_are_upgraded_only_after_the_agent_and_its_migration(cx: &mut TestAppContext) {
    let (update, calls) = update_on(false, cx);

    update.update(cx, |update, cx| update.upgrade_agent(cx));
    testing::settle(&cx.executor());

    assert_eq!(
        calls.borrow().as_slice(),
        ["read", "agent.upgrade", "read", "upgrade ai.claude"]
    );
    update.read_with(cx, |update, _| {
        assert_eq!(update.journal, ["swapping the binary"]);
        assert!(matches!(update.modules, Phase::Done(_)));
        assert!(matches!(update.migration, Phase::Done(Some(_))));
    });
}

#[gpui::test]
fn a_configuration_still_owed_holds_the_modules_back(cx: &mut TestAppContext) {
    let (update, calls) = update_on(true, cx);

    update.update(cx, |update, cx| update.upgrade_agent(cx));
    testing::settle(&cx.executor());

    assert!(
        !calls
            .borrow()
            .iter()
            .any(|call| call.starts_with("upgrade "))
    );
    update.read_with(cx, |update, _| {
        assert!(matches!(update.modules, Phase::Idle))
    });
}

#[test]
fn the_banner_speaks_for_a_debt_an_old_agent_or_a_version_apart() {
    let ahead = state(VersionOrder::Ahead, Some(ConfigState::Current));

    assert!(announces(&ahead, None));
    assert!(!announces(&ahead, Some("2.7.0")));
    assert!(announces(
        &state(VersionOrder::Same, Some(ConfigState::Pending)),
        None
    ));
    assert!(announces(&state(VersionOrder::Behind, None), None));
    assert!(!announces(&state(VersionOrder::Same, None), None));
    assert_eq!(
        ai_modules(&["ai.codex".to_owned(), "db.postgres".to_owned()]),
        ["ai.codex"]
    );
}
