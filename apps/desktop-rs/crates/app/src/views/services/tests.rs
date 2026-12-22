use gpui::TestAppContext;

use super::*;
use crate::i18n::Locale;
use crate::stores::load::Load;
use crate::stores::navigation::View;
use crate::testing::{self, shell_window};
use crate::views::forwards::store::Forwards;
use crate::views::services::store::{
    Control, ServiceDetail, database_of_dump, database_shell, engine_of, exposure_of,
};
use crate::views::services::tabs::{self, ServiceTab};
use crate::views::terminals::{Row, Terminals};
use contract::schema::{TunnelStatusResult, TunnelSyncResultProvider, TunnelSyncResultState};

#[gpui::test]
fn a_page_that_cannot_be_read_says_why_and_offers_again(cx: &mut TestAppContext) {
    cx.update(|cx| {
        testing::app(Locale::En, cx);
        testing::show_recording("demo-atelier", cx);
    });

    let store = cx.update(ServicesStore::get);

    store.update(cx, |store, cx| store.show("db.postgres", cx));

    assert!(store.read_with(cx, |store, _| store.detail().is_loading()));

    testing::settle(&cx.executor());

    store.read_with(cx, |store, _| {
        assert_eq!(store.open_module(), Some("db.postgres"));
        assert!(matches!(store.detail(), Load::Refused(_)));
    });

    store.update(cx, |store, cx| store.control(Control::Stop, cx));
    testing::settle(&cx.executor());

    assert!(store.read_with(cx, |store, _| store.problem().is_some()));
}

#[gpui::test]
fn leaving_the_services_drops_the_add_flow(cx: &mut TestAppContext) {
    let cx = shell_window(Locale::En, cx);

    cx.update(|_, cx| {
        Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(View::Services, cx));
        ServicesStore::get(cx).update(cx, |store, cx| store.set_adding(true, cx));
    });
    testing::settle(&cx.executor());

    cx.update(|_, cx| {
        Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(View::Dashboard, cx));
    });
    testing::settle(&cx.executor());

    assert!(!cx.update(|_, cx| ServicesStore::get(cx).read(cx).adding()));
}

#[gpui::test]
fn a_service_opened_from_the_list_shows_its_page(cx: &mut TestAppContext) {
    let cx = shell_window(Locale::Fr, cx);

    cx.update(|_, cx| {
        Navigation::get(cx).update(cx, |navigation, cx| {
            navigation.open_service("db.postgres", cx);
        });
    });
    testing::settle(&cx.executor());

    assert_eq!(
        cx.update(|_, cx| ServicesStore::get(cx)
            .read(cx)
            .open_module()
            .map(str::to_owned)),
        Some("db.postgres".to_owned())
    );
}

#[gpui::test]
fn a_page_read_again_keeps_what_it_shows_until_the_answer(cx: &mut TestAppContext) {
    let cx = shell_window(Locale::En, cx);

    cx.update(|_, cx| {
        Navigation::get(cx).update(cx, |navigation, cx| {
            navigation.open_service("db.postgres", cx);
        });
    });
    testing::settle(&cx.executor());

    cx.update(|_, cx| {
        ServicesStore::get(cx).update(cx, |store, cx| {
            store.answered(detail("db.postgres"), cx);
            assert!(!store.is_reading(cx));

            store.read("db.postgres", cx);
            assert!(store.is_reading(cx));
            assert!(store.detail().ready().is_some());

            store.read("db.redis", cx);
            assert!(store.detail().is_loading());
        });
    });
    testing::settle(&cx.executor());

    assert!(!cx.update(|_, cx| ServicesStore::get(cx).read(cx).is_reading(cx)));
}

fn detail(module: &str) -> ServiceDetail {
    ServiceDetail {
        id: module.to_owned(),
        name: module.to_owned(),
        state: contract::ServiceState::Running,
        configured: true,
        version: None,
        port: None,
        unit: None,
        credentials: Vec::new(),
        login: None,
    }
}

#[gpui::test]
fn a_service_page_opens_on_its_overview_and_keeps_the_tab_picked_until_another_service(
    cx: &mut TestAppContext,
) {
    let cx = shell_window(Locale::En, cx);
    let open = |module: &'static str, cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            Navigation::get(cx).update(cx, |navigation, cx| navigation.open_service(module, cx));
        });
        testing::settle(&cx.executor());
    };
    let tab =
        |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| ServicesStore::get(cx).read(cx).tab());

    open("db.postgres", cx);

    assert_eq!(tab(cx), ServiceTab::Overview);

    cx.update(|_, cx| {
        ServicesStore::get(cx).update(cx, |store, cx| store.set_tab(ServiceTab::Database, cx));
    });
    testing::settle(&cx.executor());

    assert_eq!(tab(cx), ServiceTab::Database);

    open("db.redis", cx);

    assert_eq!(tab(cx), ServiceTab::Overview);
}

