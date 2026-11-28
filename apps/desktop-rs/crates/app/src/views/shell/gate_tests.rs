//! The account gate holds the whole window: behind it only the gate or the settings alone, nothing of the fleet,
//! and no channel to any server.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use gpui::{TestAppContext, VisualTestContext};

use super::frame::GATED;
use super::{Back, Forward, MAIN_PANEL, OpenPalette};
use crate::i18n::Locale;
use crate::stores::account::AccountArea;
use crate::stores::navigation::{Navigation, SettingsSection, View};
use crate::stores::snapshot::Snapshot;
use crate::testing::{count_channels, draw, settle, shell_window};
use crate::views::terminals::{Row, Terminals};

const SERVER: &str = "demo-atelier";

/// The demo window, then the account signed out; the channels are counted from then on.
fn signed_out(cx: &mut TestAppContext) -> (&mut VisualTestContext, Arc<AtomicUsize>) {
    let window = shell_window(Locale::Fr, cx);
    let launched = window.update(|_, cx| {
        AccountArea::get(cx).update(cx, |area, cx| area.hold_gate(false, cx));
        count_channels(cx)
    });

    draw(window);
    (window, launched)
}

/// Only the gate's frame is drawn: no sidebar, no page, no snapshot held.
fn held_at_the_gate(at: &str, window: &mut VisualTestContext) {
    draw(window);

    assert!(
        window.debug_bounds(GATED).is_some(),
        "{at}: the gate is not drawn"
    );
    assert!(
        window.debug_bounds(MAIN_PANEL).is_none(),
        "{at}: the shell's page is drawn behind the gate"
    );
    window.update(|_, cx| {
        assert!(
            Snapshot::get(cx).read(cx).of(Some(SERVER)).is_none(),
            "{at}: a server reading is held behind the gate"
        );
    });
}

#[gpui::test]
fn signing_out_forgets_the_fleet_and_shows_the_gate(cx: &mut TestAppContext) {
    let window = shell_window(Locale::Fr, cx);

    draw(window);
    assert!(window.debug_bounds(MAIN_PANEL).is_some());

    window.update(|_, cx| {
        AccountArea::get(cx).update(cx, |area, cx| area.hold_gate(false, cx));
    });

    held_at_the_gate("after sign-out", window);
}

#[gpui::test]
fn no_entry_point_leads_past_the_gate_nor_opens_a_channel(cx: &mut TestAppContext) {
    let (window, launched) = signed_out(cx);

    held_at_the_gate("signed out", window);

    window.update(|_, cx| {
        Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(View::Dashboard, cx));
    });
    held_at_the_gate("router to the dashboard", window);

    window.update(|_, cx| {
        Navigation::get(cx).update(cx, |navigation, cx| navigation.select("intranet", cx));
    });
    held_at_the_gate("a project, as a pupitre:// link selects it", window);

    window.update(|window, cx| {
        window.dispatch_action(Box::new(Back), cx);
        window.dispatch_action(Box::new(Forward), cx);
        window.dispatch_action(Box::new(OpenPalette), cx);
    });
    held_at_the_gate("history and palette", window);

    window.update(|_, cx| {
        Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.reread(cx));
    });
    settle(&window.executor());

    window.update(|_, cx| {
        assert!(
            Terminals::get(cx)
                .read(cx)
                .group(None, Row::Shell)
                .is_empty()
        );
    });
    assert_eq!(
        launched.load(Ordering::SeqCst),
        0,
        "a channel was asked for behind the gate"
    );
}

#[gpui::test]
fn the_settings_open_alone_from_the_gate_and_lead_back_to_it(cx: &mut TestAppContext) {
    let (window, launched) = signed_out(cx);

    window.update(|_, cx| {
        Navigation::get(cx).update(cx, |navigation, cx| {
            navigation.open_settings(SettingsSection::Account, cx);
        });
    });
    draw(window);

    assert!(window.debug_bounds(GATED).is_some());
    assert!(window.debug_bounds(MAIN_PANEL).is_none());
    window.update(|_, cx| assert_eq!(Navigation::get(cx).read(cx).view(), View::Settings));

    for section in [
        SettingsSection::Servers,
        SettingsSection::Appearance,
        SettingsSection::About,
    ] {
        window.update(|_, cx| {
            Navigation::get(cx).update(cx, |navigation, cx| {
                navigation.set_settings_section(section, cx)
            });
        });
        draw(window);
        assert!(window.debug_bounds(MAIN_PANEL).is_none(), "{section:?}");
    }

    assert_eq!(launched.load(Ordering::SeqCst), 0);
}

#[gpui::test]
fn signing_in_opens_the_shell(cx: &mut TestAppContext) {
    let (window, _) = signed_out(cx);

    window.update(|_, cx| {
        AccountArea::get(cx).update(cx, |area, cx| area.hold_gate(true, cx));
    });
    draw(window);

    assert!(window.debug_bounds(GATED).is_none());
    assert!(window.debug_bounds(MAIN_PANEL).is_some());
}
