use contract::ServiceState;
use contract::schema::DbListResultDatabasesItem as Database;
use gpui::HeadlessAppContext;

use super::store::ServiceDetail;
use super::tabs::ServiceTab;
use super::{ServicesStore, T3CODE};
use crate::i18n::Locale;
use crate::screenshots::{both_themes, headless, shell_narrow, shell_on};
use crate::stores::navigation::{Navigation, View};
use crate::views::catalog::fixtures::catalog;
use crate::views::catalog::store::Catalog;

const SERVER: &str = "demo-atelier";

fn mysql() -> ServiceDetail {
    ServiceDetail {
        id: "db.mysql".to_owned(),
        name: "MySQL".to_owned(),
        state: ServiceState::Running,
        configured: true,
        version: Some("8.4.3".to_owned()),
        port: Some(3306),
        unit: Some("mysql.service".to_owned()),
        credentials: vec![
            "MYSQL_APP_PASSWORD".to_owned(),
            "MYSQL_REMOTE_PASSWORD".to_owned(),
        ],
        login: None,
    }
}

fn t3code() -> ServiceDetail {
    ServiceDetail {
        id: T3CODE.to_owned(),
        name: "T3 Code".to_owned(),
        state: ServiceState::Running,
        configured: true,
        version: Some("0.1.15".to_owned()),
        port: Some(3773),
        unit: Some("pupitre-t3code.service".to_owned()),
        credentials: Vec::new(),
        login: None,
    }
}

fn pick(cx: &mut HeadlessAppContext, tab: ServiceTab) {
    cx.update(|cx| ServicesStore::get(cx).update(cx, |store, cx| store.set_tab(tab, cx)));
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_service_tabs() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::Fr, View::Services);

    cx.update(|cx| {
        Catalog::get(cx).update(cx, |store, cx| {
            store.show(SERVER, catalog(), Vec::new(), None, cx)
        });
        Navigation::get(cx).update(cx, |navigation, cx| navigation.open_service("db.mysql", cx));
    });
    cx.run_until_parked();
    cx.update(|cx| ServicesStore::get(cx).update(cx, |store, cx| store.unanswered(cx)));
    both_themes(&mut cx, window, "service-mysql-reading");

    cx.update(|cx| ServicesStore::get(cx).update(cx, |store, cx| store.answered(mysql(), cx)));
    both_themes(&mut cx, window, "service-mysql-overview");

    pick(&mut cx, ServiceTab::Configuration);
    both_themes(&mut cx, window, "service-mysql-configuration");
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_service_t3code() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::Fr, View::Services);

    cx.update(|cx| {
        Navigation::get(cx).update(cx, |navigation, cx| navigation.open_service(T3CODE, cx));
    });
    cx.run_until_parked();
    cx.update(|cx| ServicesStore::get(cx).update(cx, |store, cx| store.answered(t3code(), cx)));

    both_themes(&mut cx, window, "service-t3code-overview");
}

fn databases() -> Vec<Database> {
    let held = |name: &str, size_bytes: u64, tables: u64| Database {
        name: name.to_owned(),
        size_bytes: Some(size_bytes),
        tables: Some(tables),
    };

    vec![
        held("flyleaf", 48_234_496, 31),
        held("intranet", 126_877_696, 58),
        held("invoices-2025", 21_811_200, 14),
        held("old shop", 13_002_342, 1),
    ]
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_service_databases() {
    for (suffix, narrow) in [("", false), ("-narrow", true)] {
        let mut cx = headless();
        let window = if narrow {
            shell_narrow(&mut cx, Locale::Fr, View::Services)
        } else {
            shell_on(&mut cx, Locale::Fr, View::Services)
        };

        cx.update(|cx| {
            Navigation::get(cx)
                .update(cx, |navigation, cx| navigation.open_service("db.mysql", cx));
        });
        cx.run_until_parked();
        cx.update(|cx| ServicesStore::get(cx).update(cx, |store, cx| store.answered(mysql(), cx)));
        pick(&mut cx, ServiceTab::Database);
        cx.run_until_parked();
        cx.update(|cx| {
            ServicesStore::get(cx)
                .update(cx, |store, cx| store.answered_databases(databases(), cx));
        });
        both_themes(&mut cx, window, &format!("service-databases{suffix}"));

        cx.update_window(window, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap_or_else(|error| panic!("{error}"));
        cx.update(|cx| {
            ServicesStore::get(cx).update(cx, |store, cx| {
                store.ask_deletion(databases().into_iter().nth(1), cx);
            });
        });
        both_themes(
            &mut cx,
            window,
            &format!("service-databases-delete{suffix}"),
        );

        cx.update(|cx| {
            ServicesStore::get(cx).update(cx, |store, cx| {
                store.ask_deletion(None, cx);
                store.answered_databases(Vec::new(), cx);
            });
        });
        both_themes(&mut cx, window, &format!("service-databases-empty{suffix}"));
    }
}
