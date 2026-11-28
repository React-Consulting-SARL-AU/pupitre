use gpui::{
    AnyElement, App, ElementId, Entity, InteractiveElement, IntoElement, MouseButton,
    ParentElement, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};
use terminal::run::TabKind;
use terminal::shortcuts::chord_label;
use ui::scale::u;
use ui::{
    ActiveTheme, ButtonVariant, ConfirmDialog, IconButton, IconName, Menu, MenuItem, MenuTrigger,
    TextField, TypeExt, with_tooltip_focus,
};

use crate::i18n::{fill, t};
use crate::views::terminals::dot::{agent_dot, kind_icon};
use crate::views::terminals::pane::pane;
use crate::views::terminals::store::{Row, TerminalInfo, Terminals, kind_word};

/// The modifier the Electron app shows in its shortcut hints.
pub fn chord() -> &'static str {
    chord_label(cfg!(target_os = "macos"))
}

/// The catalogue module an agent kind comes from, for its logo.
pub fn module_of(kind: TabKind) -> Option<String> {
    match kind {
        TabKind::Shell => None,
        TabKind::Agent(agent) => Some(format!("ai.{}", agent.as_str())),
    }
}

fn tab_chip(
    info: &TerminalInfo,
    active: bool,
    store: &Entity<Terminals>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let words = &t(cx).terminals;

    if let Some(input) = store.read(cx).renaming(&info.id).cloned() {
        let canceller = store.clone();

        return div()
            .w(u(144.))
            .on_key_down(move |event, _, cx| {
                if event.keystroke.key == "escape" {
                    canceller.update(cx, |store, cx| store.cancel_rename(cx));
                    cx.stop_propagation();
                }
            })
            .child(TextField::line(&input))
            .into_any_element();
    }

    let state = store.read(cx).state(&info.id);
    let focus = store
        .update(cx, |store, cx| store.chip_focus(&info.id, cx))
        .tab_stop(active);
    let keys = store.clone();
    let key_id = info.id.clone();
    let activator = store.clone();
    let closer = store.clone();
    let middle = store.clone();
    let id = info.id.clone();
    let close_id = info.id.clone();
    let middle_id = info.id.clone();
    let close_hint = fill(words.close_tab_hint, &[("chord", chord())]);
    let title_id = ElementId::from(format!("terminal-tab-title-{}", info.id));
    let title = div()
        .id(title_id.clone())
        .flex()
        .max_w(u(192.))
        .items_center()
        .gap_1p5()
        .py_1()
        .pr_1()
        .text_small()
        .cursor_pointer()
        .rounded_sm()
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(|style| style.border_color(colors.ink))
        .on_key_down(move |event, window, cx| {
            let key = event.keystroke.key.as_str();

            keys.update(cx, |store, cx| match key {
                "f2" | "enter" => store.start_rename(&key_id, window, cx),
                _ => store.step_chip(&key_id, key, window, cx),
            });
        })
        .on_click(move |event, window, cx| {
            activator.update(cx, |store, cx| {
                if event.click_count() >= 2 {
                    store.start_rename(&id, window, cx);
                } else {
                    store.activate(&id, cx);
                }
            });
        })
        .when_some(state, |title, state| {
            title.child(agent_dot(
                format!("terminal-tab-state-{}", info.id),
                state,
                t(cx),
            ))
        })
        .child(kind_icon(info.kind, colors.ink_3).size(11.))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .child(info.title.clone()),
        );
    let title = with_tooltip_focus(
        title,
        &title_id,
        words.rename_hint.into(),
        &focus,
        window,
        cx,
    );

    div()
        .id(format!("terminal-tab-{}", info.id))
        .group("terminal-tab")
        .flex()
        .flex_none()
        .items_center()
        .gap_0p5()
        .rounded_sm()
        .border_1()
        .pl_2()
        .pr_0p5()
        .map(|chip| {
            if active {
                chip.debug_selector(|| "terminal-tab-front".to_owned())
                    .border_color(colors.line_strong)
                    .bg(colors.sunken)
                    .text_color(colors.ink)
            } else {
                chip.border_color(gpui::transparent_black())
                    .text_color(colors.ink_3)
                    .hover(|chip| chip.bg(colors.raised).text_color(colors.ink))
            }
        })
        .on_mouse_down(MouseButton::Middle, move |_, _, cx| {
            middle.update(cx, |store, cx| store.ask_close(&middle_id, cx));
        })
        .child(title)
        .child(
            div()
                .when(!active, |button| {
                    button
                        .opacity(0.)
                        .group_hover("terminal-tab", |button| button.opacity(1.))
                })
                .child(
                    IconButton::new(
                        format!("terminal-tab-close-{}", info.id),
                        IconName::X,
                        close_hint,
                    )
                    .variant(ButtonVariant::Discreet)
                    .glyph(11.)
                    .on_click(move |_, _, cx| {
                        closer.update(cx, |store, cx| store.ask_close(&close_id, cx));
                    }),
                ),
        )
        .into_any_element()
}

