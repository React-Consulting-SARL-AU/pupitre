use std::sync::Arc;

use contract::Event;
use contract::schema::{BackupRestoreDataResult, BackupStatusResult};
use data::backup::{BackupConnectionView, HeldBackup};
use gpui::{AppContext, Entity, HeadlessAppContext};
use serde_json::{Map, Value, json};

use super::connect::storage_of;
use super::console::{Console, DemoConsole};
use super::restore::Phase;
use super::store::{BackupsPage, Revert, Tab};
use crate::i18n::Locale;
use crate::screenshots::{both_themes, open};
use crate::stores::load::Load;
use crate::testing;
use crate::views::catalog::manifest::CatalogView;
use crate::views::catalog::selection::defaults_of;
use crate::views::catalog::store::Adopted;
use crate::views::config::draft::DraftState;

const MANIFEST: &str = include_str!("../../../demo/backups/manifest.json");

fn headless() -> HeadlessAppContext {
    HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(ui::Assets),
        gpui_platform::current_headless_renderer,
    )
}

fn status(configured: bool) -> BackupStatusResult {
    serde_json::from_value(json!({
        "configured": configured,
        "interval_hours": 24,
        "keep": 14,
        "running": false,
        "next_run_at": "2026-11-28T03:00:00Z",
        "last": { "at": "2026-11-27T03:00:12Z", "ok": true, "bytes": 412_318_720, "warnings": [] },
    }))
    .unwrap_or_else(|error| panic!("{error}"))
}

/// The page as the demo would leave it once read: the agent's answers laid in by hand, no agent running.
fn page(
    cx: &mut HeadlessAppContext,
    server: &'static str,
    configured: bool,
) -> (gpui::AnyWindowHandle, Entity<BackupsPage>) {
    cx.update(|cx| {
        testing::app(Locale::En, cx);
        testing::show_recording("demo-atelier", cx);
    });

    let held = std::rc::Rc::new(std::cell::RefCell::new(None));
    let kept = held.clone();
    let window = open(cx, 1280., 1100., move |_, cx| {
        let console: Arc<dyn Console> = Arc::new(DemoConsole::new());
        let page = cx.new(|cx| {
            BackupsPage::new(
                crate::runtime::Runtime::client(cx),
                Some(console),
                server.to_owned(),
                cx,
            )
        });

        kept.replace(Some(page.clone()));
        page
    });

    cx.run_until_parked();

    let page = held
        .borrow()
        .clone()
        .unwrap_or_else(|| panic!("the page was built"));

    cx.update(|cx| {
        let manifest: Value = serde_json::from_str(MANIFEST).unwrap_or(Value::Null);
        let view = CatalogView::read(json!({ "modules": [manifest], "presets": [] }))
            .unwrap_or_else(|error| panic!("{error}"));
        let mut values: Map<String, Value> = defaults_of(&view.modules[0]);

        if configured {
            values.insert("bucket".to_owned(), json!("atelier-backups"));
            values.insert(
                "endpoint".to_owned(),
                json!("https://0f1e2d3c4b5a69788796a5b4c3d2e1f0.r2.cloudflarestorage.com"),
            );
            values.insert("access_key_id".to_owned(), json!("4c1e9a0b7d2f6e3a8b5c"));
            values.insert(
                "recipient".to_owned(),
                json!("5w2ABKEabOP7zH6HmX2sRXhTD9g8+6U2D1+R9EyVJhM="),
            );
        }

        let draft = page.read(cx).draft.clone();

        draft.update(cx, |draft, cx| {
            draft.state = DraftState::Ready;
            draft.answers().clone().update(cx, |answers, cx| {
                answers.adopt_module(
                    server,
                    view,
                    "core.backup",
                    Adopted {
                        values,
                        held: Vec::new(),
                        owed: false,
                    },
                    cx,
                );
            });
            cx.notify();
        });
        page.update(cx, |page, cx| {
            page.status = Load::Ready(status(configured));
            page.contents = Load::Ready(
                serde_json::from_value(json!({
                    "projects": [
                        { "name": "flyleaf-api", "repo": true, "included": true },
                        { "name": "billing-worker", "repo": false, "included": true },
                    ],
                    "databases": [
                        { "engine": "postgres", "name": "flyleaf", "item": "postgres:flyleaf", "included": true },
                    ],
                    "unreadable": [],
                }))
                .unwrap_or_else(|error| panic!("{error}")),
            );
            cx.notify();
        });
    });

    (window, page)
}