#[test]
fn a_picked_tab_with_nothing_to_show_falls_back_to_the_first_that_has_something() {
    let shown = [ServiceTab::Configuration, ServiceTab::Logs];

    assert_eq!(tabs::current(&shown, ServiceTab::Logs), ServiceTab::Logs);
    assert_eq!(
        tabs::current(&shown, ServiceTab::Database),
        ServiceTab::Configuration
    );
}

#[gpui::test]
fn a_tunnel_opened_from_a_service_is_named_after_it_and_opened_once(cx: &mut TestAppContext) {
    cx.update(|cx| {
        testing::app(Locale::En, cx);
        testing::show_recording("demo-atelier", cx);
    });

    let store = cx.update(ServicesStore::get);
    let forwards = cx.update(Forwards::get);

    store.update(cx, |store, cx| store.show("db.postgres", cx));
    testing::settle(&cx.executor());
    store.update(cx, |store, cx| store.forward(5432, cx));

    let opened = forwards.read_with(cx, |forwards, _| forwards.list());

    assert!(store.read_with(cx, |store, _| store.forward_refused().is_none()));
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].server_id, "demo-atelier");
    assert_eq!(opened[0].remote_port, 5432);
    assert_eq!(opened[0].label, "db.postgres");

    store.update(cx, |store, cx| store.forward(5432, cx));

    assert_eq!(
        forwards.read_with(cx, |forwards, _| forwards.list().len()),
        1
    );
}

#[test]
fn the_pairing_link_points_t3_code_at_this_computers_end_of_the_tunnel() {
    let link = pairing::pairing_link("http://127.0.0.1:3773/pair#token=Ab9-_x", 41_773);

    assert_eq!(
        link.as_deref(),
        Some("t3code://pair?pairingUrl=http%3A%2F%2F127.0.0.1%3A41773%2Fpair%23token%3DAb9-_x")
    );
}

#[test]
fn only_a_loopback_pairing_address_becomes_a_link() {
    for url in [
        "http://10.0.0.4:3773/pair#token=x",
        "https://127.0.0.1:3773/pair#token=x",
        "http://127.0.0.1:3773/settings",
        "",
    ] {
        assert_eq!(pairing::pairing_link(url, 41_773), None, "{url}");
    }
}

#[test]
fn the_computers_name_becomes_a_label_the_agent_accepts() {
    assert_eq!(
        pairing::pairing_label("Jordans-MacBook-Pro.local"),
        "Jordans-MacBook-Pro.local"
    );
    assert_eq!(pairing::pairing_label("Mac de Jérôme"), "Mac de J-r-me");
    assert_eq!(pairing::pairing_label("--x;rm"), "x-rm");
    assert_eq!(pairing::pairing_label("ééé"), "Pupitre");
    assert_eq!(pairing::pairing_label(&"a".repeat(80)).len(), 64);
}

#[gpui::test]
fn opening_t3_code_keeps_a_tunnel_and_says_an_unreachable_agent(cx: &mut TestAppContext) {
    cx.update(|cx| {
        testing::app(Locale::En, cx);
        testing::show_recording("demo-atelier", cx);
    });

    let store = cx.update(ServicesStore::get);
    let forwards = cx.update(Forwards::get);

    store.update(cx, |store, cx| store.show(T3CODE, cx));
    testing::settle(&cx.executor());
    store.update(cx, |store, cx| store.pair(3773, cx));

    assert!(store.read_with(cx, |store, _| store.is_pairing()));

    testing::settle(&cx.executor());

    let opened = forwards.read_with(cx, |forwards, _| forwards.list());

    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].remote_port, 3773);
    assert_eq!(opened[0].label, T3CODE);
    assert!(
        opened[0].kept,
        "T3 Code reconnects through the tunnel later"
    );
    assert!(store.read_with(cx, |store, _| {
        !store.is_pairing()
            && matches!(
                store.pairing_problem(),
                Some(pairing::PairingProblem::Agent(_))
            )
    }));
}

#[gpui::test]
fn a_tunnel_refused_for_t3_code_is_said_without_asking_the_agent(cx: &mut TestAppContext) {
    cx.update(|cx| {
        testing::app(Locale::En, cx);
        testing::show_recording("demo-atelier", cx);
    });

    let store = cx.update(ServicesStore::get);

    store.update(cx, |store, cx| store.show(T3CODE, cx));
    testing::settle(&cx.executor());
    store.update(cx, |store, cx| store.pair(0, cx));

    assert!(store.read_with(cx, |store, _| {
        !store.is_pairing()
            && matches!(
                store.pairing_problem(),
                Some(pairing::PairingProblem::Forward(_))
            )
    }));
}

#[gpui::test]
fn a_port_that_does_not_exist_is_refused_on_the_page(cx: &mut TestAppContext) {
    cx.update(|cx| {
        testing::app(Locale::En, cx);
        testing::show_recording("demo-atelier", cx);
    });

    let store = cx.update(ServicesStore::get);

    store.update(cx, |store, cx| store.show("db.postgres", cx));
    testing::settle(&cx.executor());
    store.update(cx, |store, cx| store.forward(0, cx));

    assert!(store.read_with(cx, |store, _| store.forward_refused().is_some()));

    store.update(cx, |store, cx| store.dismiss_forward(cx));

    assert!(store.read_with(cx, |store, _| store.forward_refused().is_none()));
}

