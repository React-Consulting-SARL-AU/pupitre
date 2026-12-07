use std::time::SystemTime;

use gpui::{AnyElement, App, IntoElement, ParentElement, Styled, div, relative};
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Callout, CalloutTone, Fact, FactList, IconName,
    Inset, Panel, Section, TypeExt, WaitingLine,
};
use updater::{UpdateFailure, UpdateState, UpdateStatus};

use crate::format::since;
use crate::i18n::{fill, locale, t};
use crate::os::Updates;
use crate::views::import::{later_import, start_later_import};

fn checked_line(state: &UpdateState, cx: &App) -> Option<String> {
    let checked = state.checked_at.as_deref()?;
    let at: SystemTime = chrono::DateTime::parse_from_rfc3339(checked).ok()?.into();

    Some(fill(
        t(cx).settings.about_checked,
        &[("since", &since(locale(cx), at, SystemTime::now()))],
    ))
}

fn failure(state: &UpdateState, cx: &App) -> (String, &'static str) {
    let words = &t(cx).settings;
    let version = state.version.as_deref().unwrap_or_default();

    match state.failure {
        Some(UpdateFailure::Refused) => (
            fill(words.about_refused, &[("version", version)]),
            words.about_refused_fix,
        ),
        Some(UpdateFailure::Changed) => (words.about_changed.to_owned(), words.about_changed_fix),
        Some(UpdateFailure::Failed) | None => {
            (words.about_failed.to_owned(), words.about_failed_fix)
        }
    }
}

/// Electron's `SettingsAboutUpdate`: one line per state of the app's own update.
fn update(cx: &App) -> AnyElement {
    let words = &t(cx).settings;
    let colors = cx.theme().colors;
    let updates = Updates::get(cx);
    let state = updates
        .as_ref()
        .map(|updates| updates.read(cx).state().clone())
        .filter(|state| state.updates);

    let (Some(updates), Some(state)) = (updates, state) else {
        return div()
            .line_height(relative(1.625))
            .text_color(colors.ink_2)
            .child(words.about_no_self_update)
            .into_any_element();
    };
    let version = state.version.clone().unwrap_or_default();

    match state.status {
        UpdateStatus::Available | UpdateStatus::Downloading => {
            let line = match state.percent {
                Some(percent) => fill(
                    words.about_downloading_at,
                    &[("version", &version), ("percent", &percent.to_string())],
                ),
                None => fill(words.about_downloading, &[("version", &version)]),
            };

            WaitingLine::new("about-update", line).into_any_element()
        }
        UpdateStatus::Verifying => WaitingLine::new(
            "about-update",
            fill(words.about_verifying, &[("version", &version)]),
        )
        .into_any_element(),
        UpdateStatus::Ready => {
            let restart = Button::new("about-restart", words.about_restart)
                .icon(IconName::RotateCw)
                .size(ButtonSize::Sm)
                .variant(ButtonVariant::Inverse)
                .on_click(move |_, _, cx| updates.update(cx, |updates, cx| updates.install(cx)));

            Callout::new(
                CalloutTone::Ok,
                fill(words.about_ready, &[("version", &version)]),
            )
            .bare()
            .fix(Some(words.about_ready_fix))
            .action(restart)
            .into_any_element()
        }
        UpdateStatus::Idle | UpdateStatus::Error | UpdateStatus::Checking => {
            let said: AnyElement = if state.status == UpdateStatus::Error {
                let (line, fix) = failure(&state, cx);

                Callout::new(CalloutTone::Danger, line)
                    .bare()
                    .fix(Some(fix))
                    .into_any_element()
            } else {
                div()
                    .text_color(colors.ink_2)
                    .child(words.about_up_to_date)
                    .into_any_element()
            };
            let checking = state.status == UpdateStatus::Checking;
            let label = if checking {
                words.about_checking
            } else {
                words.about_check
            };
            let check = Button::new("about-check", label)
                .icon(IconName::RefreshCw)
                .size(ButtonSize::Sm)
                .loading(checking)
                .on_click(move |_, _, cx| updates.update(cx, |updates, cx| updates.check(cx)));

            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(said)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .child(check)
                        .children(checked_line(&state, cx).map(|checked| {
                            div()
                                .font_data()
                                .text_small()
                                .text_color(colors.ink_3)
                                .child(checked)
                        })),
                )
                .into_any_element()
        }
    }
}

pub fn about(cx: &App) -> impl IntoElement {
    let words = &t(cx).settings;
    let updating = Updates::get(cx).is_some_and(|updates| updates.read(cx).state().updates);
    let mut facts = FactList::new().child(Fact::token(
        "about-version",
        words.about_version,
        env!("CARGO_PKG_VERSION"),
    ));

    if !updating {
        facts = facts.child(Fact::new(words.about_channel, words.about_channel_none));
    }

    let mut section = Section::new(words.section_about);

    if later_import(cx).is_some() {
        section = section.action(
            Button::new("about-import", words.about_import)
                .icon(IconName::Download)
                .size(ButtonSize::Sm)
                .on_click(|_, _, cx| start_later_import(cx)),
        );
    }

    section.child(
        Panel::new().inset(Inset::Lg).child(facts).child(
            div()
                .mt_6()
                .pt(u(20.))
                .border_t_1()
                .border_color(cx.theme().colors.line)
                .child(update(cx)),
        ),
    )
}
