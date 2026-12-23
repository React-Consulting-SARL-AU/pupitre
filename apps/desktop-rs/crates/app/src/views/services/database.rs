use std::time::SystemTime;

use contract::schema::FsListResultEntriesItem;
use gpui::{AnyElement, App, ElementId, Entity, IntoElement, ParentElement, Styled, Window, div};
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, ConfirmButton, IconName, Inset, Label, Panel,
    Section, SkeletonRows, TypeExt, WaitingLine,
};

use crate::format::{since, weight};
use crate::i18n::{fill, locale, t};
use crate::stores::load::Load;
use crate::views::scaffold::refused;
use crate::views::services::databases::{databases, outdated};
use crate::views::services::store::{DatabaseOutcome, ServiceDetail, ServicesStore, engine_of};

fn dump_row(dump: &FsListResultEntriesItem, store: &Entity<ServicesStore>, cx: &App) -> AnyElement {
    let strings = t(cx);
    let words = &strings.services;
    let colors = cx.theme().colors;
    let locale = locale(cx);
    let database = store.read(cx).database_of_file(&dump.name, cx);
    let modified = chrono::DateTime::parse_from_rfc3339(&dump.modified_at)
        .map(|at| since(locale, SystemTime::from(at), SystemTime::now()))
        .unwrap_or_else(|_| dump.modified_at.clone());
    let busy = store.read(cx).database_busy();
    let facts = format!(
        "{} · {modified} · {}",
        weight(locale, dump.size_bytes),
        fill(words.dumps_feeds, &[("database", &database)])
    );
    let (restorer, remover, saver) = (store.clone(), store.clone(), store.clone());
    let (restored, removed, saved) = (dump.name.clone(), dump.name.clone(), dump.name.clone());

    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_4()
        .px_3()
        .py_2()
        .child(
            div()
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .truncate()
                        .font_data()
                        .text_small()
                        .text_color(colors.ink)
                        .child(dump.name.clone()),
                )
                .child(
                    div()
                        .font_data()
                        .text_caption()
                        .text_color(colors.ink_3)
                        .child(facts),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    Button::new(
                        ElementId::Name(format!("dump-save-{}", dump.name).into()),
                        words.dumps_download,
                    )
                    .icon(IconName::HardDriveDownload)
                    .size(ButtonSize::Sm)
                    .on_click(move |_, _, cx| {
                        saver.update(cx, |store, cx| store.download_file(&saved, cx));
                    }),
                )
                .child(
                    ConfirmButton::new(
                        format!("dump-restore-{}", dump.name),
                        words.dumps_restore,
                        fill(words.dumps_restore_question, &[("database", &database)]),
                        words.dumps_restore,
                        strings.common.cancel,
                    )
                    .icon(IconName::RotateCcw)
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Default)
                    .disabled(busy)
                    .on_confirm(move |_, cx| {
                        restorer.update(cx, |store, cx| store.import(Some(&restored), cx));
                    }),
                )
                .child(
                    ConfirmButton::new(
                        format!("dump-remove-{}", dump.name),
                        words.dumps_remove,
                        fill(words.dumps_remove_question, &[("name", &dump.name)]),
                        words.dumps_remove,
                        strings.common.cancel,
                    )
                    .icon(IconName::Trash2)
                    .size(ButtonSize::Sm)
                    .disabled(busy)
                    .on_confirm(move |_, cx| {
                        remover.update(cx, |store, cx| store.remove_dump(&removed, cx));
                    }),
                ),
        )
        .into_any_element()
}

fn outcome(held: &DatabaseOutcome, store: &Entity<ServicesStore>, cx: &App) -> AnyElement {
    let words = &t(cx).services;
    let colors = cx.theme().colors;
    let (title, lines) = match held {
        DatabaseOutcome::Dump { path, bytes } => (
            words.database_outcome_dump,
            vec![format!("{path} · {}", weight(locale(cx), *bytes))],
        ),
        DatabaseOutcome::Import { imported } => (words.database_outcome_import, imported.clone()),
    };
    let body: AnyElement = if lines.is_empty() {
        div()
            .mt_1()
            .text_small()
            .text_color(colors.ink_3)
            .child(words.database_empty)
            .into_any_element()
    } else {
        div()
            .mt_1()
            .flex()
            .flex_col()
            .gap_1()
            .font_data()
            .text_small()
            .text_color(colors.ink_2)
            .children(lines)
            .into_any_element()
    };

    let download = matches!(held, DatabaseOutcome::Dump { .. }).then(|| {
        let downloader = store.clone();

        div().mt_3().child(
            Button::new("dump-download", words.dump_download)
                .icon(IconName::HardDriveDownload)
                .size(ButtonSize::Sm)
                .loading(store.read(cx).is_busy("dump.download"))
                .on_click(move |_, _, cx| {
                    downloader.update(cx, |store, cx| store.download_dump(cx));
                }),
        )
    });

    Panel::new()
        .inset(Inset::Sm)
        .child(Label::new(title))
        .child(body)
        .children(download)
        .into_any_element()
}

