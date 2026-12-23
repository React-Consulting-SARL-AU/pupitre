use std::time::SystemTime;

use contract::schema::{FsListResultEntriesItem as Entry, FsStatResultKind as Kind};
use gpui::{
    AnyElement, App, Entity, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, relative,
};
use gpui_base::input::InputState;
use terminal::run::TabKind;
use ui::scale::u;
use ui::{
    ActiveTheme, ButtonVariant, ConfirmDialog, ContextMenu, Icon, IconButton, IconName, Menu,
    MenuItem, MenuTrigger, StatusDot, StatusShape, TextField, Tone, TypeExt, with_tooltip,
};

use crate::format::{since, weight};
use crate::i18n::{fill, locale, t};
use crate::views::files::browser::{FileBrowser, Gesture};
use crate::views::files::paths::{name_of, within};
use crate::views::terminals::Terminals;

pub struct Row<'a> {
    pub entry: &'a Entry,
    pub full: String,
    pub selected: bool,
    pub naming: Option<&'a (Entity<InputState>, Option<SharedString>)>,
    /// Its deletion waits for the owner's confirmation.
    pub asked: bool,
    /// Its deletion runs on the server.
    pub going: bool,
    pub first: bool,
    pub dated: bool,
}

fn icon(kind: Kind) -> IconName {
    match kind {
        Kind::Dir => IconName::Folder,
        Kind::File => IconName::File,
        Kind::Link => IconName::Link2,
        Kind::Special => IconName::FileCog,
    }
}

/// What can be done to an entry; a pipe, socket or device would make a read wait forever.
fn actions(entry: &Entry, cx: &App) -> Vec<MenuItem> {
    let words = &t(cx).files;
    let rename = MenuItem::new("rename", words.menu_rename).icon(IconName::Pencil);
    let remove = MenuItem::new("remove", words.menu_remove)
        .icon(IconName::Trash2)
        .parted(true);

    if entry.kind == Kind::Special {
        return vec![rename, remove];
    }

    let folder = entry.kind == Kind::Dir;
    let open = if folder {
        IconName::FolderOpen
    } else {
        IconName::FileText
    };
    let terminal = folder
        .then(|| MenuItem::new("terminal", words.menu_terminal).icon(IconName::SquareTerminal));

    [MenuItem::new("open", words.menu_open).icon(open)]
        .into_iter()
        .chain(terminal)
        .chain([
            MenuItem::new("download", words.menu_download).icon(IconName::Download),
            rename,
            MenuItem::new("copy", words.menu_copy).icon(IconName::Copy),
            remove,
        ])
        .collect()
}

fn act(
    browser: &Entity<FileBrowser>,
    entry: &Entry,
    full: &str,
    action: &str,
    window: &mut gpui::Window,
    cx: &mut App,
) {
    let folder = entry.kind == Kind::Dir;
    let full = full.to_owned();

    browser.update(cx, |browser, cx| match action {
        "open" if folder => browser.files.update(cx, |files, cx| files.browse(full, cx)),
        "open" => browser.files.update(cx, |files, cx| files.show(full, cx)),
        "download" => browser.download(full, folder, cx),
        "rename" => {
            let name = name_of(&full).to_owned();

            browser.ask(Gesture::Renaming(full), &name, window, cx);
        }
        "copy" => {
            let absolute = browser
                .files
                .read(cx)
                .work_root
                .as_ref()
                .map(|root| crate::views::files::paths::absolute_of(root, &full));

            if let Some(absolute) = absolute {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(absolute));
            }
        }
        "remove" => browser.ask(Gesture::Removing(full), "", window, cx),
        "terminal" => {
            let root = browser.files.read(cx).root.clone();

            if let Some(dir) = root.and_then(|root| within(&root, &full)) {
                Terminals::get(cx).update(cx, |terminals, cx| {
                    terminals.open(None, TabKind::Shell, Some(dir), cx);
                });
            }
        }
        _ => {}
    });
}

