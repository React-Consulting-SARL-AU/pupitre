use gpui::Keystroke;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    New,
    Close,
    Next,
    Previous,
    Tab(usize),
    Search,
    Clear,
    Copy,
    Paste,
    ZoomIn,
    ZoomOut,
    ZoomReset,
}

/// What the Electron app shows before a shortcut's key.
pub fn chord_label(mac: bool) -> &'static str {
    if mac { "⌘" } else { "Ctrl+Shift+" }
}

/// Off macOS control belongs to the shell (^C, ^D), so shortcuts move to control+shift; macOS copies and pastes itself.
pub fn shortcut_of(keystroke: &Keystroke, mac: bool) -> Option<Shortcut> {
    let modifiers = &keystroke.modifiers;

    if modifiers.alt {
        return None;
    }

    let chord = if mac {
        modifiers.platform && !modifiers.control
    } else {
        modifiers.control && modifiers.shift && !modifiers.platform
    };

    if !chord {
        return None;
    }

    let shortcut = match keystroke.key.as_str() {
        "tab" if modifiers.shift && mac => Shortcut::Previous,
        "tab" => Shortcut::Next,
        "]" | "}" | "right" => Shortcut::Next,
        "[" | "{" | "left" => Shortcut::Previous,
        "=" | "+" => Shortcut::ZoomIn,
        "-" | "_" => Shortcut::ZoomOut,
        "0" => Shortcut::ZoomReset,
        "t" => Shortcut::New,
        "w" => Shortcut::Close,
        "f" => Shortcut::Search,
        "k" => Shortcut::Clear,
        "c" => Shortcut::Copy,
        "v" => Shortcut::Paste,
        digit => {
            let index: usize = digit.parse().ok().filter(|index| (1..=9).contains(index))?;

            Shortcut::Tab(index - 1)
        }
    };

    Some(shortcut)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on_mac(text: &'static str) -> Option<Shortcut> {
        shortcut_of(&Keystroke::parse(text).expect("a keystroke"), true)
    }

    fn elsewhere(text: &'static str) -> Option<Shortcut> {
        shortcut_of(&Keystroke::parse(text).expect("a keystroke"), false)
    }

    #[test]
    fn reads_the_command_chords_on_macos() {
        assert_eq!(on_mac("cmd-t"), Some(Shortcut::New));
        assert_eq!(on_mac("cmd-w"), Some(Shortcut::Close));
        assert_eq!(on_mac("cmd-f"), Some(Shortcut::Search));
        assert_eq!(on_mac("cmd-k"), Some(Shortcut::Clear));
        assert_eq!(on_mac("cmd-3"), Some(Shortcut::Tab(2)));
        assert_eq!(on_mac("cmd-]"), Some(Shortcut::Next));
        assert_eq!(on_mac("cmd-shift-tab"), Some(Shortcut::Previous));
        assert_eq!(on_mac("cmd-="), Some(Shortcut::ZoomIn));
        assert_eq!(on_mac("cmd-0"), Some(Shortcut::ZoomReset));
    }

    #[test]
    fn leaves_control_to_the_shell_off_macos_and_option_to_the_keyboard() {
        assert_eq!(elsewhere("ctrl-t"), None);
        assert_eq!(elsewhere("ctrl-shift-t"), Some(Shortcut::New));
        assert_eq!(elsewhere("ctrl-shift-c"), Some(Shortcut::Copy));
        assert_eq!(on_mac("cmd-alt-t"), None);
        assert_eq!(on_mac("t"), None);
    }
}
