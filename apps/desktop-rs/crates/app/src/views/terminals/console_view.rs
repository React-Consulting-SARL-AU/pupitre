use contract::{Pkgmgr, Project};
use gpui::{
    AnyElement, App, IntoElement, ParentElement, Styled, Window, div, prelude::FluentBuilder,
};
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, CheckLine, IconButton, IconName, TypeExt,
    WaitingLine,
};

use crate::i18n::{fill, t};
use crate::views::scaffold::said;
use crate::views::terminals::console::{ConsoleState, ConsoleTarget, Consoles};
use crate::views::terminals::menu::terminal_menu;
use crate::views::terminals::search_bar::search_bar;
use crate::views::terminals::store::Terminals;
use crate::views::terminals::tabs::chord;

/// A project's Console tab: its main process's window first, the others one button away.
pub fn project_console(
    server: &str,
    project: &Project,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let choices: Vec<String> = project
        .processes
        .iter()
        .filter(|process| process.pkgmgr != Pkgmgr::Service)
        .map(|process| process.id.clone())
        .collect();
    let Some(first) = choices.first().cloned() else {
        return div()
            .p_6()
            .text_small()
            .text_color(cx.theme().colors.ink_3)
            .child(fill(t(cx).project.console_none, &[("name", &project.name)]))
            .into_any_element();
    };
    let consoles = Consoles::get(cx);
    let chosen = consoles
        .read(cx)
        .chosen(server, &project.name)
        .filter(|chosen| choices.iter().any(|choice| choice == chosen))
        .map_or(first, str::to_owned);
    let name = if project.processes.len() > 1 {
        format!("{}/{chosen}", project.name)
    } else {
        project.name.clone()
    };
    let picker = (choices.len() > 1).then(|| {
        div()
            .flex()
            .flex_wrap()
            .min_w_0()
            .items_center()
            .gap_1()
            .children(choices.into_iter().map(|process| {
                let picked = consoles.clone();
                let server = server.to_owned();
                let owner = project.name.clone();
                let variant = if process == chosen {
                    ButtonVariant::Inverse
                } else {
                    ButtonVariant::Discreet
                };

                Button::new(format!("console-pick-{process}"), process.clone())
                    .size(ButtonSize::Sm)
                    .variant(variant)
                    .on_click(move |_, _, cx| {
                        picked.update(cx, |consoles, cx| {
                            consoles.choose(&server, &owner, &process, cx)
                        });
                    })
            }))
            .into_any_element()
    });
    let target = ConsoleTarget {
        server: server.to_owned(),
        project: project.name.clone(),
        process: chosen,
    };

    process_console(target, &name, picker, window, cx)
}

