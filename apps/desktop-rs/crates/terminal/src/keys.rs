use gpui::Keystroke;

/// The bytes a named or Ctrl key sends, as xterm would. Text is `None`: it reaches the terminal through the
/// input handler, so dead keys, Option compositions (Electron leaves Option as Option) and IMEs work.
pub fn key_bytes(keystroke: &Keystroke, application_cursor: bool) -> Option<Vec<u8>> {
    let modifiers = &keystroke.modifiers;

    if modifiers.platform {
        return None;
    }

    let cursor = |letter: char| {
        let modified = 1
            + u8::from(modifiers.shift)
            + 2 * u8::from(modifiers.alt)
            + 4 * u8::from(modifiers.control);

        if modified > 1 {
            format!("\x1b[1;{modified}{letter}").into_bytes()
        } else if application_cursor {
            format!("\x1bO{letter}").into_bytes()
        } else {
            format!("\x1b[{letter}").into_bytes()
        }
    };

    let named = match keystroke.key.as_str() {
        "enter" => Some(b"\r".to_vec()),
        "tab" if modifiers.shift => Some(b"\x1b[Z".to_vec()),
        "tab" => Some(b"\t".to_vec()),
        "escape" => Some(b"\x1b".to_vec()),
        "backspace" if modifiers.alt => Some(b"\x1b\x7f".to_vec()),
        "backspace" => Some(b"\x7f".to_vec()),
        "delete" => Some(b"\x1b[3~".to_vec()),
        "up" => Some(cursor('A')),
        "down" => Some(cursor('B')),
        "right" => Some(cursor('C')),
        "left" => Some(cursor('D')),
        "home" => Some(cursor('H')),
        "end" => Some(cursor('F')),
        "pageup" => Some(b"\x1b[5~".to_vec()),
        "pagedown" => Some(b"\x1b[6~".to_vec()),
        "space" if modifiers.control => Some(vec![0]),
        _ => None,
    };

    if named.is_some() || !modifiers.control {
        return named;
    }

    match keystroke.key.chars().next()? {
        key @ 'a'..='z' => Some(vec![key as u8 - b'a' + 1]),
        '[' => Some(vec![0x1b]),
        '\\' => Some(vec![0x1c]),
        ']' => Some(vec![0x1d]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(text: &'static str, application_cursor: bool) -> Option<Vec<u8>> {
        let keystroke = Keystroke::parse(text).expect("a keystroke");

        key_bytes(&keystroke, application_cursor)
    }

    #[test]
    fn sends_control_letters_as_their_control_byte() {
        assert_eq!(bytes("ctrl-c", false), Some(vec![3]));
        assert_eq!(bytes("ctrl-[", false), Some(vec![0x1b]));
    }

    #[test]
    fn follows_the_programs_cursor_key_mode() {
        assert_eq!(bytes("up", false), Some(b"\x1b[A".to_vec()));
        assert_eq!(bytes("up", true), Some(b"\x1bOA".to_vec()));
        assert_eq!(bytes("ctrl-left", true), Some(b"\x1b[1;5D".to_vec()));
    }

    #[test]
    fn leaves_command_shortcuts_to_the_app() {
        assert_eq!(bytes("cmd-c", false), None);
    }

    #[test]
    fn leaves_text_and_option_compositions_to_the_input_handler() {
        assert_eq!(bytes("enter", false), Some(b"\r".to_vec()));
        assert_eq!(bytes("shift-tab", false), Some(b"\x1b[Z".to_vec()));
        assert_eq!(bytes("a", false), None);
        assert_eq!(bytes("alt-e", false), None);
    }
}
