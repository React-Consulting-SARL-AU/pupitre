use std::time::Instant;

use gpui::{AnyElement, App, IntoElement, ParentElement, SharedString, Styled, div};
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonSize, Callout, CalloutTone, IconName, Panel, Section, StatusDot,
    StatusShape, Tone, TypeExt,
};

use crate::i18n::{fill, locale, t};
use crate::views::install::module_row::module_row;
use crate::views::install::status::Wording;
use crate::views::updates::banner::worded;
use crate::views::updates::store::{AgentUpdate, Phase};

fn line(shape: StatusShape, tone: Tone, text: String, cx: &App) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_color(cx.theme().colors.ink_2)
        .child(StatusDot::new(shape, tone).size(10.))
        .child(text)
        .into_any_element()
}

/// Electron's `ModuleUpgradePanel`: the installed services, updated together, then what each one became.
/// `children` is the list the caller draws under the title.
pub fn module_panel(
    modules: &[String],
    name_of: impl Fn(&str) -> String,
    children: Vec<AnyElement>,
    cx: &mut App,
) -> AnyElement {
    let store = AgentUpdate::get(cx);
    let strings = t(cx);
    let words = &strings.updates;
    let held = store.read(cx);
    let mut section = Section::new(words.modules_title).children(children);

    if !modules.is_empty() {
        let wanted = modules.to_vec();
        let upgrade = store.clone();

        section = section
            .aside(
                div()
                    .font_data()
                    .text_small()
                    .text_color(cx.theme().colors.ink_3)
                    .child(locale(cx).plural(words.modules_count, modules.len())),
            )
            .action(
                Button::new("modules-upgrade-all", words.modules_upgrade_all)
                    .icon(IconName::RefreshCw)
                    .size(ButtonSize::Sm)
                    .loading(held.modules.running())
                    .on_click(move |_, _, cx| {
                        let wanted = wanted.clone();

                        upgrade.update(cx, |store, cx| store.upgrade_modules(wanted, cx));
                    }),
            );
    }

    if !held.steps.is_empty() {
        let now = Instant::now();
        let rows = held
            .steps
            .iter()
            .map(|module| module_row(module, &name_of(&module.id), Wording::Install, now, cx));

        section = section.child(Panel::new().list().children(rows));
    }

    match &held.modules {
        Phase::Failed(error) => {
            let (message, fix) = worded(strings, error);
            let modules = modules.to_vec();

            section = section.child(
                ui::ErrorNotice::new(SharedString::from("modules-upgrade-refused"), message)
                    .fix(fix)
                    .retry(strings.common.retry, move |_, cx| {
                        let modules = modules.clone();

                        store.update(cx, |store, cx| store.upgrade_modules(modules, cx));
                    }),
            );
        }
        Phase::Done(result) => {
            let failed = result.failed.iter().map(|id| {
                line(
                    StatusShape::Struck,
                    Tone::Danger,
                    fill(words.modules_failed, &[("name", &name_of(id))]),
                    cx,
                )
            });
            let warned = result.warned.iter().map(|id| {
                line(
                    StatusShape::Ringed,
                    Tone::Warn,
                    fill(words.modules_warned, &[("name", &name_of(id))]),
                    cx,
                )
            });
            let report = Callout::new(
                CalloutTone::Info,
                fill(
                    words.modules_report,
                    &[
                        ("failed", &result.failed.len().to_string()),
                        ("warned", &result.warned.len().to_string()),
                    ],
                ),
            )
            .fix(Some(result.report_path.clone()));

            section = section.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(6.))
                    .children(failed)
                    .children(warned)
                    .child(report),
            );
        }
        Phase::Idle | Phase::Running => {}
    }

    section.into_any_element()
}
