use gpui::{AnyElement, App, Global, IntoElement, ParentElement, Styled, div};
use terminal::shortcuts::chord_label;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, Dialog, DialogWidth, Kbd, Section, TypeExt,
};

use crate::i18n::{Shortcuts, t};
use crate::views::project::shortcuts::chord_label as project_chord;
use crate::views::shell::chord;

/// The Help menu opened the sheet; its close button and Escape put it away.
#[derive(Default)]
pub struct ShortcutsOpen(pub bool);

impl Global for ShortcutsOpen {}

pub fn open_shortcuts(cx: &mut App) {
    cx.set_global(ShortcutsOpen(true));
    cx.refresh_windows();
}

fn close_shortcuts(cx: &mut App) {
    cx.set_global(ShortcutsOpen(false));
    cx.refresh_windows();
}

/// One chord, or the two ends of a range.
struct Line {
    label: &'static str,
    keys: Vec<String>,
}

fn line(label: &'static str, keys: &[String]) -> Line {
    Line {
        label,
        keys: keys.to_vec(),
    }
}

/// Electron's `shortcutSheet`, built from the chords the tooltips and the keymap use; only what this app binds.
fn sheet(mac: bool, words: &Shortcuts) -> Vec<(&'static str, Vec<Line>)> {
    let cmd = if mac { "⌘" } else { "Ctrl+" };
    let agent = if mac { "⌘⇧T" } else { "Ctrl+Shift+T" };
    let terminal = chord_label(mac);
    let project = project_chord(mac);
    let key = |prefix: &str, key: &str| format!("{prefix}{key}");
    let mut terminal_lines = vec![
        line(words.terminal_new, &[key(terminal, "T")]),
        line(words.terminal_close, &[key(terminal, "W")]),
        line(words.terminal_next, &[key(terminal, "]")]),
        line(words.terminal_previous, &[key(terminal, "[")]),
        line(
            words.terminal_by_rank,
            &[key(terminal, "1"), key(terminal, "9")],
        ),
        line(words.terminal_search, &[key(terminal, "F")]),
        line(words.terminal_clear, &[key(terminal, "K")]),
        line(
            words.terminal_zoom,
            &[key(terminal, "+"), key(terminal, "-")],
        ),
        line(words.terminal_zoom_reset, &[key(terminal, "0")]),
    ];

    if !mac {
        terminal_lines.push(line(words.terminal_copy, &[key(terminal, "C")]));
        terminal_lines.push(line(words.terminal_paste, &[key(terminal, "V")]));
    }

    vec![
        (
            words.group_navigation,
            vec![
                line(words.navigation_palette, &[key(cmd, "K")]),
                line(words.navigation_back, &[chord(true).to_owned()]),
                line(words.navigation_forward, &[chord(false).to_owned()]),
                line(words.navigation_preferences, &[key(cmd, ",")]),
                line(words.navigation_sheet, &[key(cmd, "/")]),
            ],
        ),
        (
            words.group_project,
            vec![
                line(words.project_shell, &[key(cmd, "T")]),
                line(words.project_agent, &[agent.to_owned()]),
                line(words.project_next_tab, &[key(project, "→")]),
                line(words.project_previous_tab, &[key(project, "←")]),
                line(
                    words.project_tab_by_rank,
                    &[key(project, "1"), key(project, "9")],
                ),
            ],
        ),
        (words.group_terminal, terminal_lines),
        (
            words.group_files,
            vec![
                line(words.files_find, &[key(cmd, "F")]),
                line(words.files_save, &[key(cmd, "S")]),
            ],
        ),
    ]
}

fn keys_of(line: &Line, cx: &App) -> AnyElement {
    let ink_4 = cx.theme().colors.ink_4;
    let mut keys = div().flex().items_center().gap_1();

    for (index, key) in line.keys.iter().enumerate() {
        if index > 0 {
            keys = keys.child(div().text_color(ink_4).child("…"));
        }

        keys = keys.child(Kbd::new(key.clone()));
    }

    keys.into_any_element()
}

/// Electron's `ShortcutsDialog`.
pub fn shortcuts_dialog(cx: &mut App) -> Option<AnyElement> {
    if !cx.try_global::<ShortcutsOpen>().is_some_and(|open| open.0) {
        return None;
    }

    let words = &t(cx).shortcuts;
    let colors = cx.theme().colors;
    let groups = sheet(cfg!(target_os = "macos"), words);

    let sections = groups.into_iter().map(|(title, lines)| {
        Section::new(title)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(lines.iter().map(|line| {
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .text_control()
                            .child(div().text_color(colors.ink_2).child(line.label))
                            .child(div().flex_none().child(keys_of(line, cx)))
                    })),
            )
            .into_any_element()
    });

    Some(
        Dialog::new("shortcuts", words.title, true)
            .width(DialogWidth::Wide)
            .on_close(|_, cx| close_shortcuts(cx))
            .action(
                Button::new("shortcuts-close", words.close)
                    .size(ButtonSize::Sm)
                    .variant(ButtonVariant::Discreet)
                    .on_click(|_, _, cx| close_shortcuts(cx)),
            )
            .child(div().grid().grid_cols(2).gap_6().children(sections))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Locale;

    #[test]
    fn the_sheet_names_only_what_the_app_binds_with_the_systems_own_chords() {
        let words = &Locale::En.strings().shortcuts;
        let mac = sheet(true, words);
        let other = sheet(false, words);
        let keys = |groups: &[(&str, Vec<Line>)], label: &str| {
            groups
                .iter()
                .flat_map(|(_, lines)| lines)
                .find(|line| line.label == label)
                .map(|line| line.keys.clone())
        };

        assert_eq!(
            keys(&mac, words.navigation_sheet),
            Some(vec!["⌘/".to_owned()])
        );
        assert_eq!(
            keys(&other, words.navigation_sheet),
            Some(vec!["Ctrl+/".to_owned()])
        );
        assert_eq!(
            keys(&other, words.terminal_new),
            Some(vec!["Ctrl+Shift+T".to_owned()])
        );
        assert_eq!(keys(&mac, words.terminal_copy), None);
        assert!(keys(&other, words.terminal_copy).is_some());
    }
}
