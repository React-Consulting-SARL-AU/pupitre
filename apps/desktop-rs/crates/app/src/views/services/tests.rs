use gpui::TestAppContext;

use super::*;
use crate::i18n::Locale;
use crate::stores::load::Load;
use crate::stores::navigation::View;
use crate::testing::{self, shell_window};
use crate::views::services::store::Control;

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