fn modified(stamp: &str, cx: &App) -> String {
    chrono::DateTime::parse_from_rfc3339(stamp).map_or_else(
        |_| stamp.to_owned(),
        |moment| since(locale(cx), SystemTime::from(moment), SystemTime::now()),
    )
}

fn rename_field(
    browser: &Entity<FileBrowser>,
    naming: &(Entity<InputState>, Option<SharedString>),
    name: &str,
    cx: &App,
) -> AnyElement {
    let words = &t(cx).files;
    let colors = cx.theme().colors;
    let (input, refusal) = naming;
    let ready = browser.read(cx).wanted(cx).is_some();
    let (submit, cancel, escape) = (browser.clone(), browser.clone(), browser.clone());

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_1()
        .px_2()
        .py(u(6.))
        .on_key_down(move |event: &KeyDownEvent, _, cx| {
            if event.keystroke.key == "escape" {
                escape.update(cx, |browser, cx| browser.cancel(cx));
                cx.stop_propagation();
            }
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(6.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(TextField::line(input).wrong(refusal.is_some())),
                )
                .child(
                    IconButton::new(
                        "files-rename-confirm",
                        IconName::Check,
                        words.rename_confirm,
                    )
                    .glyph(12.)
                    .disabled(!ready)
                    .on_click(move |_, _, cx| {
                        submit.update(cx, |browser, cx| browser.submit(cx));
                    }),
                )
                .child(
                    IconButton::new(
                        "files-rename-cancel",
                        IconName::X,
                        fill(words.rename_label, &[("name", name)]),
                    )
                    .variant(ButtonVariant::Discreet)
                    .glyph(12.)
                    .on_click(move |_, _, cx| {
                        cancel.update(cx, |browser, cx| browser.cancel(cx));
                    }),
                ),
        )
        .children(refusal.clone().map(|refusal| {
            div()
                .text_small()
                .line_height(relative(1.625))
                .text_color(colors.danger)
                .child(refusal)
        }))
        .into_any_element()
}

fn remove_confirm(browser: &Entity<FileBrowser>, row: &Row, cx: &App) -> AnyElement {
    let words = &t(cx).files;
    let name = row.entry.name.as_str();
    let folder = row.entry.kind == Kind::Dir;
    let (question, confirm) = if folder {
        (
            fill(words.remove_folder_question, &[("name", name)]),
            words.remove_confirm_all,
        )
    } else {
        (
            fill(words.remove_question, &[("name", name)]),
            words.remove_confirm,
        )
    };
    let (removing, cancelling) = (browser.clone(), browser.clone());
    let full = row.full.clone();

    ConfirmDialog::new(
        SharedString::from(format!("files-remove-{}", row.full)),
        fill(words.remove_title, &[("name", name)]),
        question,
        confirm,
        t(cx).common.cancel,
        true,
    )
    .on_confirm(move |_, cx| {
        removing.update(cx, |browser, cx| browser.remove(full.clone(), folder, cx));
    })
    .on_cancel(move |_, cx| {
        cancelling.update(cx, |browser, cx| browser.cancel(cx));
    })
    .into_any_element()
}

fn removing(said: &'static str, cx: &App) -> impl IntoElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(u(6.))
        .text_caption()
        .text_color(cx.theme().colors.ink_3)
        .child(StatusDot::new(StatusShape::Breathing, Tone::Neutral).size(8.))
        .child(said)
}

/// One entry: its kind, name, weight and age; a press opens it, the menu acts on it.
pub fn row(
    row: Row,
    browser: &Entity<FileBrowser>,
    window: &mut gpui::Window,
    cx: &mut App,
) -> AnyElement {
    let words = &t(cx).files;
    let colors = cx.theme().colors;
    let entry = row.entry;
    let folder = entry.kind == Kind::Dir;
    let special = entry.kind == Kind::Special;
    let id = SharedString::from(format!("files-entry-{}", row.full));
    let label = match entry.kind {
        _ if row.going => words.row_removing.to_owned(),
        Kind::Special => fill(words.menu_label, &[("name", &entry.name)]),
        Kind::Dir => fill(words.row_enter, &[("name", &entry.name)]),
        _ => fill(words.row_show, &[("name", &entry.name)]),
    };

    let opener = {
        let browser = browser.clone();
        let full = row.full.clone();

        move |_: &gpui::ClickEvent, _: &mut gpui::Window, cx: &mut App| {
            let full = full.clone();

            browser.update(cx, |browser, cx| {
                browser.files.update(cx, |files, cx| {
                    if folder {
                        files.browse(full, cx);
                    } else {
                        files.show(full, cx);
                    }
                });
            });
        }
    };

    let button = div()
        .id(id.clone())
        .flex()
        .w_full()
        .min_w_0()
        .h(u(36.))
        .items_center()
        .gap(u(10.))
        .px_3()
        .when(!row.going, |button| {
            button
                .cursor_pointer()
                .hover(|style| style.bg(colors.raised))
        })
        .when(!special && !row.going, |button| button.on_click(opener))
        .child(Icon::new(icon(entry.kind), colors.ink_3))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_data()
                .text_small()
                .text_color(if row.going { colors.ink_4 } else { colors.ink })
                .child(entry.name.clone()),
        )
        .when(row.going, |button| {
            button.child(removing(words.row_removing, cx))
        })
        .when(!row.going, |button| {
            button.child(
                div()
                    .min_w(u(64.))
                    .flex_none()
                    .whitespace_nowrap()
                    .text_right()
                    .font_data()
                    .text_caption()
                    .text_color(colors.ink_3)
                    .child(if folder {
                        String::new()
                    } else {
                        weight(locale(cx), entry.size_bytes)
                    }),
            )
        })
        .when(row.dated && !row.going, |button| {
            button.child(
                div()
                    .min_w(u(80.))
                    .flex_none()
                    .whitespace_nowrap()
                    .text_right()
                    .font_data()
                    .text_caption()
                    .text_color(colors.ink_3)
                    .child(modified(&entry.modified_at, cx)),
            )
        });
    let button = with_tooltip(button, &id.into(), label.into(), window, cx);

    if row.going {
        return div()
            .flex()
            .w_full()
            .when(!row.first, |line| {
                line.border_t_1().border_color(colors.line)
            })
            .debug_selector(|| format!("files-going-{}", entry.name))
            .child(button)
            .into_any_element();
    }

    let pick = |browser: Entity<FileBrowser>, entry: Entry, full: String| {
        move |action: &SharedString, window: &mut gpui::Window, cx: &mut App| {
            act(&browser, &entry, &full, action, window, cx);
        }
    };

    let mut menu = Menu::new(
        SharedString::from(format!("files-menu-{}", row.full)),
        fill(words.menu_label, &[("name", &entry.name)]),
        MenuTrigger::Icon(IconName::Ellipsis),
    )
    .on_pick(pick(browser.clone(), entry.clone(), row.full.clone()));
    let mut context = ContextMenu::new(
        SharedString::from(format!("files-context-{}", row.full)),
        button,
    )
    .on_pick(pick(browser.clone(), entry.clone(), row.full.clone()));

    for item in actions(entry, cx) {
        menu = menu.item(item);
    }

    for item in actions(entry, cx) {
        context = context.item(item);
    }

    let line = match row.naming {
        Some(naming) => rename_field(browser, naming, &entry.name, cx),
        None => div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(context)
            .into_any_element(),
    };

    div()
        .flex()
        .flex_col()
        .w_full()
        .when(row.selected, |row| row.bg(colors.raised))
        .when(!row.first, |line| {
            line.border_t_1().border_color(colors.line)
        })
        .debug_selector(|| format!("files-row-{}", entry.name))
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .pr(u(6.))
                .child(line)
                .child(menu),
        )
        .when(row.asked, |line| {
            line.child(remove_confirm(browser, &row, cx))
        })
        .into_any_element()
}
