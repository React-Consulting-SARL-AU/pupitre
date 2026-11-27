//! Electron's `project-shortcuts.ts`: ⌘⌥ and a digit or an arrow move between a project's tabs. No shell nor
//! terminal shortcut claims this modifier pair, so it also works inside a session.

use gpui::Keystroke;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabShortcut {
    Next,
    Previous,
    Rank(usize),
}

pub fn chord_label(mac: bool) -> &'static str {
    if mac { "⌘⌥" } else { "Ctrl+Alt+" }
}

pub fn tab_shortcut_of(keystroke: &Keystroke, mac: bool) -> Option<TabShortcut> {
    let modifiers = &keystroke.modifiers;

    if modifiers.shift || !modifiers.alt {
        return None;
    }

    let chord = if mac {
        modifiers.platform && !modifiers.control
    } else {
        modifiers.control && !modifiers.platform
    };

    if !chord {
        return None;
    }

    match keystroke.key.as_str() {
        "right" => Some(TabShortcut::Next),
        "left" => Some(TabShortcut::Previous),
        digit => digit
            .parse::<usize>()
            .ok()
            .filter(|rank| (1..=9).contains(rank))
            .map(|rank| TabShortcut::Rank(rank - 1)),
    }
}

/// Past either end, the arrows wrap around; a rank with no tab moves nowhere.
pub fn tab_after<T: Copy + PartialEq>(tabs: &[T], active: T, shortcut: TabShortcut) -> Option<T> {
    if tabs.is_empty() {
        return None;
    }

    let step = match shortcut {
        TabShortcut::Rank(index) => return tabs.get(index).copied(),
        TabShortcut::Next => 1,
        TabShortcut::Previous => tabs.len() - 1,
    };
    let Some(index) = tabs.iter().position(|tab| *tab == active) else {
        return tabs.first().copied();
    };

    tabs.get((index + step) % tabs.len()).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(text: &'static str) -> Keystroke {
        Keystroke::parse(text).unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn the_chord_follows_the_system_and_leaves_the_terminals_keys_alone() {
        assert_eq!(
            tab_shortcut_of(&stroke("cmd-alt-3"), true),
            Some(TabShortcut::Rank(2))
        );
        assert_eq!(
            tab_shortcut_of(&stroke("cmd-alt-right"), true),
            Some(TabShortcut::Next)
        );
        assert_eq!(
            tab_shortcut_of(&stroke("ctrl-alt-left"), false),
            Some(TabShortcut::Previous)
        );
        assert_eq!(tab_shortcut_of(&stroke("cmd-3"), true), None);
        assert_eq!(tab_shortcut_of(&stroke("cmd-alt-shift-3"), true), None);
        assert_eq!(tab_shortcut_of(&stroke("ctrl-alt-0"), false), None);
    }

    #[test]
    fn the_arrows_wrap_and_a_missing_rank_moves_nowhere() {
        let tabs = ['a', 'b', 'c'];

        assert_eq!(tab_after(&tabs, 'c', TabShortcut::Next), Some('a'));
        assert_eq!(tab_after(&tabs, 'a', TabShortcut::Previous), Some('c'));
        assert_eq!(tab_after(&tabs, 'b', TabShortcut::Rank(0)), Some('a'));
        assert_eq!(tab_after(&tabs, 'b', TabShortcut::Rank(5)), None);
    }
}
