use contract::schema::BackupManifestTrigger;
use gpui::{App, Entity, IntoElement, ParentElement, Styled, div, prelude::FluentBuilder};
use platform::PlatformBackup;
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, ConfirmButton, EmptyState, IconName, Panel,
    Section, SkeletonRows, TypeExt,
};

use crate::format::{dated, weight};
use crate::i18n::{fill, locale, t};
use crate::views::backups::problem::notice;
use crate::views::backups::store::{BackupsPage, Listing};
use crate::views::backups::words::{backup_label, counts_label};

/// Electron's `BackupsList`: the console's backups of this server, most recent first.
pub fn list_section(
    page: &Entity<BackupsPage>,
    held: &BackupsPage,
    list: &Listing,
    cx: &App,
) -> impl IntoElement + use<> {
    let words = &t(cx).backups;
    let section = Section::new(words.list_title).children(
        held.problem
            .as_ref()
            .map(|problem| notice("backup-list-problem", problem, cx)),
    );

    match list {
        Listing::Loading => section.child(SkeletonRows::new(
            "backup-list-reading",
            words.list_title,
            3,
        )),
        Listing::Refused(problem) => {
            let page = page.clone();

            section.child(notice("backup-list-refused", problem, cx).retry(
                t(cx).common.retry,
                move |_, cx| {
                    page.update(cx, |page, cx| page.read(cx));
                },
            ))
        }
        Listing::Ready(backups) if backups.is_empty() => {
            section.child(EmptyState::new(words.list_empty).icon(IconName::Archive))
        }
        Listing::Ready(backups) => {
            let busy = held.busy();

            section.child(Panel::new().list().children(backups.iter().map(|backup| {
                row(
                    page,
                    backup,
                    busy,
                    held.removing(&backup.declaration.id),
                    cx,
                )
            })))
        }
    }
}

fn row(
    page: &Entity<BackupsPage>,
    backup: &PlatformBackup,
    busy: bool,
    removing: bool,
    cx: &App,
) -> gpui::Div {
    let locale = locale(cx);
    let strings = t(cx);
    let words = &strings.backups;
    let colors = cx.theme().colors;
    let declaration = &backup.declaration;
    let named = backup_label(locale, backup);

    let revert = {
        let page = page.clone();
        let backup = backup.clone();

        Button::new(
            format!("backup-revert-{}", declaration.id),
            words.revert_open,
        )
        .icon(IconName::History)
        .size(ButtonSize::Sm)
        .disabled(busy)
        .on_click(move |_, _, cx| {
            page.update(cx, |page, cx| page.ask_revert(Some(backup.clone()), cx));
        })
    };

    let remove = {
        let page = page.clone();
        let id = declaration.id.clone();

        ConfirmButton::new(
            format!("backup-remove-{}", declaration.id),
            words.remove_label,
            fill(words.remove_question, &[("backup", &named)]),
            words.remove_confirm,
            strings.common.cancel,
        )
        .icon(IconName::Trash2)
        .variant(ButtonVariant::Danger)
        .size(ButtonSize::Sm)
        .disabled(busy && !removing)
        .working(removing)
        .on_confirm(move |_, cx| page.update(cx, |page, cx| page.remove(id.clone(), cx)))
    };

    let trigger = match declaration.trigger {
        BackupManifestTrigger::Manual => words.trigger_manual,
        BackupManifestTrigger::Schedule => words.trigger_schedule,
    };

    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_4()
        .px_5()
        .py(u(14.))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(u(2.))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_baseline()
                        .gap_2()
                        .text_control()
                        .text_color(colors.ink)
                        .when_some(declaration.name.clone(), |line, name| {
                            line.child(div().font_weight(gpui::FontWeight::MEDIUM).child(name))
                        })
                        .child(dated(locale, &declaration.created_at))
                        .child(div().text_small().text_color(colors.ink_3).child(trigger)),
                )
                .child(
                    div()
                        .font_data()
                        .text_small()
                        .text_color(colors.ink_3)
                        .child(format!(
                            "{} · {}",
                            weight(locale, declaration.bytes),
                            counts_label(locale, &declaration.counts)
                        )),
                ),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(revert)
                .child(remove),
        )
}
