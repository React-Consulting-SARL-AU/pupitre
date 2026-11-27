use gpui::{AppContext, Entity, Modifiers, TestAppContext, VisualTestContext};

use super::screen::CatalogScreen;
use super::store::Catalog;
use crate::i18n::Locale;
use crate::testing;
use crate::views::catalog::fixtures::{catalog, machine, strings};

const SERVER: &str = "demo-atelier";

/// The catalogue step on the demo catalogue, as if the agent had just declared it, on a machine of `probe`.
fn shown<'a>(
    cx: &'a mut TestAppContext,
    installed: &[&str],
    probe: &str,
) -> (Entity<Catalog>, &'a mut VisualTestContext) {
    let installed = strings(installed);
    let store = cx.update(|cx| {
        testing::app(Locale::Fr, cx);

        let store = Catalog::get(cx);

        store.update(cx, |store, cx| {
            store.show(
                SERVER,
                catalog(),
                installed.clone(),
                Some(machine(probe)),
                cx,
            );
        });
        store
    });

    let (_, window) = cx.add_window_view(|window, cx| {
        let screen = cx.new(|cx| {
            CatalogScreen::new(SERVER, Some("Atelier".into()), installed, None, window, cx)
        });

        gpui_base::Root::new(screen, window, cx)
    });

    window.run_until_parked();
    (store, window)
}

fn drawn(window: &mut VisualTestContext, selector: &'static str) -> bool {
    window.debug_bounds(selector).is_some()
}

#[gpui::test]
fn the_presets_the_categories_and_the_weight_are_drawn(cx: &mut TestAppContext) {
    let (_, window) = shown(cx, &[], "large");

    for preset in [
        "catalog-preset-web-js",
        "catalog-preset-full",
        "catalog-preset-minimal",
    ] {
        assert!(drawn(window, preset), "{preset}");
    }

    assert!(drawn(window, "catalog-module-core.system"));
    assert!(drawn(window, "catalog-module-tool.legacy"));
    assert!(drawn(window, "catalog-resources"));
}

#[gpui::test]
fn a_phrase_keeps_only_what_matches_and_hides_the_presets(cx: &mut TestAppContext) {
    let (store, window) = shown(cx, &[], "large");

    window.update(|_, cx| store.update(cx, |store, cx| store.set_query("mysql".to_owned(), cx)));
    window.run_until_parked();

    assert!(drawn(window, "catalog-module-db.mysql"));
    assert!(!drawn(window, "catalog-module-core.system"));
    assert!(!drawn(window, "catalog-preset-web-js"));
    assert!(drawn(window, "catalog-search-found"));
}

#[gpui::test]
fn a_preset_that_names_exclusives_asks_which_to_take(cx: &mut TestAppContext) {
    let (store, window) = shown(cx, &[], "large");
    let full = window
        .debug_bounds("catalog-preset-full")
        .unwrap_or_else(|| panic!("the full preset is drawn"));

    window.simulate_click(full.center(), Modifiers::none());
    window.run_until_parked();

    window.update(|_, cx| {
        assert_eq!(
            store.read(cx).selected,
            strings(&["core.system", "core.hardening"]),
            "nothing is chosen in the reader's place"
        );
    });
}

#[gpui::test]
fn a_preset_without_exclusives_applies_at_once(cx: &mut TestAppContext) {
    let (store, window) = shown(cx, &[], "large");
    let web = window
        .debug_bounds("catalog-preset-web-js")
        .unwrap_or_else(|| panic!("the web preset is drawn"));

    window.simulate_click(web.center(), Modifiers::none());
    window.run_until_parked();

    window.update(|_, cx| {
        assert!(store.read(cx).selected.contains(&"db.mysql".to_owned()));
    });
}

#[gpui::test]
fn a_server_that_runs_the_core_is_not_offered_it_again(cx: &mut TestAppContext) {
    let (store, window) = shown(cx, &["core.system", "core.hardening"], "large");

    window.update(|_, cx| assert!(store.read(cx).selected.is_empty()));
}