/// The process's own tmux window, live: a full-screen program such as Turbo draws here exactly as in a terminal.
/// `name` is how the header names it: the project, or `project/process` when it runs several.
fn process_console(
    target: ConsoleTarget,
    name: &str,
    picker: Option<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let consoles = Consoles::get(cx);
    let terminals = Terminals::get(cx);
    let id = consoles.update(cx, |consoles, cx| consoles.open(target, cx));
    let tab = consoles.read(cx).tab(&id).cloned();
    let view = tab.as_ref().map(|tab| tab.read(cx).view().clone());
    let searching = terminals.read(cx).search_open(&id);
    let search = view
        .as_ref()
        .filter(|_| searching)
        .and_then(|view| search_bar(view, &terminals, window, cx));
    let stage = tab.as_ref().map(|tab| {
        let painted = div()
            .size_full()
            .px_2()
            .py_1()
            .child(tab.read(cx).view().clone())
            .into_any_element();

        terminal_menu(&id, tab, &terminals, painted, cx)
    });
    let strings = t(cx);
    let words = &strings.project;
    let colors = cx.theme().colors;
    let held = consoles.read(cx);
    let state = held.state(&id).cloned();
    let input = held.input(&id);
    let at_bottom = view.as_ref().is_none_or(|view| view.read(cx).at_bottom());
    let toggler = consoles.clone();
    let input_id = id.clone();
    let searcher = terminals.clone();
    let search_view = view.clone();
    let search_id = id.clone();
    let copy_view = view.clone();
    let clear_tab = tab.clone();
    let journal = match &state {
        Some(ConsoleState::Journal(why)) if why.code() == "unknown_command" => {
            let (message, fix) = said(strings, why);

            Some(fix.map_or_else(|| message.to_string(), |fix| format!("{message} {fix}")))
        }
        Some(ConsoleState::Journal(_)) => Some(fill(words.console_stopped, &[("name", name)])),
        _ => None,
    };
    let overlay = match &state {
        Some(ConsoleState::Opening) => Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .p_4()
                .child(WaitingLine::new(
                    format!("console-opening-{id}"),
                    fill(words.console_opening, &[("name", name)]),
                ))
                .into_any_element(),
        ),
        Some(ConsoleState::Failed(error)) => {
            let retrier = consoles.clone();
            let retry_id = id.clone();

            Some(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(colors.sunken)
                    .p_6()
                    .child(
                        div()
                            .w_full()
                            .max_w_96()
                            .child(
                                crate::views::scaffold::refused(
                                    format!("console-refused-{id}"),
                                    error,
                                    cx,
                                )
                                .retry(strings.common.retry, move |_, cx| {
                                    retrier.update(cx, |consoles, cx| {
                                        consoles.retry(&retry_id, cx)
                                    });
                                }),
                            ),
                    )
                    .into_any_element(),
            )
        }
        _ => None,
    };
    let bottom = view
        .clone()
        .filter(|_| !at_bottom && state != Some(ConsoleState::Opening))
        .map(|view| {
            div().absolute().right_4().bottom_3().child(
                IconButton::new(
                    format!("console-bottom-{id}"),
                    IconName::ArrowDown,
                    strings.terminals.scroll_to_bottom,
                )
                .glyph(13.)
                .on_click(move |_, _, cx| view.update(cx, |view, cx| view.scroll_to_bottom(cx))),
            )
        });

    div()
        .flex()
        .flex_col()
        .size_full()
        .child(
            div()
                .flex()
                .flex_wrap()
                .flex_none()
                .items_center()
                .gap_3()
                .border_b_1()
                .border_color(colors.line)
                .px_4()
                .py_2()
                .child(
                    div()
                        .font_data()
                        .text_small()
                        .text_color(colors.ink_3)
                        .child(fill(words.console_label, &[("name", name)])),
                )
                .children(picker)
                .child(
                    CheckLine::new(format!("console-input-{id}"), words.console_input, input)
                        .small()
                        .disabled(state != Some(ConsoleState::Live))
                        .on_change(move |allowed, _, cx| {
                            toggler.update(cx, |consoles, cx| {
                                consoles.set_input(&input_id, allowed, cx)
                            });
                        }),
                )
                .child(
                    div()
                        .ml_auto()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            IconButton::new(
                                format!("console-search-{id}"),
                                IconName::Search,
                                fill(strings.terminals.search_open, &[("chord", chord())]),
                            )
                            .variant(ButtonVariant::Discreet)
                            .glyph(12.)
                            .toggled(searching)
                            .on_click(move |_, _, cx| {
                                if let Some(view) = search_view.clone() {
                                    searcher.update(cx, |store, cx| {
                                        store.toggle_search(&search_id, view, cx);
                                    });
                                }
                            }),
                        )
                        .child(
                            Button::new(format!("console-copy-{id}"), words.console_copy_all)
                                .icon(IconName::Copy)
                                .size(ButtonSize::Sm)
                                .hint(words.console_copy_all_hint)
                                .on_click(move |_, _, cx| {
                                    if let Some(view) = &copy_view {
                                        let text = view.read(cx).screen().text();

                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                            text,
                                        ));
                                    }
                                }),
                        )
                        .child(
                            Button::new(format!("console-clear-{id}"), words.console_clear)
                                .icon(IconName::Eraser)
                                .size(ButtonSize::Sm)
                                .hint(words.console_clear_hint)
                                .on_click(move |_, _, cx| {
                                    if let Some(tab) = &clear_tab {
                                        tab.update(cx, |tab, cx| tab.clear(cx));
                                    }
                                }),
                        ),
                ),
        )
        .when_some(journal, |console, note| {
            console.child(
                div()
                    .border_b_1()
                    .border_color(colors.line)
                    .px_4()
                    .py_2()
                    .text_caption()
                    .text_color(colors.ink_3)
                    .child(note),
            )
        })
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .bg(colors.sunken)
                .children(stage)
                .children(search)
                .children(bottom)
                .children(overlay),
        )
        .into_any_element()
}
