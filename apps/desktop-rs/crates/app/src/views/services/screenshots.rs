use contract::ServiceState;
use gpui::HeadlessAppContext;

use super::ServicesStore;
use super::store::ServiceDetail;
use super::tabs::ServiceTab;
use crate::i18n::Locale;
use crate::screenshots::{both_themes, headless, shell_on};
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
    cx.update(|cx| ServicesStore::get(cx).update(cx, |store, cx| store.answered(mysql(), cx)));

    both_themes(&mut cx, window, "service-mysql-overview");

    pick(&mut cx, ServiceTab::Configuration);
    both_themes(&mut cx, window, "service-mysql-configuration");
}
