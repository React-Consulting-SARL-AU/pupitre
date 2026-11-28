use gpui::Keystroke;

/// xterm's modifier parameter: 1 plus shift 1, alt 2, control 4.
fn modifier_code(keystroke: &Keystroke) -> u8 {
    let modifiers = &keystroke.modifiers;

    1 + u8::from(modifiers.shift) + 2 * u8::from(modifiers.alt) + 4 * u8::from(modifiers.control)
}

/// `ESC [ 1 ; m X` once modified, else `ESC O X` in application mode or `ESC [ X`.
fn cursor_key(letter: char, modifier: u8, application_cursor: bool) -> Vec<u8> {
    if modifier > 1 {
        format!("\x1b[1;{modifier}{letter}").into_bytes()
    } else if application_cursor {
        format!("\x1bO{letter}").into_bytes()
    } else {
        format!("\x1b[{letter}").into_bytes()
    }
}

/// `ESC [ n ~`, or `ESC [ n ; m ~` once modified.
fn tilde_key(number: u8, modifier: u8) -> Vec<u8> {
    if modifier > 1 {
        format!("\x1b[{number};{modifier}~").into_bytes()
    } else {
        format!("\x1b[{number}~").into_bytes()
    }
}

/// F1 to F4 are `ESC O P..S`, `ESC [ 1 ; m P..S` once modified.
fn function_key(number: u8, modifier: u8) -> Option<Vec<u8>> {
    let tilde = match number {
        1..=4 => {
            let letter = char::from(b'P' + number - 1);

            return Some(if modifier > 1 {
                format!("\x1b[1;{modifier}{letter}").into_bytes()
            } else {
                format!("\x1bO{letter}").into_bytes()
            });
        }
        5 => 15,
        6..=10 => number + 11,
        11 | 12 => number + 12,
        _ => return None,
    };

    Some(tilde_key(tilde, modifier))
}

fn with_alt(alt: bool, bytes: &[u8]) -> Vec<u8> {
    if alt {
        [b"\x1b", bytes].concat()
    } else {
        bytes.to_vec()
    }
}

/// Control alone on a printable key, as xterm.js reads it.
fn control_byte(key: &str) -> Option<u8> {
    match key.chars().next()? {
        letter @ 'a'..='z' => Some(letter as u8 - b'a' + 1),
        digit @ '3'..='7' => Some(digit as u8 - b'3' + 0x1b),
        '8' => Some(0x7f),
        '[' => Some(0x1b),
        '\\' => Some(0x1c),
        ']' => Some(0x1d),
        '_' => Some(0x1f),
        '@' => Some(0),
        _ => None,
    }
}

