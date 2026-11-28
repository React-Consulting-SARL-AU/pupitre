use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext, IntoElement, SharedString, TestAppContext, VisualTestContext,
    Window, div,
};

use super::connection_block::{ConnectionCards, provide};
use super::screen::ConfigScreen;
use crate::i18n::Locale;
use crate::testing;
use crate::views::catalog::fixtures::catalog;
use crate::views::catalog::manifest::Module;
use crate::views::catalog::store::Catalog;

const SERVER: &str = "demo-atelier";
const MODULE: &str = "exposure.cloudflare";

struct Cards {
    connected: Cell<bool>,
    zones: Vec<SharedString>,
}

impl ConnectionCards for Cards {
    fn knows(&self, kind: &str) -> bool {
        kind == "cloudflare"
    }

    fn connected(&self, _: &str, _: &App) -> bool {
        self.connected.get()
    }

    fn card(&self, _: &str, _: &Module, _: &mut Window, _: &mut App) -> AnyElement {
        div().into_any_element()
    }

    fn zones(&self, _: &mut App) -> Vec<SharedString> {
        self.zones.clone()
    }
}

/// The configuration of the tunnel module alone, with the cards the connections screen would hand over.
fn shown(cx: &mut TestAppContext, cards: Option<Rc<Cards>>) -> &mut VisualTestContext {
    cx.update(|cx| {
        testing::app(Locale::Fr, cx);

        if let Some(cards) = cards {
            provide(cards, cx);
        }

        Catalog::get(cx).update(cx, |store, cx| {
            store.show(SERVER, catalog(), Vec::new(), None, cx);
            store.toggle(MODULE, cx);
        });
    });

    let (_, window) = cx.add_window_view(|window, cx| {
        let screen = cx.new(|cx| {
            let mut screen = ConfigScreen::new(None, cx);

            screen.set_only(Some(vec![MODULE.to_owned()]));
            screen
        });

        gpui_base::Root::new(screen, window, cx)
    });

    window.run_until_parked();
    window
}

#[gpui::test]
fn a_service_that_needs_an_account_shows_its_card_and_the_zones_once_connected(
    cx: &mut TestAppContext,
) {
    let cards = Rc::new(Cards {
        connected: Cell::new(false),
        zones: vec!["flyleaf.dev".into()],
    });
    let window = shown(cx, Some(cards.clone()));

    assert!(
        window
            .debug_bounds("config-connection-cloudflare")
            .is_some()
    );
    assert!(window.debug_bounds("config-zone").is_none());

    cards.connected.set(true);
    window.update(|_, cx| Catalog::get(cx).update(cx, |_, cx| cx.notify()));
    window.run_until_parked();

    assert!(window.debug_bounds("config-zone").is_some());
}

#[gpui::test]
fn without_the_connections_screen_no_block_is_drawn(cx: &mut TestAppContext) {
    let window = shown(cx, None);

    assert!(
        window
            .debug_bounds("config-group-exposure.cloudflare")
            .is_some()
    );
    assert!(
        window
            .debug_bounds("config-connection-cloudflare")
            .is_none()
    );
}
