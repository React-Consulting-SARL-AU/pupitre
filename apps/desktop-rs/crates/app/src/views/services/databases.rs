use contract::ServiceState;
use contract::schema::DbListResultDatabasesItem as Database;
use gpui::{
    AnyElement, App, ElementId, Entity, IntoElement, ParentElement, Styled, Window, div,
    prelude::FluentBuilder,
};
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Callout, CalloutTone, Dialog, EmptyState,
    IconName, Panel, Section, SkeletonRows, TypeExt,
};

use crate::format::weight;
use crate::i18n::{Locale, fill, locale, t};
use crate::stores::load::Load;
use crate::stores::servers::Servers;
use crate::views::scaffold::{filter_field, refused};
use crate::views::services::store::{Doing, ServiceDetail, ServicesStore, exportable};

/// Past this many rows the list is searched rather than read.
const LONG_LIST: usize = 8;
const MONGODB: &str = "db.mongodb";

fn held(module: &str, database: &Database, locale: Locale) -> Option<String> {
    let words = &locale.strings().services;
    let counted = if module == MONGODB {
        words.database_collections
    } else {
        words.database_tables
    };

    database
        .tables
        .map(|tables| locale.plural(counted, tables as usize))
}

/// `46 MB · 31 tables`, on its row and in the dialog an AI agent's request opens.
pub fn figures(module: &str, database: &Database, locale: Locale) -> String {
    [
        database.size_bytes.map(|bytes| weight(locale, bytes)),
        held(module, database, locale),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

fn row(module: &str, database: &Database, store: &Entity<ServicesStore>, cx: &App) -> AnyElement {
    let words = &t(cx).services;
    let colors = cx.theme().colors;
    let name = database.name.as_str();
    let named = [("database", name)];
    let doing = store.read(cx).doing(name, cx);
    let safe = exportable(name);
    let says = match doing {
        Some(Doing::Exporting) => words.database_exporting.to_owned(),
        Some(Doing::Deleting) => words.database_deleting.to_owned(),
        Some(Doing::OpeningShell) => words.database_opening.to_owned(),
        None => figures(module, database, locale(cx)),
    };
    let id = |gesture: &str| ElementId::Name(format!("database-{gesture}-{name}").into());
    let (exporter, opener, asker) = (store.clone(), store.clone(), store.clone());
    let (exported, opened, asked) = (name.to_owned(), name.to_owned(), database.clone());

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
                        .child(name.to_owned()),
                )
                .child(
                    div()
                        .font_data()
                        .text_caption()
                        .text_color(colors.ink_3)
                        .child(says),
                )
                .when(!safe, |cell| {
                    cell.child(
                        div()
                            .text_caption()
                            .text_color(colors.ink_3)
                            .child(words.database_unsafe),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .when(safe, |gestures| {
                    gestures
                        .child(
                            Button::new(id("export"), words.database_dump)
                                .icon(IconName::Download)
                                .size(ButtonSize::Sm)
                                .hint(fill(words.database_export_hint, &named))
                                .loading(doing == Some(Doing::Exporting))
                                .disabled(doing.is_some())
                                .on_click(move |_, _, cx| {
                                    exporter.update(cx, |store, cx| {
                                        store.export_database(&exported, cx);
                                    });
                                }),
                        )
                        .child(
                            Button::new(id("shell"), words.database_row_shell)
                                .icon(IconName::SquareTerminal)
                                .size(ButtonSize::Sm)
                                .hint(fill(words.database_row_shell_hint, &named))
                                .loading(doing == Some(Doing::OpeningShell))
                                .disabled(doing.is_some())
                                .on_click(move |_, _, cx| {
                                    opener.update(cx, |store, cx| store.shell(Some(&opened), cx));
                                }),
                        )
                })
                .child(
                    Button::new(id("delete"), words.database_delete)
                        .icon(IconName::Trash2)
                        .size(ButtonSize::Sm)
                        .variant(ButtonVariant::Danger)
                        .hint(fill(words.database_delete_hint, &named))
                        .loading(doing == Some(Doing::Deleting))
                        .disabled(doing.is_some())
                        .on_click(move |_, _, cx| {
                            asker.update(cx, |store, cx| {
                                store.ask_deletion(Some(asked.clone()), cx);
                            });
                        }),
                ),
        )
        .into_any_element()
}

fn close(store: &Entity<ServicesStore>, cx: &mut App) {
    store.update(cx, |store, cx| store.ask_deletion(None, cx));
}

/// Names what goes with the database, and offers the export that is the only way back.
fn deletion(module: &str, store: &Entity<ServicesStore>, cx: &App) -> Option<AnyElement> {
    let strings = t(cx);
    let words = &strings.services;
    let colors = cx.theme().colors;
    let database = store.read(cx).deleting().cloned()?;
    let name = database.name.clone();
    let server = Servers::get(cx)
        .read(cx)
        .server()
        .map(|server| server.name.clone())
        .unwrap_or_default();
    let exporting = store.read(cx).doing(&name, cx) == Some(Doing::Exporting);
    let exported = store.read(cx).exported(&name).map(str::to_owned);
    let holds = match (held(module, &database, locale(cx)), database.size_bytes) {
        (Some(tables), Some(bytes)) => fill(
            words.database_delete_holds,
            &[
                ("database", &name),
                ("tables", &tables),
                ("size", &weight(locale(cx), bytes)),
                ("server", &server),
            ],
        ),
        _ => fill(
            words.database_delete_holds_all,
            &[("database", &name), ("server", &server)],
        ),
    };
    let (closer, canceller) = (store.clone(), store.clone());
    let (exporter, dropper) = (store.clone(), store.clone());
    let (to_export, to_drop) = (name.clone(), name.clone());

    let mut dialog = Dialog::new(
        "database-delete",
        fill(words.database_delete_title, &[("database", &name)]),
        true,
    )
    .on_close(move |_, cx| close(&closer, cx))
    .action(
        Button::new("database-delete-cancel", strings.common.cancel)
            .variant(ButtonVariant::Discreet)
            .on_click(move |_, _, cx| close(&canceller, cx)),
    );

    if exportable(&name) && exported.is_none() {
        dialog = dialog.action(
            Button::new("database-delete-export", words.database_delete_export)
                .icon(IconName::Download)
                .loading(exporting)
                .on_click(move |_, _, cx| {
                    exporter.update(cx, |store, cx| store.export_database(&to_export, cx));
                }),
        );
    }

    let dialog = dialog
        .action(
            Button::new("database-delete-confirm", words.database_delete_confirm)
                .variant(ButtonVariant::Destructive)
                .disabled(exporting)
                .on_click(move |_, _, cx| {
                    dropper.update(cx, |store, cx| store.drop_database(&to_drop, cx));
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .text_control()
                .text_color(colors.ink_2)
                .child(holds)
                .child(words.database_delete_note)
                .children(exported.map(|path| {
                    div()
                        .text_small()
                        .text_color(colors.ink_3)
                        .child(fill(words.database_delete_exported, &[("path", &path)]))
                })),
        )
        .children(
            store
                .read(cx)
                .problem()
                .map(|problem| refused("database-delete-problem", problem, cx)),
        );

    Some(dialog.into_any_element())
}

fn shown(
    module: &str,
    databases: &[Database],
    wanted: &str,
    store: &Entity<ServicesStore>,
    cx: &App,
) -> AnyElement {
    let words = &t(cx).services;

    if databases.is_empty() {
        return Panel::new()
            .child(
                EmptyState::new(words.databases_none)
                    .icon(IconName::Database)
                    .detail(words.databases_none_detail),
            )
            .into_any_element();
    }

    let matching: Vec<AnyElement> = databases
        .iter()
        .filter(|database| database.name.to_lowercase().contains(wanted))
        .map(|database| row(module, database, store, cx))
        .collect();

    if matching.is_empty() {
        return div()
            .text_small()
            .text_color(cx.theme().colors.ink_3)
            .child(words.databases_unmatched)
            .into_any_element();
    }

    Panel::new().list().children(matching).into_any_element()
}

/// The engine's databases, read when the tab opens and after each gesture that moves them.
pub fn databases(
    detail: &ServiceDetail,
    store: &Entity<ServicesStore>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let strings = t(cx);
    let words = &strings.services;
    let module = detail.id.as_str();
    let count = store
        .read(cx)
        .databases()
        .and_then(Load::ready)
        .map(Vec::len);
    let filter = (count.unwrap_or_default() > LONG_LIST).then(|| {
        filter_field(
            ElementId::Name(format!("databases-filter-{module}").into()),
            words.databases_filter,
            window,
            cx,
        )
    });
    let (field, wanted) = filter.map_or((None, String::new()), |(field, wanted)| {
        (Some(field), wanted)
    });

    let held = store.read(cx);
    let (opener, reader, retrier) = (store.clone(), store.clone(), store.clone());
    let body = match held.databases() {
        _ if matches!(detail.state, ServiceState::Stopped | ServiceState::Failed) => Some(
            Panel::new()
                .child(EmptyState::new(fill(
                    words.databases_stopped,
                    &[("name", &detail.name)],
                )))
                .into_any_element(),
        ),
        None | Some(Load::Loading) => Some(
            SkeletonRows::new("databases-reading", words.databases_reading, 3).into_any_element(),
        ),
        Some(Load::Refused(error)) => Some(
            refused("databases-refused", error, cx)
                .retry(strings.common.retry, move |_, cx| {
                    retrier.update(cx, |store, cx| store.read_databases(cx));
                })
                .into_any_element(),
        ),
        Some(Load::Ready(listed)) => Some(shown(module, listed, &wanted, store, cx)),
    };

    let mut section = Section::new(words.databases_title);

    if let Some(count) = count.filter(|count| *count > 0) {
        section = section.aside(
            div()
                .text_caption()
                .text_color(cx.theme().colors.ink_3)
                .child(locale(cx).plural(words.databases_count, count)),
        );
    }

    if let Some(field) = field {
        section = section.action(field);
    }

    section
        .action(
            Button::new("database-shell", words.database_shell)
                .icon(IconName::SquareTerminal)
                .size(ButtonSize::Sm)
                .hint(words.database_shell_hint)
                .loading(held.is_busy("db.shell"))
                .on_click(move |_, _, cx| opener.update(cx, |store, cx| store.shell(None, cx))),
        )
        .action(
            Button::new("databases-read", words.dumps_reread)
                .icon(IconName::RefreshCw)
                .size(ButtonSize::Sm)
                .loading(held.is_listing(cx))
                .on_click(move |_, _, cx| {
                    reader.update(cx, |store, cx| store.read_databases(cx));
                }),
        )
        .children(body)
        .children(deletion(module, store, cx))
        .into_any_element()
}

/// Said instead of the list to an agent that predates it: the page keeps what it could always do.
pub fn outdated(cx: &App) -> AnyElement {
    Callout::new(CalloutTone::Info, t(cx).services.databases_outdated).into_any_element()
}
