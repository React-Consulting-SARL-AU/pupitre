use gpui::{App, Entity, IntoElement, ParentElement, Styled, div, prelude::FluentBuilder, px};
use ui::{
    ActiveTheme, ButtonSize, ButtonVariant, ConfirmButton, EmptyState, IconName, Panel, Section,
    SkeletonRows, TypeExt,
};

use crate::i18n::{fill, locale, t};
use crate::stores::load::Load;
use crate::views::backups::store::{BackupsPage, Listed, Trigger};
use crate::views::backups::words::{backup_label, counts_label, dated, weight};
use crate::views::scaffold::refused;

/// Electron's `BackupsList`: the console's backups of this server, most recent first.
pub fn list_section(
    page: &Entity<BackupsPage>,
    held: &BackupsPage,
    list: &Load<Vec<Listed>>,
    cx: &App,
) -> impl IntoElement + use<> {
    let words = &t(cx).backups;
    let section = Section::new(words.list_title).children(
        held.problem
            .as_ref()
            .map(|error| refused("backup-list-problem", error, cx)),
    );

    match list {
        Load::Loading => section.child(SkeletonRows::new(
            "backup-list-reading",
            words.list_title,
            3,
        )),
        Load::Refused(error) => {
            let page = page.clone();

            section.child(refused("backup-list-refused", error, cx).retry(
                t(cx).common.retry,
                move |_, cx| {
                    page.update(cx, |page, cx| page.read(cx));
                },
            ))
        }
        Load::Ready(backups) if backups.is_empty() => {
            section.child(EmptyState::new(words.list_empty).icon(IconName::Archive))
        }
        Load::Ready(backups) => {
            let busy = held.busy();

            section.child(
                Panel::new().list().children(
                    backups
                        .iter()
                        .map(|backup| row(page, backup, busy, held.removing(&backup.id), cx)),
                ),
            )
        }
    }
}

fn row(
    page: &Entity<BackupsPage>,
    backup: &Listed,
    busy: bool,
    removing: bool,
    cx: &App,
) -> gpui::Div {
    let locale = locale(cx);
    let strings = t(cx);
    let words = &strings.backups;
    let colors = cx.theme().colors;

    let remove = {
        let page = page.clone();
        let id = backup.id.clone();

        ConfirmButton::new(
            format!("backup-remove-{}", backup.id),
            words.remove_label,
            fill(
                words.remove_question,
                &[("backup", &backup_label(locale, backup))],
            ),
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

    let trigger = match backup.trigger {
        Trigger::Manual => words.trigger_manual,
        Trigger::Schedule => words.trigger_schedule,
    };

    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_4()
        .px_5()
        .py(px(14.))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_baseline()
                        .gap_2()
                        .text_control()
                        .text_color(colors.ink)
                        .when_some(backup.name.clone(), |line, name| {
                            line.child(div().font_weight(gpui::FontWeight::MEDIUM).child(name))
                        })
                        .child(dated(locale, &backup.created_at))
                        .child(div().text_small().text_color(colors.ink_3).child(trigger)),
                )
                .child(
                    div()
                        .font_data()
                        .text_small()
                        .text_color(colors.ink_3)
                        .child(format!(
                            "{} · {}",
                            weight(locale, backup.bytes),
                            counts_label(locale, &backup.counts)
                        )),
                ),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .child(remove),
        )
}
