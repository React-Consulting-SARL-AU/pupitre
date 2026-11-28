use contract::schema::FsListResultEntriesItem as Entry;
use gpui::{
    AnyElement, Context, ExternalPaths, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, Window, div, prelude::FluentBuilder, relative,
};
use ui::scale::u;
use ui::tokens::RADIUS_MD;
use ui::{
    ActiveTheme, ButtonVariant, CheckLine, EmptyState, ErrorNotice, IconButton, IconName,
    RadioGroup, RadioOption, SkeletonRows, TypeExt, VirtualList, WaitingLine,
};

use crate::i18n::{fill, locale, t};
use crate::views::files::browser::{FileBrowser, Gesture, Kind};
use crate::views::files::create_dialog::create_dialog;
use crate::views::files::paths::{Sort, concealed, crumbs, sorted, under};
use crate::views::files::row::{Row, row};
use crate::views::files::store::Listing;
use crate::views::files::trail::{root_label, trail};

/// The agent stops a listing here, as `FILE_LIST_LIMIT` says.
const LIST_LIMIT: usize = 1000;
/// Below this window width the list is too narrow for a date beside a name: the name keeps the room.
const DATED_FROM: f32 = 1200.;

fn header(browser: &FileBrowser, cx: &mut Context<FileBrowser>) -> impl IntoElement {
    let words = &t(cx).files;
    let held = browser.files.read(cx);
    let path = held.listing.path().unwrap_or_default().to_owned();
    let root = held.root.clone().unwrap_or_default();
    let read = matches!(held.listing, Listing::Read { .. });
    let (sort, hidden) = (held.sort, held.hidden);
    let files = browser.files.clone();
    let shown = files.clone();
    let reread = files.clone();
    let folder = path.clone();

    let order = RadioGroup::segmented("files-sort", words.sort_label, sort.slug())
        .option(RadioOption::new(Sort::Name.slug(), words.sort_name))
        .option(RadioOption::new(Sort::Date.slug(), words.sort_date))
        .on_change(move |slug, _, cx| {
            if let Some(sort) = Sort::parse(slug) {
                files.update(cx, |files, cx| files.set_sort(sort, cx));
            }
        });

    let create = |id: &'static str, icon: IconName, label: &'static str, kind: Kind| {
        IconButton::new(id, icon, label)
            .disabled(!read)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.ask(Gesture::Creating(kind), "", window, cx);
            }))
    };

    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(trail(&root, &path, browser.files.clone(), cx))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(order)
                        .child(
                            CheckLine::new("files-hidden", words.hidden_short, hidden)
                                .small()
                                .on_change(move |hidden, _, cx| {
                                    shown.update(cx, |files, cx| files.set_hidden(hidden, cx));
                                }),
                        )
                        .child(
                            IconButton::new("files-refresh", IconName::RefreshCw, words.refresh)
                                .variant(ButtonVariant::Discreet)
                                .glyph(12.)
                                .on_click(move |_, _, cx| {
                                    reread.update(cx, |files, cx| files.refresh(cx).detach());
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(create(
                            "files-new-file",
                            IconName::FilePlus,
                            words.new_file_title,
                            Kind::File,
                        ))
                        .child(create(
                            "files-new-folder",
                            IconName::FolderPlus,
                            words.new_folder_title,
                            Kind::Folder,
                        ))
                        .child(
                            IconButton::new(
                                "files-upload",
                                IconName::Upload,
                                t(cx).transfers.upload,
                            )
                            .disabled(!read)
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.upload(folder.clone(), cx);
                                },
                            )),
                        ),
                ),
        )
}

fn rows(
    browser: &FileBrowser,
    entries: Vec<Entry>,
    folder: &str,
    cx: &mut Context<FileBrowser>,
) -> AnyElement {
    let held = browser.files.read(cx);
    let selected = held.preview.path().map(str::to_owned);
    let removal = held
        .removal
        .as_ref()
        .map(|removal| (removal.path.clone(), removal.problem.said(t(cx))));
    let gesture = browser.gesture.clone();
    let naming = browser.naming.as_ref().map(|naming| {
        (
            naming.input.clone(),
            naming.refusal.as_ref().map(|refusal| refusal.said(t(cx)).0),
        )
    });
    let entity = cx.entity();
    let folder = folder.to_owned();
    let count = entries.len();

    VirtualList::new("files-entries", count, move |range, window, cx| {
        let dated = window.viewport_size().width >= ui::scale::on(DATED_FROM, window);

        range
            .filter_map(|at| {
                let entry = entries.get(at)?;
                let full = under(&folder, &entry.name);
                let renaming = gesture.as_ref() == Some(&Gesture::Renaming(full.clone()));

                Some(row(
                    Row {
                        entry,
                        selected: selected.as_deref() == Some(full.as_str()),
                        naming: naming.as_ref().filter(|_| renaming),
                        removing: gesture.as_ref() == Some(&Gesture::Removing(full.clone())),
                        refusal: removal
                            .as_ref()
                            .filter(|(path, _)| *path == full)
                            .map(|(_, said)| said.clone()),
                        full,
                        first: at == 0,
                        dated,
                    },
                    &entity,
                    window,
                    cx,
                ))
            })
            .collect()
    })
    .into_any_element()
}

