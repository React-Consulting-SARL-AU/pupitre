use contract::schema::BackupStatusResult;
use gpui::{App, Entity, IntoElement, ParentElement, Styled, div};
use ui::{
    ActiveTheme, Callout, CalloutTone, Fact, FactList, Inset, Panel, Section, SkeletonRows, TypeExt,
};

use crate::format::{dated, weight};
use crate::i18n::{fill, locale, t};
use crate::stores::load::Load;
use crate::views::backups::store::BackupsPage;
use crate::views::backups::words::frequency;
use crate::views::scaffold::refused;

/// Electron's `BackupsStatus`: the last backup, the next, the schedule, and what the last one could not carry.
pub fn status_section(
    page: &Entity<BackupsPage>,
    status: &Load<BackupStatusResult>,
    docker: bool,
    cx: &App,
) -> impl IntoElement + use<> {
    let words = &t(cx).backups;
    let mut section = Section::new(words.status_title);

    match status {
        Load::Loading => {
            section = section.child(
                SkeletonRows::new("backup-status-reading", words.status_title, 2).framed(false),
            );
        }
        Load::Refused(error) => {
            let page = page.clone();

            section = section.child(refused("backup-status-refused", error, cx).retry(
                t(cx).common.retry,
                move |_, cx| {
                    page.update(cx, |page, cx| page.read(cx));
                },
            ));
        }
        Load::Ready(status) => {
            section = section.children(read(status, cx));
        }
    }

    if docker {
        section = section.child(Callout::new(CalloutTone::Warn, words.status_docker));
    }

    section
}

fn read(status: &BackupStatusResult, cx: &App) -> Vec<gpui::AnyElement> {
    let locale = locale(cx);
    let words = &t(cx).backups;
    let colors = cx.theme().colors;
    let mut shown = Vec::new();

    if status.running {
        shown.push(Callout::new(CalloutTone::Info, words.status_running).into_any_element());
    }

    let last = match &status.last {
        None => words.status_never.to_owned(),
        Some(last) if last.ok => fill(
            words.status_last_ok,
            &[
                ("date", &dated(locale, &last.at)),
                ("weight", &weight(locale, last.bytes.unwrap_or_default())),
            ],
        ),
        Some(last) => fill(
            words.status_last_failed,
            &[("date", &dated(locale, &last.at))],
        ),
    };
    let next = status
        .next_run_at
        .as_deref()
        .map_or_else(|| words.status_on_demand.to_owned(), |at| dated(locale, at));
    let keep = locale.plural(
        words.status_keep,
        usize::try_from(status.keep).unwrap_or(usize::MAX),
    );
    let failure = status
        .last
        .as_ref()
        .filter(|last| !last.ok)
        .and_then(|last| last.error.clone());
    let mut last = Fact::new(words.status_last, last);

    if let Some(failure) = failure {
        last = last.detail(failure);
    }

    shown.push(
        Panel::new()
            .inset(Inset::Lg)
            .child(
                FactList::new()
                    .columns(3)
                    .child(last)
                    .child(Fact::new(words.status_next, next))
                    .child(
                        Fact::new(words.status_every, frequency(locale, status.interval_hours))
                            .detail(keep),
                    ),
            )
            .into_any_element(),
    );

    let warnings = status
        .last
        .as_ref()
        .filter(|last| last.ok)
        .and_then(|last| last.warnings.clone())
        .unwrap_or_default();

    if !warnings.is_empty() {
        shown.push(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(Callout::new(
                    CalloutTone::Warn,
                    locale.plural(words.status_incomplete, warnings.len()),
                ))
                .children(warnings.into_iter().map(|warning| {
                    div()
                        .pl_4()
                        .font_data()
                        .text_small()
                        .text_color(colors.ink_2)
                        .child(warning)
                }))
                .into_any_element(),
        );
    }

    shown
}
