//! The Backups page's own logic on the demo's console and bucket, with no server answering: a GPUI test runs no
//! agent thread, so everything the agent would say is a refusal here and the page's handling of it is checked.

use std::sync::Arc;

use contract::schema::BackupStatusResult;
use data::backup::{BackupConnectionInput, BackupConnectionView, HeldBackup};
use gpui::{AppContext, Entity, TestAppContext};
use platform::ProbeRefusal;
use serde_json::json;

use crate::i18n::Locale;
use crate::stores::load::Load;
use crate::testing;
use crate::views::backups::connect::storage_of;
use crate::views::backups::connection::Identity;
use crate::views::backups::console::{Console, DEMO_PASSPHRASE, DemoConsole};
use crate::views::backups::problem::Problem;
use crate::views::backups::restore::{self, Phase};
use crate::views::backups::store::{BackupsPage, Revert, Tab};

fn page_on(server: &str, cx: &mut TestAppContext) -> Entity<BackupsPage> {
    cx.update(|cx| testing::app(Locale::En, cx));

    let console: Arc<dyn Console> = Arc::new(DemoConsole::new());
    let server = server.to_owned();
    let page = cx.new(|cx| {
        BackupsPage::new(
            crate::runtime::Runtime::client(cx),
            Some(console),
            server,
            cx,
        )
    });

    testing::settle(&cx.executor());
    page
}

fn atelier_view() -> BackupConnectionView {
    let first = DemoConsole::new()
        .backups(None)
        .unwrap_or_default()
        .remove(0);
    let location = &first.declaration.location;
    let mut storage = storage_of(None);

    storage.endpoint = location.endpoint.clone();
    storage.bucket = location.bucket.clone();
    storage.access_key_id = "4c1e9a0b7d2f6e3a8b5c".to_owned();

    BackupConnectionView {
        storage,
        recipient: first.declaration.recipient.clone(),
        kdf_salt: first.declaration.kdf_salt.clone(),
    }
}

/// The atelier's bucket, as this computer would hold it after a setup.
fn hold_atelier(page: &Entity<BackupsPage>, cx: &mut TestAppContext) {
    let held = HeldBackup {
        view: atelier_view(),
        secret: "demo-secret".to_owned(),
    };

    cx.update(|cx| {
        let connection = page.read(cx).connection.clone();

        connection.update(cx, |connection, cx| {
            let _ = connection.reach().keeper.keep(&held.view, &held.secret);
            connection.read(cx);
        });
    });
    testing::settle(&cx.executor());
}

#[gpui::test]
fn the_list_comes_from_the_console_and_a_refused_state_is_kept_to_retry(cx: &mut TestAppContext) {
    let page = page_on("demo-atelier", cx);

    cx.read(|cx| {
        let page = page.read(cx);

        assert!(matches!(page.status, Load::Refused(_)));
        assert_eq!(page.listed().len(), 3);
        assert!(!page.configured() && !page.setting_up());
        assert!(page.connection.read(cx).view().is_none());
        assert!(matches!(
            page.connection.read(cx).identity,
            Identity::Read(Some(_))
        ));
    });
}

#[gpui::test]
fn a_wrong_passphrase_is_refused_here_and_nothing_reaches_the_server(cx: &mut TestAppContext) {
    let page = page_on("demo-atelier", cx);

    hold_atelier(&page, cx);
    page.update(cx, |page, cx| {
        let backup = page.listed()[1].clone();

        page.ask_revert(Some(backup), cx);
        page.revert_to("not the passphrase".to_owned(), true, cx);
        assert!(page.revert.verifying());
        assert!(page.busy());
    });
    testing::settle(&cx.executor());

    cx.read(|cx| {
        let page = page.read(cx);

        assert!(matches!(
            &page.revert,
            Revert::Refused {
                problem: Problem::PassphraseWrong,
                ..
            }
        ));
        assert!(page.asking.is_some());
        assert!(page.steps.is_empty());
        assert!(restore::recall("demo-atelier", cx).is_none());
    });
}