fn body(browser: &FileBrowser, cx: &mut Context<FileBrowser>) -> AnyElement {
    let words = &t(cx).files;
    let held = browser.files.read(cx);

    match &held.listing {
        Listing::Idle | Listing::Reading { .. } => div()
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .child(WaitingLine::new("files-reading", words.list_reading))
            .child(SkeletonRows::new("files-skeleton", words.list_reading, 4).framed(false))
            .into_any_element(),
        Listing::Failed { path, problem } => {
            let (message, fix) = problem.said(t(cx));
            let files = browser.files.clone();
            let path = path.clone();

            div()
                .p_3()
                .child(
                    ErrorNotice::new("files-list-failed", message)
                        .fix(fix)
                        .retry(t(cx).common.retry, move |_, cx| {
                            files.update(cx, |files, cx| files.browse(path.clone(), cx));
                        }),
                )
                .into_any_element()
        }
        Listing::Read { path, entries, .. } => {
            let shown: Vec<Entry> = sorted(entries, held.sort, held.hidden)
                .into_iter()
                .cloned()
                .collect();
            let hidden = if held.hidden { 0 } else { concealed(entries) };

            if shown.is_empty() {
                let empty = EmptyState::new(words.list_empty).icon(IconName::FolderOpen);
                let empty = if hidden > 0 {
                    empty.detail(locale(cx).plural(words.list_concealed, hidden))
                } else {
                    empty
                };

                return empty.into_any_element();
            }

            let path = path.clone();

            rows(browser, shown, &path, cx)
        }
    }
}

fn footer(browser: &FileBrowser, cx: &mut Context<FileBrowser>) -> Option<impl IntoElement> {
    let words = &t(cx).files;
    let held = browser.files.read(cx);
    let Listing::Read {
        entries, truncated, ..
    } = &held.listing
    else {
        return None;
    };

    let hidden = if held.hidden { 0 } else { concealed(entries) };
    let shown = entries.len() - hidden;
    let mut said = if *truncated {
        fill(words.list_truncated, &[("limit", &LIST_LIMIT.to_string())])
    } else {
        locale(cx).plural(words.list_count, shown)
    };

    if hidden > 0 {
        said = format!(
            "{said} · {}",
            locale(cx).plural(words.list_concealed, hidden)
        );
    }

    Some(
        div()
            .font_data()
            .text_caption()
            .text_color(cx.theme().colors.ink_3)
            .child(said),
    )
}

/// The folder: its trail, its order and switches, its entries, a drop zone for files from this computer.
pub fn list(browser: &FileBrowser, _: &mut Window, cx: &mut Context<FileBrowser>) -> AnyElement {
    let colors = cx.theme().colors;
    let held = browser.files.read(cx);
    let problem = held.problem.as_ref().map(|problem| problem.said(t(cx)));
    let folder = held
        .listing
        .path()
        .map(|path| {
            crumbs(path)
                .last()
                .map_or_else(|| root_label("", cx), |name| (*name).to_owned().into())
        })
        .unwrap_or_default();
    let readable = matches!(held.listing, Listing::Read { .. });
    let dropping = browser.dropping;

    let notice = problem.map(|(message, fix)| {
        let files = browser.files.clone();

        ErrorNotice::new("files-problem", message).fix(fix).dismiss(
            t(cx).common.hide,
            move |_, cx| {
                files.update(cx, |files, cx| files.dismiss(cx));
            },
        )
    });

    let veil = dropping.then(|| {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .bg(colors.surface.opacity(0.9))
            .text_control()
            .text_color(colors.ink)
            .child(SharedString::from(fill(
                t(cx).transfers.drop,
                &[("folder", &folder)],
            )))
    });

    let zone = div()
        .id("files-drop-zone")
        .relative()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .rounded(u(RADIUS_MD))
        .border_1()
        .border_color(if dropping {
            colors.line_strong
        } else {
            colors.line
        })
        .when(dropping, |zone| zone.border_dashed())
        .bg(colors.surface)
        .debug_selector(|| "files-list".to_owned())
        .when(readable, |zone| {
            zone.on_drag_move::<ExternalPaths>(cx.listener(|this, _, _, cx| {
                if !this.dropping {
                    this.dropping = true;
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.dropped(paths, cx)))
        })
        .child(body(browser, cx))
        .children(veil);

    div()
        .flex()
        .flex_col()
        .gap_3()
        .size_full()
        .min_h_0()
        .line_height(relative(1.4))
        .child(header(browser, cx))
        .children(notice)
        .child(zone)
        .children(footer(browser, cx))
        .children(create_dialog(browser, cx))
        .into_any_element()
}