/// One kind opens at once; several (the agents a server has) are picked from a menu.
fn new_button(
    project: Option<&str>,
    kinds: &[TabKind],
    store: &Entity<Terminals>,
    cx: &App,
) -> AnyElement {
    let strings = t(cx);
    let label = fill(strings.terminals.new_session_hint, &[("chord", chord())]);
    let opener = store.clone();
    let owner = project.map(str::to_owned);

    if let [only] = kinds {
        let only = *only;

        return IconButton::new("terminal-new", IconName::Plus, label)
            .variant(ButtonVariant::Discreet)
            .glyph(12.)
            .on_click(move |_, _, cx| {
                let project = owner.clone();

                opener.update(cx, |store, cx| {
                    store.open(project, only, None, cx);
                });
            })
            .into_any_element();
    }

    kinds
        .iter()
        .fold(
            Menu::new("terminal-new", label, MenuTrigger::Icon(IconName::Plus)),
            |menu, kind| {
                let word = kind_word(strings, *kind);

                menu.item(
                    MenuItem::new(kind.as_str(), word)
                        .leading(kind_icon(*kind, cx.theme().colors.ink_3).size(14.)),
                )
            },
        )
        .on_pick(move |picked, _, cx| {
            let project = owner.clone();

            if let Some(kind) = TabKind::parse(picked) {
                opener.update(cx, |store, cx| {
                    store.open(project, kind, None, cx);
                });
            }
        })
        .into_any_element()
}

fn actions(active: &str, store: &Entity<Terminals>, cx: &App) -> AnyElement {
    let colors = cx.theme().colors;
    let words = &t(cx).terminals;
    let searching = store.read(cx).search_open(active);
    let closer = store.clone();
    let searcher = store.clone();
    let clearer = store.clone();
    let close_id = active.to_owned();
    let search_id = active.to_owned();
    let clear_id = active.to_owned();

    div()
        .debug_selector(|| "terminal-actions".to_owned())
        .ml_auto()
        .flex()
        .flex_none()
        .items_center()
        .gap_0p5()
        .border_l_1()
        .border_color(colors.line)
        .pl_1p5()
        .child(
            IconButton::new(
                "terminal-close",
                IconName::X,
                fill(words.close_tab_hint, &[("chord", chord())]),
            )
            .variant(ButtonVariant::Discreet)
            .glyph(12.)
            .on_click(move |_, _, cx| {
                closer.update(cx, |store, cx| store.ask_close(&close_id, cx));
            }),
        )
        .child(
            IconButton::new(
                "terminal-search",
                IconName::Search,
                fill(words.search_open, &[("chord", chord())]),
            )
            .variant(ButtonVariant::Discreet)
            .glyph(12.)
            .toggled(searching)
            .on_click(move |_, _, cx| {
                searcher.update(cx, |store, cx| {
                    if let Some(view) = store.tab(&search_id).map(|tab| tab.read(cx).view().clone())
                    {
                        store.toggle_search(&search_id, view, cx);
                    }
                });
            }),
        )
        .child(
            IconButton::new(
                "terminal-clear",
                IconName::Eraser,
                fill(words.clear_hint, &[("chord", chord())]),
            )
            .variant(ButtonVariant::Discreet)
            .glyph(12.)
            .on_click(move |_, _, cx| {
                clearer.update(cx, |store, cx| store.clear_screen(&clear_id, cx));
            }),
        )
        .into_any_element()
}

fn close_question(store: &Entity<Terminals>, cx: &App) -> Option<AnyElement> {
    let closing = store.read(cx).closing()?.clone();
    let strings = t(cx);
    let words = &strings.terminals;
    let question = if closing.kind == TabKind::Shell {
        words.close_ask_working
    } else {
        words.close_ask_agent
    };
    let confirmer = store.clone();
    let keeper = store.clone();
    let id = closing.id.clone();

    Some(
        ConfirmDialog::new(
            "terminal-close-ask",
            fill(words.close_ask_title, &[("title", &closing.title)]),
            fill(question, &[("title", &closing.title)]),
            words.close_ask_confirm,
            strings.common.cancel,
            true,
        )
        .on_confirm(move |_, cx| confirmer.update(cx, |store, cx| store.close(&id, false, cx)))
        .on_cancel(move |_, cx| keeper.update(cx, |store, cx| store.keep(cx)))
        .into_any_element(),
    )
}

/// A group of sessions: the tab strip with its gestures, then the session in front.
pub fn tabs(
    project: Option<&str>,
    row: Row,
    kinds: &[TabKind],
    store: &Entity<Terminals>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let held = store.read(cx);
    let group: Vec<TerminalInfo> = held.group(project, row).into_iter().cloned().collect();
    let active = held
        .active_in(project, row)
        .map(str::to_owned)
        .or_else(|| group.last().map(|terminal| terminal.id.clone()));
    let front = group
        .iter()
        .find(|terminal| Some(&terminal.id) == active.as_ref())
        .cloned();
    let body = front.map(|front| pane(&front, store, window, cx));
    let chips: Vec<AnyElement> = group
        .iter()
        .map(|terminal| {
            tab_chip(
                terminal,
                Some(&terminal.id) == active.as_ref(),
                store,
                window,
                cx,
            )
        })
        .collect();
    let new = new_button(project, kinds, store, cx);
    let strip_actions = active.as_deref().map(|active| actions(active, store, cx));
    let width = window.viewport_size().width;
    let scroll = store.update(cx, |store, _| {
        store.strip(project, row, active.as_deref(), width)
    });
    let question = close_question(store, cx);
    let colors = cx.theme().colors;

    div()
        .flex()
        .flex_col()
        .size_full()
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .border_b_1()
                .border_color(colors.line)
                .bg(colors.surface)
                .px_2()
                .py_1p5()
                .child(
                    div()
                        .id("terminal-tabs")
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap_1()
                        .overflow_x_scroll()
                        .track_scroll(&scroll)
                        .children(chips),
                )
                .child(new)
                .children(strip_actions),
        )
        .child(div().flex_1().min_h_0().children(body))
        .children(question)
        .into_any_element()
}