/// Electron's `ServiceDatabase`: export and import on the engine, and the dumps its folder holds.
pub fn database(
    detail: &ServiceDetail,
    store: &Entity<ServicesStore>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    if engine_of(&detail.id).is_none() {
        return Vec::new();
    }

    let listed = store.read(cx).lists_databases(cx);
    let list = listed.then(|| databases(detail, store, window, cx));

    let words = &t(cx).services;
    let held = store.read(cx);
    let (dumper, importer, reader) = (store.clone(), store.clone(), store.clone());
    let (opener, sender) = (store.clone(), store.clone());

    let engine_wide = [
        (!listed).then(|| {
            Button::new("database-shell", words.database_shell)
                .icon(IconName::SquareTerminal)
                .size(ButtonSize::Sm)
                .hint(words.database_shell_hint)
                .loading(held.is_busy("db.shell"))
                .on_click(move |_, _, cx| opener.update(cx, |store, cx| store.shell(None, cx)))
        }),
        (!listed).then(|| {
            Button::new("database-dump", words.database_dump)
                .icon(IconName::Download)
                .size(ButtonSize::Sm)
                .loading(held.is_busy("db.dump"))
                .on_click(move |_, _, cx| dumper.update(cx, |store, cx| store.dump(cx)))
        }),
    ];

    let gestures = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .children(engine_wide.into_iter().flatten())
        .child(
            Button::new("database-import", words.database_import)
                .icon(IconName::Upload)
                .size(ButtonSize::Sm)
                .loading(held.is_busy("db.import"))
                .on_click(move |_, _, cx| importer.update(cx, |store, cx| store.import(None, cx))),
        )
        .child(
            Button::new("database-import-local", words.dump_import)
                .icon(IconName::HardDriveUpload)
                .size(ButtonSize::Sm)
                .hint(words.dump_import_help)
                .on_click(move |_, _, cx| {
                    sender.update(cx, |store, cx| store.import_from_computer(cx));
                }),
        );

    let importing = (!held.imports.is_empty()).then(|| {
        let names: Vec<&str> = held.imports.iter().map(|one| one.name.as_str()).collect();

        WaitingLine::new(
            "dumps-importing",
            format!("{} · {}", words.dump_importing, names.join(", ")),
        )
    });

    let title = if listed {
        words.imports_title
    } else {
        words.database_title
    };
    let engine = Section::new(title)
        .children((!listed).then(|| outdated(cx)))
        .child(gestures)
        .children(importing)
        .children(held.database.as_ref().map(|held| outcome(held, store, cx)));

    let listing = match &held.dumps {
        None => None,
        Some(Load::Loading) => {
            Some(SkeletonRows::new("dumps-reading", words.dumps_title, 2).into_any_element())
        }
        Some(Load::Refused(error)) => Some(refused("dumps-refused", error, cx).into_any_element()),
        Some(Load::Ready(dumps)) if dumps.is_empty() => Some(
            div()
                .text_small()
                .text_color(cx.theme().colors.ink_3)
                .child(words.dumps_none)
                .into_any_element(),
        ),
        Some(Load::Ready(dumps)) => Some(
            Panel::new()
                .list()
                .children(dumps.iter().map(|dump| dump_row(dump, store, cx)))
                .into_any_element(),
        ),
    };
    let dumps_listed = held.dumps.is_some();

    let dumps = Section::new(words.dumps_title)
        .action(
            Button::new(
                "dumps-read",
                if dumps_listed {
                    words.dumps_reread
                } else {
                    words.dumps_read
                },
            )
            .icon(if dumps_listed {
                IconName::RefreshCw
            } else {
                IconName::List
            })
            .size(ButtonSize::Sm)
            .loading(held.is_busy("fs.list"))
            .on_click(move |_, _, cx| reader.update(cx, |store, cx| store.read_dumps(cx))),
        )
        .children(listing);

    list.into_iter()
        .chain([engine.into_any_element(), dumps.into_any_element()])
        .collect()
}
