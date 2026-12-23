use gpui::{
    AnyElement, App, Axis, Div, ElementId, Entity, InteractiveElement, IntoElement, MouseButton,
    ParentElement, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};
use gpui_base::input::InputState;
use terminal::run::TabKind;
use terminal::shortcuts::chord_label;
use ui::scale::u;
use ui::{
    ActiveTheme, ButtonVariant, ConfirmDialog, ContextMenu, Dragged, IconButton, IconName, Menu,
    MenuItem, MenuTrigger, Reorderable, TextField, TypeExt, scroll_while_dragging, step_chord,
    with_tooltip_focus,
};

use crate::i18n::{fill, t};
use crate::views::terminals::dot::{agent_dot, kind_icon};
use crate::views::terminals::pane::pane;
use crate::views::terminals::store::{
    RenamedIn, Row, TerminalInfo, Terminals, group_key, kind_word, row_of,
};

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

/// A terminal's name being written, in its tab or its sidebar row; Escape gives up.
pub fn name_field(input: &Entity<InputState>, store: &Entity<Terminals>) -> Div {
    let canceller = store.clone();

    div()
        .on_key_down(move |event, _, cx| {
            if event.keystroke.key == "escape" {
                canceller.update(cx, |store, cx| store.cancel_rename(cx));
                cx.stop_propagation();
            }
        })
        .child(TextField::line(input))
}

const MOVE_LEFT: &str = "left";
const MOVE_RIGHT: &str = "right";
const RENAME: &str = "rename";

/// The chip as the reader orders it: dragged along the strip, stepped with Shift and the arrows, or from its menu.
fn tab_slot(
    info: &TerminalInfo,
    active: bool,
    store: &Entity<Terminals>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let chip = tab_chip(info, active, store, window, cx);
    let words = &t(cx).terminals;
    let held = store.read(cx);
    let renamed = held.renaming(&info.id, RenamedIn::Tabs).is_some();
    let step_item = |gesture, word, icon, by| {
        MenuItem::new(gesture, word)
            .icon(icon)
            .detail(step_chord(by, Axis::Horizontal))
            .disabled(!held.can_step(&info.id, by))
    };
    let id = info.id.clone();
    let (picker, stepper, dropper) = (store.clone(), store.clone(), store.clone());
    let (picked, stepped, beside) = (id.clone(), id.clone(), id.clone());
    let selector = format!("terminal-tab-slot-{id}");
    let menu = ContextMenu::new(format!("terminal-tab-menu-{id}"), chip)
        .item(step_item(
            MOVE_LEFT,
            words.menu_move_left,
            IconName::ArrowLeft,
            -1,
        ))
        .item(step_item(
            MOVE_RIGHT,
            words.menu_move_right,
            IconName::ArrowRight,
            1,
        ))
        .item(
            MenuItem::new(RENAME, words.menu_rename)
                .icon(IconName::Pencil)
                .detail("F2")
                .parted(true),
        )
        .on_pick(move |gesture, window, cx| {
            picker.update(cx, |store, cx| match gesture.as_ref() {
                MOVE_LEFT => store.step(&picked, -1, cx),
                MOVE_RIGHT => store.step(&picked, 1, cx),
                _ => store.start_rename(&picked, RenamedIn::Tabs, window, cx),
            });
        });

    Reorderable::new(
        selector.clone(),
        Dragged::new(
            format!(
                "terminals:{}",
                group_key(info.project.as_deref(), row_of(info.kind))
            ),
            id,
            info.title.clone(),
        )
        .icon(IconName::SquareTerminal),
        div().debug_selector(move || selector).child(menu),
    )
    .horizontal()
    .fixed(renamed)
    .on_step(move |by, _, cx| stepper.update(cx, |store, cx| store.step(&stepped, by, cx)))
    .on_drop(move |dragged, place, _, cx| {
        dropper.update(cx, |store, cx| {
            store.move_beside(&dragged.key, &beside, place.is_after(), cx);
        });
    })
    .into_any_element()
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

    if let Some(input) = store.read(cx).renaming(&info.id, RenamedIn::Tabs).cloned() {
        return name_field(&input, store).w(u(144.)).into_any_element();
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

            if event.keystroke.modifiers.shift {
                return;
            }

            keys.update(cx, |store, cx| match key {
                "f2" | "enter" => store.start_rename(&key_id, RenamedIn::Tabs, window, cx),
                _ => store.step_chip(&key_id, key, window, cx),
            });
        })
        .on_click(move |event, window, cx| {
            activator.update(cx, |store, cx| {
                if event.click_count() >= 2 {
                    store.start_rename(&id, RenamedIn::Tabs, window, cx);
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
            tab_slot(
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
                .child(scroll_while_dragging(
                    div()
                        .id("terminal-tabs")
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap_1()
                        .overflow_x_scroll()
                        .track_scroll(&scroll)
                        .children(chips),
                    &scroll,
                    Axis::Horizontal,
                ))
                .child(new)
                .children(strip_actions),
        )
        .child(div().flex_1().min_h_0().children(body))
        .children(question)
        .into_any_element()
}
