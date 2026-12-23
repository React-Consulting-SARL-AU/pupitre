use std::sync::{Arc, Mutex};

use gpui::{Entity, TestAppContext};
use serde_json::{Value, json};

use super::*;
use crate::i18n::Locale;
use crate::stores::load::Load;
use crate::stores::navigation::View;
use crate::testing::{self, shell_window};
use crate::views::forwards::store::Forwards;
use crate::views::services::store::{
    Control, Doing, ServiceDetail, database_of_dump, database_of_export, database_shell, engine_of,
    exposure_of,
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

#[test]
fn an_export_goes_back_into_the_database_it_was_taken_from() {
    assert_eq!(database_of_export("shop_20260101-1200.sql"), Some("shop"));
    assert_eq!(
        database_of_export("my-shop_2_20260101-1200.archive.gz"),
        Some("my-shop_2")
    );
    assert_eq!(database_of_export("dump_shop_20260101.sql"), None);
    assert_eq!(database_of_export("shop.sql"), None);
    assert!(exportable("my-shop_2"));
    assert!(!exportable("-shop") && !exportable("a.b") && !exportable("") && !exportable("café"));
}

const CAPABLE: [&str; 6] = [
    "service.status",
    "db.list",
    "db.drop",
    "db.dump",
    "db.import",
    "db.shell",
];

/// An engine holding billing and shop, that remembers what it was asked.
#[derive(Default)]
struct Engine {
    capabilities: Vec<&'static str>,
    state: &'static str,
    refuses_deletion: bool,
    gone: bool,
    asked: Vec<(String, Value)>,
}

impl Engine {
    fn answer(&mut self, cmd: &str, params: &Value) -> Result<Value, Value> {
        if cmd.starts_with("db.") {
            self.asked.push((cmd.to_owned(), params.clone()));
        }

        Ok(match cmd {
            "hello" => json!({
                "agent_version": "9.9.9", "protocol": 3, "license": "valid",
                "capabilities": self.capabilities,
            }),
            "service.status" => json!({
                "id": "db.postgres", "name": "PostgreSQL", "state": self.state,
                "configured": true, "credentials": {},
            }),
            "db.list" if self.gone => json!({ "databases": [{ "name": "billing" }] }),
            "db.list" => json!({ "databases": [{ "name": "billing" }, { "name": "shop" }] }),
            "db.drop" if self.refuses_deletion => {
                return Err(json!({ "code": "bad_request", "message": "still used" }));
            }
            "db.drop" => {
                self.gone = true;
                json!({ "dropped": params["name"] })
            }
            "db.dump" => json!({
                "path": "/home/dev/dumps/shop_20260101-1200.dump", "size_bytes": 42,
            }),
            "db.import" => {
                self.gone = false;
                json!({ "imported": ["shop"] })
            }
            _ => return Err(json!({ "code": "unknown_command", "message": cmd })),
        })
    }
}

/// The service's page on that engine, its Database tab open.
fn page_on(engine: Engine, cx: &mut TestAppContext) -> (Entity<ServicesStore>, Arc<Mutex<Engine>>) {
    let engine = Arc::new(Mutex::new(engine));
    let answering = engine.clone();

    cx.update(|cx| {
        testing::app(Locale::En, cx);
        testing::show_recording("demo-atelier", cx);
    });
    testing::answered_by(
        move |cmd, params| {
            answering
                .lock()
                .unwrap_or_else(|error| panic!("{error}"))
                .answer(cmd, params)
        },
        cx,
    );

    let store = cx.update(ServicesStore::get);

    store.update(cx, |store, cx| store.show("db.postgres", cx));
    testing::wait(cx, |cx| {
        store.read_with(cx, |store, _| store.detail().ready().is_some())
    });
    store.update(cx, |store, cx| store.set_tab(ServiceTab::Database, cx));

    (store, engine)
}

fn names(store: &Entity<ServicesStore>, cx: &mut TestAppContext) -> Vec<String> {
    store.read_with(cx, |store, cx| {
        if store.is_listing(cx) {
            return Vec::new();
        }

        store
            .databases()
            .and_then(Load::ready)
            .into_iter()
            .flatten()
            .map(|database| database.name.clone())
            .collect()
    })
}

fn asked(engine: &Arc<Mutex<Engine>>) -> Vec<(String, Value)> {
    engine
        .lock()
        .unwrap_or_else(|error| panic!("{error}"))
        .asked
        .clone()
}

#[gpui::test]
fn the_list_is_read_when_the_tab_opens_and_again_after_each_gesture(cx: &mut TestAppContext) {
    let (store, engine) = page_on(
        Engine {
            capabilities: CAPABLE.to_vec(),
            state: "running",
            ..Engine::default()
        },
        cx,
    );

    testing::wait(cx, |cx| names(&store, cx) == ["billing", "shop"]);

    store.update(cx, |store, cx| {
        store.export_database("shop", cx);
        store.export_database("billing", cx);
        assert_eq!(store.doing("shop", cx), Some(Doing::Exporting));
        assert_eq!(store.doing("billing", cx), Some(Doing::Exporting));
        assert_eq!(store.doing("intranet", cx), None);
    });
    testing::wait(cx, |cx| {
        store.read_with(cx, |store, _| {
            store.exported("shop").is_some() && store.exported("billing").is_some()
        })
    });

    store.update(cx, |store, cx| store.drop_database("shop", cx));
    testing::wait(cx, |cx| names(&store, cx) == ["billing"]);

    store.update(cx, |store, cx| {
        store.import(Some("shop_20260101-1200.dump"), cx)
    });
    testing::wait(cx, |cx| names(&store, cx) == ["billing", "shop"]);

    assert!(store.read_with(cx, |store, _| store.problem().is_none()));
    assert!(asked(&engine).contains(&(
        "db.import".to_owned(),
        json!({ "engine": "postgres", "name": "shop_20260101-1200.dump", "into": "shop" })
    )));
}

#[gpui::test]
fn a_refused_deletion_is_said_and_the_database_stays(cx: &mut TestAppContext) {
    let (store, _) = page_on(
        Engine {
            capabilities: CAPABLE.to_vec(),
            state: "running",
            refuses_deletion: true,
            ..Engine::default()
        },
        cx,
    );

    testing::wait(cx, |cx| !names(&store, cx).is_empty());
    store.update(cx, |store, cx| store.drop_database("shop", cx));
    testing::wait(cx, |cx| {
        store.read_with(cx, |store, _| store.problem().is_some())
    });
    testing::wait(cx, |cx| names(&store, cx) == ["billing", "shop"]);
}

#[gpui::test]
fn an_agent_without_the_list_keeps_the_gestures_it_had(cx: &mut TestAppContext) {
    let (store, engine) = page_on(
        Engine {
            capabilities: vec!["service.status", "db.dump", "db.import", "db.shell"],
            state: "running",
            ..Engine::default()
        },
        cx,
    );

    assert!(!store.read_with(cx, |store, cx| store.lists_databases(cx)));

    store.update(cx, |store, cx| {
        store.import(Some("shop_20260101-1200.dump"), cx)
    });
    testing::wait(cx, |cx| {
        store.read_with(cx, |store, _| store.database.is_some())
    });

    assert_eq!(
        asked(&engine),
        [(
            "db.import".to_owned(),
            json!({ "engine": "postgres", "name": "shop_20260101-1200" })
        )]
    );
}

#[gpui::test]
fn a_stopped_engine_is_not_asked_for_its_databases(cx: &mut TestAppContext) {
    let (store, engine) = page_on(
        Engine {
            capabilities: CAPABLE.to_vec(),
            state: "stopped",
            ..Engine::default()
        },
        cx,
    );

    testing::settle(&cx.executor());

    assert!(store.read_with(cx, |store, _| store.databases().is_none()));
    assert!(asked(&engine).is_empty());
}
