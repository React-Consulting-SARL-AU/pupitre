use gpui::{App, IntoElement, ParentElement, Styled, div, relative};
use ui::{ActiveTheme, Inset, Panel, Section, SwitchLine};

use crate::i18n::t;
use crate::views::settings::store::{STARTUP_SUPPORTED, SettingsStore};

pub fn notifications(cx: &mut App) -> impl IntoElement {
    let words = &t(cx).settings;
    let store = SettingsStore::get(cx);
    let enabled = store.read(cx).preferences().notifications;

    Section::new(words.section_notifications).child(
        Panel::new().inset(Inset::Lg).child(
            SwitchLine::new("settings-notifications", words.notifications_label, enabled)
                .detail(words.notifications_detail)
                .on_change(move |next, _, cx| {
                    store.update(cx, |store, cx| {
                        store.set_preferences(|preferences| preferences.notifications = next, cx);
                    });
                }),
        ),
    )
}

pub fn startup(cx: &mut App) -> impl IntoElement {
    let words = &t(cx).settings;
    let store = SettingsStore::get(cx);
    let enabled = store.read(cx).preferences().launch_at_login;

    let body = if STARTUP_SUPPORTED {
        SwitchLine::new("settings-startup", words.startup_label, enabled)
            .detail(words.startup_detail)
            .on_change(move |next, _, cx| {
                let written = store.update(cx, |store, cx| {
                    store.set_preferences(|preferences| preferences.launch_at_login = next, cx);
                    store.preferences().launch_at_login
                });

                crate::os::follow_startup(written, cx);
            })
            .into_any_element()
    } else {
        div()
            .line_height(relative(1.625))
            .text_color(cx.theme().colors.ink_2)
            .child(words.startup_unsupported)
            .into_any_element()
    };

    Section::new(words.section_startup).child(Panel::new().inset(Inset::Lg).child(body))
}