fn hold_connection(cx: &mut HeadlessAppContext, page: &Entity<BackupsPage>) {
    cx.update(|cx| {
        let connection = page.read(cx).connection.clone();
        let mut storage = storage_of(None);

        storage.bucket = "atelier-backups".to_owned();
        storage.endpoint =
            "https://0f1e2d3c4b5a69788796a5b4c3d2e1f0.r2.cloudflarestorage.com".to_owned();
        storage.access_key_id = "4c1e9a0b7d2f6e3a8b5c".to_owned();

        let held = HeldBackup {
            view: BackupConnectionView {
                storage,
                recipient: "5w2ABKEabOP7zH6HmX2sRXhTD9g8+6U2D1+R9EyVJhM=".to_owned(),
                kdf_salt: "AAECAwQFBgcICQoLDA0ODw==".to_owned(),
            },
            secret: "demo-secret".to_owned(),
        };

        connection.update(cx, |connection, cx| {
            let _ = connection.reach().keeper.keep(&held.view, &held.secret);
            connection.read(cx);
        });
    });
    cx.run_until_parked();
}

fn step(module: &str, step: &str, status: &str) -> Event {
    let mut fields = Map::new();

    fields.insert("module".to_owned(), json!(module));
    fields.insert("step".to_owned(), json!(step));
    fields.insert("status".to_owned(), json!(status));
    fields.insert("ms".to_owned(), json!(840));

    Event {
        id: 1,
        event: "step".to_owned(),
        fields,
    }
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_backups_setup() {
    let mut cx = headless();
    let (window, _) = page(&mut cx, "demo-labo", false);

    both_themes(&mut cx, window, "backups-setup");
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_backups_tabs() {
    let mut cx = headless();
    let (window, page) = page(&mut cx, "demo-atelier", true);

    hold_connection(&mut cx, &page);
    both_themes(&mut cx, window, "backups-overview");

    for (tab, name) in [
        (Tab::Frequency, "backups-frequency"),
        (Tab::Content, "backups-content"),
        (Tab::Destination, "backups-destination"),
    ] {
        cx.update(|cx| page.update(cx, |page, cx| page.show(tab, cx)));
        both_themes(&mut cx, window, name);
    }
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_backups_revert() {
    let mut cx = headless();
    let (window, page) = page(&mut cx, "demo-atelier", true);

    hold_connection(&mut cx, &page);
    cx.update(|cx| {
        page.update(cx, |page, cx| {
            let backup = page.listed().get(1).cloned();

            page.ask_revert(backup, cx);
        });
    });
    both_themes(&mut cx, window, "backups-revert-ask");

    cx.update(|cx| {
        page.update(cx, |page, cx| {
            let backup = page.listed()[1].declaration.id.clone();

            page.asking = None;
            page.revert = Revert::Running {
                backup,
                phase: Phase::Data,
            };
            page.note(&step("core.backup", "home", "start"), cx);
            page.note(&step("core.backup", "home", "ok"), cx);
            page.note(&step("core.backup", "db-postgres-flyleaf", "start"), cx);
        });
    });
    both_themes(&mut cx, window, "backups-revert-running");

    cx.update(|cx| {
        page.update(cx, |page, cx| {
            let backup = page.listed()[1].declaration.id.clone();

            page.revert = Revert::Done {
                backup,
                result: BackupRestoreDataResult {
                    restored: vec![
                        "home.pupitre".to_owned(),
                        "db-postgres-flyleaf.pupitre".to_owned(),
                    ],
                    failed: Vec::new(),
                    started: vec!["flyleaf-api".to_owned(), "intranet".to_owned()],
                    warnings: vec![
                        "project:billing-worker: excluded from the backup, cloned".to_owned(),
                    ],
                },
            };
            cx.notify();
        });
    });
    both_themes(&mut cx, window, "backups-revert-done");
}