#[test]
fn only_the_exposure_page_of_the_tunnels_provider_lists_its_routes() {
    let tunnel = |installed: bool| TunnelStatusResult {
        installed,
        provider: Some(TunnelSyncResultProvider::Cloudflare),
        routes: Vec::new(),
        state: TunnelSyncResultState::Running,
    };
    let (installed, absent) = (tunnel(true), tunnel(false));

    assert!(exposure_of(Some("exposure.cloudflare"), Some(&installed)).is_some());
    assert!(exposure_of(Some("exposure.caddy"), Some(&installed)).is_none());
    assert!(exposure_of(Some("db.postgres"), Some(&installed)).is_none());
    assert!(exposure_of(Some("exposure.cloudflare"), Some(&absent)).is_none());
    assert!(exposure_of(None, Some(&installed)).is_none());
}

#[gpui::test]
fn a_tunnel_that_cannot_be_read_shows_no_routes(cx: &mut TestAppContext) {
    cx.update(|cx| {
        testing::app(Locale::En, cx);
        testing::show_recording("demo-atelier", cx);
    });

    let store = cx.update(ServicesStore::get);

    store.update(cx, |store, cx| store.show("exposure.cloudflare", cx));
    testing::settle(&cx.executor());

    store.read_with(cx, |store, _| {
        assert!(store.tunnel_problem().is_some());
        assert!(store.exposure().is_none());
    });

    store.update(cx, |store, cx| store.show("db.postgres", cx));
    testing::settle(&cx.executor());

    assert!(store.read_with(cx, |store, _| store.tunnel_problem().is_none()));
}

#[test]
fn a_dump_feeds_the_database_its_name_carries_as_the_agent_reads_it() {
    assert_eq!(
        database_of_dump("dump_flyleaf_1764212400.sql.gz"),
        "flyleaf"
    );
    assert_eq!(
        database_of_dump("fulldump_shop_main_1764212400.archive"),
        "shop_main"
    );
    assert_eq!(database_of_dump("billing.sql"), "billing");
    assert_eq!(
        database_of_dump("dump_without_stamp.sql"),
        "dump_without_stamp"
    );
    assert!(engine_of("db.postgres").is_some());
    assert!(engine_of("db.redis").is_none());
    assert!(engine_of("ai.claude").is_none());
}

#[test]
fn a_database_shell_runs_the_agents_one_line_quoted_and_refuses_a_second_line() {
    let command = database_shell("db-postgres-1", "psql -U it's")
        .unwrap_or_else(|| panic!("one line is a shell"));

    assert_eq!(command.session, "db-postgres-1");
    assert_eq!(
        command.tmux,
        "new-session -A -s db-postgres-1 'psql -U it'\\''s'"
    );
    assert!(database_shell("db-postgres-1", "psql\nrm -rf /").is_none());
    assert!(database_shell("db-postgres-1", "").is_none());
}

#[gpui::test]
fn a_reserved_shell_opens_a_server_tab_on_its_session(cx: &mut TestAppContext) {
    // The fake tmux answers from its own threads, as ssh would.
    cx.executor().allow_parking();

    let window = shell_window(Locale::En, cx);

    window.update(|_, cx| {
        let command = database_shell("db-postgres-1", "psql")
            .unwrap_or_else(|| panic!("one line is a shell"));

        Terminals::get(cx).update(cx, |terminals, cx| {
            terminals.open_reserved("PostgreSQL".to_owned(), command, cx);
        });
    });
    testing::settle(&window.executor());

    window.update(|_, cx| {
        let terminals = Terminals::get(cx);
        let held = terminals.read(cx);
        let group = held.group(None, Row::Shell);

        assert_eq!(group.len(), 1);
        assert_eq!(group[0].title, "PostgreSQL");
        assert_eq!(group[0].session.as_deref(), Some("db-postgres-1"));
        assert_eq!(Navigation::get(cx).read(cx).view(), View::Terminals);
    });
}

#[gpui::test]
fn a_refused_export_is_said_and_a_refused_listing_offers_to_read_again(cx: &mut TestAppContext) {
    cx.update(|cx| {
        testing::app(Locale::En, cx);
        testing::show_recording("demo-atelier", cx);
    });

    let store = cx.update(ServicesStore::get);

    store.update(cx, |store, cx| store.show("db.postgres", cx));
    testing::settle(&cx.executor());
    store.update(cx, |store, cx| {
        store.dump(cx);
        store.read_dumps(cx);
    });
    testing::settle(&cx.executor());

    store.read_with(cx, |store, _| {
        assert!(store.problem().is_some());
        assert!(store.database.is_none());
        assert!(matches!(store.dumps, Some(Load::Refused(_))));
    });
}
