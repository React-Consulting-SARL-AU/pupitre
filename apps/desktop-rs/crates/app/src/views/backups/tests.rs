use std::cell::RefCell;
use std::rc::Rc;

use agent_client::{CallError, Refusal};
use contract::Event;
use contract::schema::{BackupRunResult, BackupStatusResult};
use gpui::{AppContext, Entity, TestAppContext};
use serde_json::{Map, Value, json};

use super::platform::DemoPlatform;
use super::store::{BackupsPage, Listed, Platform, Run};
use crate::i18n::Locale;
use crate::runtime::Runtime;
use crate::stores::load::Load;
use crate::testing;

#[derive(Default)]
struct Console {
    declared: RefCell<Vec<String>>,
    forgotten: RefCell<Vec<String>>,
}

impl Platform for Console {
    fn backups(&self, server: &str) -> Result<Vec<Listed>, CallError> {
        DemoPlatform::new().backups(server)
    }

    fn declared(&self, _: &str, run: &BackupRunResult, _: Option<&str>) {
        self.declared.borrow_mut().push(run.id.clone());
    }

    fn forgotten(&self, _: &str, id: &str) {
        self.forgotten.borrow_mut().push(id.to_owned());
    }
}

fn page(cx: &mut TestAppContext) -> (Entity<BackupsPage>, Rc<Console>) {
    cx.update(|cx| testing::app(Locale::En, cx));

    let console = Rc::new(Console::default());
    let platform: Rc<dyn Platform> = console.clone();
    let page = cx.new(|cx| {
        BackupsPage::new(
            Runtime::client(cx),
            Some(platform),
            "demo-atelier".to_owned(),
            cx,
        )
    });

    cx.run_until_parked();

    (page, console)
}

fn step(step: &str, status: &str, message: Option<&str>) -> Event {
    let mut fields = Map::new();

    fields.insert("module".to_owned(), json!("core.backup"));
    fields.insert("step".to_owned(), json!(step));
    fields.insert("status".to_owned(), json!(status));

    if let Some(message) = message {
        fields.insert("message".to_owned(), Value::from(message));
    }

    Event {
        id: 1,
        event: "step".to_owned(),
        fields,
    }
}

fn configured() -> BackupStatusResult {
    serde_json::from_value(json!({
        "configured": true,
        "interval_hours": 24,
        "keep": 14,
        "running": false,
        "next_run_at": "2026-11-28T03:00:00Z",
        "last": { "at": "2026-11-27T03:00:12Z", "ok": true, "bytes": 412_318_720, "warnings": ["db:mysql:shop: mysqldump exited 2"] },
    }))
    .unwrap_or_else(|error| panic!("{error}"))
}

#[gpui::test]
fn the_page_reads_the_agents_state_and_the_consoles_list(cx: &mut TestAppContext) {
    let (page, _) = page(cx);

    page.read_with(cx, |page, _| {
        assert!(matches!(page.status, Load::Refused(_)));
        assert_eq!(
            page.list.as_ref().and_then(Load::ready).map(Vec::len),
            Some(3)
        );
        assert!(!page.configured());
    });
}

#[gpui::test]
fn a_refused_run_is_said_and_closes_on_dismiss(cx: &mut TestAppContext) {
    let (page, console) = page(cx);

    page.update(cx, |page, cx| page.run_now(Some("Before".to_owned()), cx));

    page.read_with(cx, |page, _| assert!(page.running()));

    cx.run_until_parked();

    page.update(cx, |page, cx| {
        assert!(matches!(
            page.run,
            Run::Failed(CallError::Refused(Refusal::UnknownServer))
        ));
        page.dismiss_run(cx);
        assert!(matches!(page.run, Run::Idle));
    });
    assert!(console.declared.borrow().is_empty());
}

#[gpui::test]
fn a_refused_deletion_stays_in_the_console_and_is_said(cx: &mut TestAppContext) {
    let (page, console) = page(cx);

    page.update(cx, |page, cx| {
        page.remove("20261126T030009Z-0c77e1".to_owned(), cx);
        assert!(page.removing("20261126T030009Z-0c77e1"));
        assert!(page.busy());
    });
    cx.run_until_parked();

    page.read_with(cx, |page, _| {
        assert!(page.problem.is_some());
        assert!(!page.busy());
    });
    assert!(console.forgotten.borrow().is_empty());
}

