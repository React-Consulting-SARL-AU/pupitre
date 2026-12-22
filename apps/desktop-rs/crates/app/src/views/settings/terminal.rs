use gpui::{App, Entity, Focusable, IntoElement, ParentElement, SharedString, Styled, Window, div};
use gpui_base::input::{InputEvent, InputState};
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Field, Flush, IconName, Inset, NumberField,
    Panel, Section, Select, SwitchLine,
};

use crate::i18n::{fill, t};
use crate::views::settings::store::SettingsStore;
use crate::views::settings::terminal_choices::{
    DEFAULT, FONT_SIZE_MAX, FONT_SIZE_MIN, FontFamily, SCROLLBACK_MAX, SCROLLBACK_MIN,
    SCROLLBACK_STEP, TerminalChoices,
};

/// One number of the terminal choices: its bounds, and how a typed value lands in the choices.
struct Number {
    key: &'static str,
    min: u32,
    max: u32,
    step: u32,
    read: fn(&TerminalChoices) -> u32,
    write: fn(TerminalChoices, u32) -> TerminalChoices,
}

const FONT_SIZE: Number = Number {
    key: "settings-terminal-font-size",
    min: FONT_SIZE_MIN,
    max: FONT_SIZE_MAX,
    step: 1,
    read: |choices| choices.font_size,
    write: |choices, font_size| TerminalChoices {
        font_size,
        ..choices
    },
};

const SCROLLBACK: Number = Number {
    key: "settings-terminal-scrollback",
    min: SCROLLBACK_MIN,
    max: SCROLLBACK_MAX,
    step: SCROLLBACK_STEP,
    read: |choices| choices.scrollback,
    write: |choices, scrollback| TerminalChoices {
        scrollback,
        ..choices
    },
};

/// A number held by its field while typed, taken by the store once it is whole and within its bounds.
fn number_state(number: &'static Number, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    let store = SettingsStore::get(cx);
    let held = (number.read)(&store.read(cx).terminal());
    let state = window.use_keyed_state(number.key, cx, move |window, cx| {
        let mut state = InputState::new(window, cx)
            .min(f64::from(number.min))
            .max(f64::from(number.max))
            .step(f64::from(number.step));

        state.set_value(held.to_string(), window, cx);
        cx.subscribe_self(move |state: &mut InputState, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }

            let Ok(typed) = state.value().trim().parse::<u32>() else {
                return;
            };

            if (number.min..=number.max).contains(&typed) {
                SettingsStore::get(cx).update(cx, |store, cx| {
                    store.set_terminal((number.write)(store.terminal(), typed), cx);
                });
            }
        })
        .detach();
        state
    });

    let shown = state.read(cx).value();
    let focused = state.focus_handle(cx).contains_focused(window, cx);

    if !focused && shown.trim() != held.to_string() {
        state.update(cx, |state, cx| {
            state.set_value(held.to_string(), window, cx)
        });
    }

    state
}

fn stepped(
    number: &'static Number,
    label: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> NumberField {
    let common = &t(cx).common;
    let state = number_state(number, window, cx);

    NumberField::new(
        &state,
        fill(common.decrease, &[("label", label)]),
        fill(common.increase, &[("label", label)]),
    )
}

pub fn terminal(window: &mut Window, cx: &mut App) -> impl IntoElement {
    let strings = t(cx);
    let words = &strings.settings;
    let store = SettingsStore::get(cx);
    let choices = store.read(cx).terminal();
    let line = cx.theme().colors.line;

    let reset = {
        let store = store.clone();

        Button::new("settings-terminal-reset", words.terminal_reset)
            .icon(IconName::RotateCcw)
            .size(ButtonSize::Sm)
            .variant(ButtonVariant::Discreet)
            .flush(Flush::End)
            .disabled(choices == DEFAULT)
            .on_click(move |_, _, cx| store.update(cx, |store, cx| store.reset_terminal(cx)))
    };

    let family = {
        let store = store.clone();

        FontFamily::ALL
            .into_iter()
            .fold(
                Select::new(
                    "settings-terminal-family",
                    words.terminal_family_label,
                    choices.font_family.slug(),
                ),
                |select, family| select.option(family.slug(), family.label(strings)),
            )
            .on_change(move |picked: &SharedString, _, cx| {
                let Some(font_family) = FontFamily::parse(picked) else {
                    return;
                };

                store.update(cx, |store, cx| {
                    store.set_terminal(
                        TerminalChoices {
                            font_family,
                            ..store.terminal()
                        },
                        cx,
                    );
                });
            })
    };

    let font_size = stepped(&FONT_SIZE, words.terminal_font_size_label, window, cx);
    let scrollback = stepped(&SCROLLBACK, words.terminal_scrollback_label, window, cx);

    let blink = SwitchLine::new(
        "settings-terminal-blink",
        words.terminal_blink_label,
        choices.cursor_blink,
    )
    .on_change(move |cursor_blink, _, cx| {
        store.update(cx, |store, cx| {
            store.set_terminal(
                TerminalChoices {
                    cursor_blink,
                    ..store.terminal()
                },
                cx,
            );
        });
    });

    let size_help = fill(
        words.terminal_font_size_help,
        &[
            ("min", &FONT_SIZE_MIN.to_string()),
            ("max", &FONT_SIZE_MAX.to_string()),
        ],
    );
    let scrollback_help = fill(
        words.terminal_scrollback_help,
        &[
            ("min", &grouped(SCROLLBACK_MIN, cx)),
            ("max", &grouped(SCROLLBACK_MAX, cx)),
        ],
    );

    Section::new(words.section_terminal).action(reset).child(
        Panel::new()
            .inset(Inset::Lg)
            .child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap(u(24.))
                    .child(
                        Field::new(words.terminal_family_label, family)
                            .help(words.terminal_family_help),
                    )
                    .child(Field::new(words.terminal_font_size_label, font_size).help(size_help))
                    .child(
                        Field::new(words.terminal_scrollback_label, scrollback)
                            .help(scrollback_help),
                    ),
            )
            .child(
                div()
                    .mt_6()
                    .pt(u(20.))
                    .border_t_1()
                    .border_color(line)
                    .child(blink),
            ),
    )
}

/// Electron's `count`: thousands grouped the way the reader's language writes them.
fn grouped(value: u32, cx: &App) -> String {
    let separator = match crate::i18n::locale(cx) {
        crate::i18n::Locale::En => ",",
        crate::i18n::Locale::Fr => "\u{202f}",
    };
    let digits = value.to_string();
    let mut out = String::new();

    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push_str(separator);
        }

        out.push(digit);
    }

    out
}