#[gpui::test]
fn a_revert_without_the_bucket_key_is_refused_before_the_passphrase_is_weighed(
    cx: &mut TestAppContext,
) {
    let page = page_on("demo-atelier", cx);

    page.update(cx, |page, cx| {
        let backup = page.listed()[0].clone();

        page.ask_revert(Some(backup), cx);
        page.revert_to(DEMO_PASSPHRASE.to_owned(), false, cx);
    });
    testing::settle(&cx.executor());

    cx.read(|cx| {
        assert!(matches!(
            &page.read(cx).revert,
            Revert::Refused {
                problem: Problem::ConnectionAbsent,
                ..
            }
        ));
    });
}

#[gpui::test]
fn the_right_passphrase_goes_on_and_a_server_out_of_reach_stops_the_revert_where_it_was(
    cx: &mut TestAppContext,
) {
    let page = page_on("demo-atelier", cx);

    hold_atelier(&page, cx);
    page.update(cx, |page, cx| {
        let backup = page.listed()[0].clone();

        page.ask_revert(Some(backup), cx);
        page.revert_to(DEMO_PASSPHRASE.to_owned(), false, cx);
    });
    testing::settle(&cx.executor());

    cx.read(|cx| {
        let page = page.read(cx);

        assert!(matches!(
            &page.revert,
            Revert::Failed {
                phase: Phase::Setup,
                problem: Problem::Call(_),
                ..
            }
        ));
        assert!(page.revert.under_way());
        assert_eq!(page.phases(), [Phase::Setup, Phase::Install, Phase::Data]);
        assert!(restore::recall("demo-atelier", cx).is_none());
    });

    page.update(cx, |page, cx| page.dismiss_revert(cx));
    cx.read(|cx| assert!(matches!(page.read(cx).revert, Revert::Idle)));
}

#[gpui::test]
fn a_bucket_is_proven_then_kept_with_the_organizations_identity(cx: &mut TestAppContext) {
    let page = page_on("demo-labo", cx);
    let module: crate::views::catalog::manifest::Module = serde_json::from_value(
        serde_json::from_str(include_str!("../../../demo/backups/manifest.json"))
            .unwrap_or(json!(null)),
    )
    .unwrap_or_else(|error| panic!("{error}"));
    let connection = cx.read(|cx| page.read(cx).connection.clone());
    let mut refused = atelier_view().storage;

    refused.bucket = "denied-bucket".to_owned();

    connection.update(cx, |connection, cx| {
        let input = BackupConnectionInput {
            storage: refused,
            secret_access_key: Some("demo-secret".to_owned()),
            passphrase: None,
        };

        connection.probe(input, module.clone(), cx, |_| {
            panic!("a refused bucket moves nothing")
        });
        assert!(connection.probing);
    });
    testing::settle(&cx.executor());
    cx.read(|cx| {
        assert_eq!(
            connection.read(cx).problem,
            Some(Problem::Probe(ProbeRefusal::Denied))
        );
    });

    connection.update(cx, |connection, cx| {
        let input = BackupConnectionInput {
            storage: atelier_view().storage,
            secret_access_key: Some("demo-secret".to_owned()),
            passphrase: None,
        };

        connection.save(input, module, cx, |_| {});
    });
    testing::settle(&cx.executor());

    cx.read(|cx| {
        let connection = connection.read(cx);

        assert!(connection.problem.is_none());
        assert_eq!(
            connection.view().map(|view| view.recipient.clone()),
            Some(atelier_view().recipient)
        );
        assert_eq!(
            connection
                .reach()
                .keeper
                .held()
                .ok()
                .flatten()
                .map(|held| held.secret),
            Some("demo-secret".to_owned())
        );
    });
}

#[gpui::test]
fn the_tabs_and_the_setup_draw_on_their_reading(cx: &mut TestAppContext) {
    let page = page_on("demo-labo", cx);
    let unconfigured: BackupStatusResult = serde_json::from_value(
        json!({ "configured": false, "interval_hours": 24, "keep": 14, "running": false }),
    )
    .unwrap_or_else(|error| panic!("{error}"));

    page.update(cx, |page, cx| {
        page.status = Load::Ready(unconfigured);
        page.show(Tab::Destination, cx);
        assert!(page.setting_up());
    });

    let (_, window) =
        cx.add_window_view(|window, cx| gpui_base::Root::new(page.clone(), window, cx));

    testing::settle(&window.executor());
    window.read(|cx| assert_eq!(page.read(cx).tab, Tab::Destination));
}