#[gpui::test]
fn a_step_closes_its_own_start(cx: &mut TestAppContext) {
    let (page, _) = page(cx);

    page.update(cx, |page, cx| {
        page.note(&step("setup", "start", None), cx);
        page.note(&step("db:postgres:flyleaf", "start", None), cx);
        page.note(&step("setup", "ok", None), cx);
        page.note(
            &step(
                "db:postgres:flyleaf",
                "fail",
                Some("pg_dump: connection refused"),
            ),
            cx,
        );
        page.note(&step("manifest", "ok", None), cx);

        let shown: Vec<(&str, &str)> = page
            .steps
            .iter()
            .map(|step| (step.step.as_str(), step.status.as_str()))
            .collect();

        assert_eq!(
            shown,
            [
                ("setup", "ok"),
                ("db:postgres:flyleaf", "fail"),
                ("manifest", "ok")
            ]
        );
        assert_eq!(
            page.steps[1].message.as_deref(),
            Some("pg_dump: connection refused")
        );
    });
}

#[gpui::test]
fn the_page_draws_its_run_and_list_and_asks_a_name(cx: &mut TestAppContext) {
    let (page, _) = page(cx);

    page.update(cx, |page, cx| {
        page.status = Load::Ready(configured());
        page.note(&step("setup", "start", None), cx);
        page.run_now(None, cx);
        page.ask_name(true, cx);
    });

    let (_, window) =
        cx.add_window_view(|window, cx| gpui_base::Root::new(page.clone(), window, cx));

    window.run_until_parked();

    page.read_with(window, |page, _| {
        assert!(matches!(page.run, Run::Failed(_)));
        assert!(page.naming);
    });
}

#[gpui::test]
fn a_configured_server_is_followed_while_the_page_is_open(cx: &mut TestAppContext) {
    let (page, _) = page(cx);

    page.update(cx, |page, cx| {
        page.status = Load::Ready(configured());
        page.refresh(cx);
    });
    cx.run_until_parked();

    page.read_with(cx, |page, _| {
        assert!(page.configured(), "a missed beat keeps what was read");
    });
}

#[test]
fn the_demo_console_follows_runs_and_deletions() {
    let console = DemoPlatform::new();
    let run: BackupRunResult = serde_json::from_value(json!({
        "id": "20261127T120000Z-de30a1",
        "key": "pupitre/demo-atelier/backup",
        "bytes": 1024,
        "declared": true,
        "parts": [{ "kind": "home", "key": "home.pupitre", "bytes": 1, "sha256": "0", "paths": [] }],
        "warnings": [],
    }))
    .unwrap_or_else(|error| panic!("{error}"));

    console.declared("demo-labo", &run, Some("First"));

    let listed = console.backups("demo-labo").unwrap_or_default();

    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name.as_deref(), Some("First"));
    assert!(listed[0].counts.home);

    console.forgotten("demo-labo", "20261127T120000Z-de30a1");

    assert!(console.backups("demo-labo").unwrap_or_default().is_empty());
}

/// The atelier's page with a run done and its steps, in both themes, then the name asked before a run.
#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_backups() {
    let mut cx = gpui::HeadlessAppContext::with_platform(
        std::sync::Arc::new(gpui_apple::AppleTextSystem::new()),
        std::sync::Arc::new(ui::Assets),
        gpui_platform::current_headless_renderer,
    );
    let window = crate::screenshots::shell_on(
        &mut cx,
        Locale::En,
        crate::stores::navigation::View::Backups,
    );

    crate::screenshots::capture(&mut cx, window, "backups-reading");

    let page = cx.update(|cx| super::page(cx).unwrap_or_else(|| panic!("no page")));
    let run: BackupRunResult = serde_json::from_value(json!({
        "id": "20261127T120000Z-de30a1",
        "key": "pupitre/demo-atelier/backup",
        "bytes": 412_318_720,
        "declared": false,
        "parts": [],
        "warnings": [],
    }))
    .unwrap_or_else(|error| panic!("{error}"));

    cx.update(|cx| {
        page.update(cx, |page, cx| {
            page.status = Load::Ready(configured());
            page.run = Run::Done(run);
            page.note(&step("setup", "ok", None), cx);
            page.note(&step("home", "ok", None), cx);
            page.note(&step("db:postgres:flyleaf", "ok", None), cx);
            page.note(
                &step("db:mysql:shop", "fail", Some("mysqldump exited 2")),
                cx,
            );
            page.note(&step("project:intranet", "start", None), cx);
        });
    });

    crate::screenshots::both_themes(&mut cx, window, "backups-overview");

    cx.update(|cx| page.update(cx, |page, cx| page.ask_name(true, cx)));
    crate::screenshots::capture(&mut cx, window, "backups-name");
}