/// The bytes a named or Control key sends, as xterm.js does in the Electron app. Text is `None`: it reaches the
/// terminal through the input handler, so dead keys, Option compositions (Option is not Meta) and IMEs work.
/// Shift-Page Up and Page Down are `None` too: they scroll the history, as in xterm.js.
pub fn key_bytes(keystroke: &Keystroke, application_cursor: bool) -> Option<Vec<u8>> {
    let modifiers = &keystroke.modifiers;
    let key = keystroke.key.as_str();

    if modifiers.platform {
        return None;
    }

    let modifier = modifier_code(keystroke);

    let named = match key {
        "enter" => Some(with_alt(modifiers.alt, b"\r")),
        "tab" if modifiers.shift => Some(b"\x1b[Z".to_vec()),
        "tab" => Some(b"\t".to_vec()),
        "escape" => Some(with_alt(modifiers.alt, b"\x1b")),
        "backspace" if modifiers.control => Some(with_alt(modifiers.alt, b"\x08")),
        "backspace" => Some(with_alt(modifiers.alt, b"\x7f")),
        "up" => Some(cursor_key('A', modifier, application_cursor)),
        "down" => Some(cursor_key('B', modifier, application_cursor)),
        "right" => Some(cursor_key('C', modifier, application_cursor)),
        "left" => Some(cursor_key('D', modifier, application_cursor)),
        "home" => Some(cursor_key('H', modifier, application_cursor)),
        "end" => Some(cursor_key('F', modifier, application_cursor)),
        "insert" if !(modifiers.shift || modifiers.control) => Some(tilde_key(2, 1)),
        "insert" => None,
        "delete" => Some(tilde_key(3, modifier)),
        "pageup" | "pagedown" if modifiers.shift => None,
        "pageup" if modifiers.control => Some(tilde_key(5, modifier)),
        "pagedown" if modifiers.control => Some(tilde_key(6, modifier)),
        "pageup" => Some(tilde_key(5, 1)),
        "pagedown" => Some(tilde_key(6, 1)),
        "space" if modifiers.control && !modifiers.shift && !modifiers.alt => Some(vec![0]),
        _ => key
            .strip_prefix('f')
            .and_then(|number| number.parse::<u8>().ok())
            .and_then(|number| function_key(number, modifier)),
    };

    if named.is_some() || !modifiers.control || modifiers.shift || modifiers.alt {
        return named;
    }

    control_byte(key).map(|byte| vec![byte])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(text: &'static str, application_cursor: bool) -> Option<Vec<u8>> {
        let keystroke = Keystroke::parse(text).expect("a keystroke");

        key_bytes(&keystroke, application_cursor)
    }

    fn sent(text: &'static str) -> Vec<u8> {
        bytes(text, false).unwrap_or_else(|| panic!("{text} sends something"))
    }

    #[test]
    fn sends_control_keys_as_their_control_byte() {
        let letters = "abcdefklnpruwz";

        for letter in letters.chars() {
            let chord: &'static str = format!("ctrl-{letter}").leak();

            assert_eq!(sent(chord), [letter as u8 - b'a' + 1], "{chord}");
        }

        assert_eq!(sent("ctrl-space"), [0]);
        assert_eq!(sent("ctrl-["), [0x1b]);
        assert_eq!(sent("ctrl-3"), [0x1b]);
        assert_eq!(sent("ctrl-7"), [0x1f]);
        assert_eq!(sent("ctrl-8"), [0x7f]);
        assert_eq!(bytes("ctrl-shift-c", false), None);
    }

    #[test]
    fn follows_the_programs_cursor_key_mode_and_modifiers() {
        assert_eq!(sent("up"), b"\x1b[A");
        assert_eq!(bytes("up", true), Some(b"\x1bOA".to_vec()));
        assert_eq!(bytes("ctrl-left", true), Some(b"\x1b[1;5D".to_vec()));
        assert_eq!(sent("alt-left"), b"\x1b[1;3D");
        assert_eq!(sent("alt-right"), b"\x1b[1;3C");
        assert_eq!(sent("shift-up"), b"\x1b[1;2A");
        assert_eq!(sent("home"), b"\x1b[H");
        assert_eq!(bytes("end", true), Some(b"\x1bOF".to_vec()));
    }

    #[test]
    fn sends_the_editing_keys_as_xterm_does() {
        assert_eq!(sent("enter"), b"\r");
        assert_eq!(sent("shift-enter"), b"\r");
        assert_eq!(sent("alt-enter"), b"\x1b\r");
        assert_eq!(sent("tab"), b"\t");
        assert_eq!(sent("shift-tab"), b"\x1b[Z");
        assert_eq!(sent("escape"), b"\x1b");
        assert_eq!(sent("alt-escape"), b"\x1b\x1b");
        assert_eq!(sent("backspace"), b"\x7f");
        assert_eq!(sent("alt-backspace"), b"\x1b\x7f");
        assert_eq!(sent("ctrl-backspace"), b"\x08");
        assert_eq!(sent("insert"), b"\x1b[2~");
        assert_eq!(sent("delete"), b"\x1b[3~");
        assert_eq!(sent("shift-delete"), b"\x1b[3;2~");
        assert_eq!(sent("pageup"), b"\x1b[5~");
        assert_eq!(sent("pagedown"), b"\x1b[6~");
        assert_eq!(sent("ctrl-pageup"), b"\x1b[5;5~");
        assert_eq!(bytes("shift-pageup", false), None);
    }

    #[test]
    fn sends_the_function_keys() {
        let expected: [&[u8]; 12] = [
            b"\x1bOP",
            b"\x1bOQ",
            b"\x1bOR",
            b"\x1bOS",
            b"\x1b[15~",
            b"\x1b[17~",
            b"\x1b[18~",
            b"\x1b[19~",
            b"\x1b[20~",
            b"\x1b[21~",
            b"\x1b[23~",
            b"\x1b[24~",
        ];

        for (index, bytes) in expected.iter().enumerate() {
            let key: &'static str = format!("f{}", index + 1).leak();

            assert_eq!(sent(key), *bytes, "{key}");
        }

        assert_eq!(sent("shift-f1"), b"\x1b[1;2P");
        assert_eq!(sent("ctrl-f5"), b"\x1b[15;5~");
    }

    #[test]
    fn leaves_command_shortcuts_and_text_to_others() {
        assert_eq!(bytes("cmd-c", false), None);
        assert_eq!(bytes("a", false), None);
        assert_eq!(bytes("alt-e", false), None);
    }
}
