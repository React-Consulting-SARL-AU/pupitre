use gpui::{App, Entity, IntoElement, ParentElement, prelude::FluentBuilder};
use ui::{
    Button, ButtonSize, ButtonVariant, Callout, CalloutTone, IconName, Section, WaitingNotice,
};

use crate::i18n::{fill, locale, t};
use crate::views::backups::restore_view::progress;
use crate::views::backups::store::{BackupsPage, Run};
use crate::views::backups::words::weight;
use crate::views::install::duration::spoken;
use crate::views::install::status::Wording;
use crate::views::scaffold::refused;

/// Electron's `BackupsRunOutcome`: the run as it goes, then what it left in the bucket.
pub fn outcome_section(
    page: &Entity<BackupsPage>,
    held: &BackupsPage,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let words = &t(cx).backups;
    let mut section = Section::new(words.run_title);

    match &held.run {
        Run::Idle => return None,
        Run::Running => {
            section = section.child(
                WaitingNotice::new("backup-run-waiting", words.run_running).elapsed(spoken(cx)),
            );
        }
        Run::Failed(error) => {
            let rerun = page.clone();

            section = section.action(dismiss(page, cx)).child(
                refused("backup-run-refused", error, cx).retry(t(cx).common.retry, move |_, cx| {
                    rerun.update(cx, |page, cx| page.run_now(None, cx));
                }),
            );
        }
        Run::Done(result) => {
            let tone = if result.warnings.is_empty() {
                CalloutTone::Ok
            } else {
                CalloutTone::Warn
            };

            section = section
                .action(dismiss(page, cx))
                .child(Callout::new(
                    tone,
                    fill(
                        words.run_done,
                        &[("weight", &weight(locale(cx), result.bytes))],
                    ),
                ))
                .children(
                    result
                        .warnings
                        .iter()
                        .map(|warning| Callout::new(CalloutTone::Warn, warning.clone())),
                )
                .when(!result.declared, |section| {
                    section.child(Callout::new(CalloutTone::Info, words.run_undeclared))
                });
        }
    }

    if !held.steps.is_empty() {
        let name_of = |id: &str| held.name_of(id, cx);

        section = section.child(progress(&held.steps, Wording::Backup, &name_of, cx));
    }

    Some(section)
}

fn dismiss(page: &Entity<BackupsPage>, cx: &App) -> Button {
    let page = page.clone();

    Button::new("backup-run-dismiss", t(cx).backups.run_dismiss)
        .icon(IconName::X)
        .size(ButtonSize::Sm)
        .variant(ButtonVariant::Discreet)
        .on_click(move |_, _, cx| page.update(cx, |page, cx| page.dismiss_run(cx)))
}
