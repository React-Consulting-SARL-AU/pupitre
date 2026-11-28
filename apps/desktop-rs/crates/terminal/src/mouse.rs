use alacritty_terminal::term::TermMode;

const MOTION: u8 = 32;
const WHEEL: u8 = 64;
const SHIFT: u8 = 4;
const ALT: u8 = 8;
const CONTROL: u8 = 16;
const RELEASE: u8 = 3;
/// Beyond this a cell cannot be said in the legacy encoding, which adds 32 to a single byte.
const LEGACY_LIMIT: usize = 223;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseAction {
    Press(Button),
    Release(Button),
    Move(Button),
    WheelUp,
    WheelDown,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MouseModifiers {
    pub shift: bool,
    pub alt: bool,
    pub control: bool,
}

/// Whether the program asked for the mouse at all; selection then needs Shift or Option, as in xterm.
pub fn reporting(mode: TermMode) -> bool {
    mode.intersects(TermMode::MOUSE_MODE)
}

fn wanted(action: MouseAction, mode: TermMode) -> bool {
    match action {
        MouseAction::Move(Button::None) => mode.contains(TermMode::MOUSE_MOTION),
        MouseAction::Move(_) => mode.intersects(TermMode::MOUSE_MOTION | TermMode::MOUSE_DRAG),
        _ => reporting(mode),
    }
}

fn button_code(button: Button) -> u8 {
    match button {
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
        Button::None => RELEASE,
    }
}

fn legacy_coordinate(value: usize, utf8: bool) -> Option<Vec<u8>> {
    let encoded = u32::try_from(value + 1 + 32).ok()?;

    if utf8 {
        let character = char::from_u32(encoded)?;

        return Some(character.to_string().into_bytes());
    }

    (value < LEGACY_LIMIT).then(|| vec![u8::try_from(encoded).unwrap_or(u8::MAX)])
}

/// The bytes a mouse event sends to a program that asked for them, at a zero-based cell; `None` when it did not ask.
pub fn report(
    action: MouseAction,
    column: usize,
    line: usize,
    modifiers: MouseModifiers,
    mode: TermMode,
) -> Option<Vec<u8>> {
    if !wanted(action, mode) {
        return None;
    }

    let (code, released) = match action {
        MouseAction::Press(button) => (button_code(button), false),
        MouseAction::Release(button) => (button_code(button), true),
        MouseAction::Move(button) => (button_code(button) + MOTION, false),
        MouseAction::WheelUp => (WHEEL, false),
        MouseAction::WheelDown => (WHEEL + 1, false),
    };
    let code = code
        + if modifiers.shift { SHIFT } else { 0 }
        + if modifiers.alt { ALT } else { 0 }
        + if modifiers.control { CONTROL } else { 0 };

    if mode.contains(TermMode::SGR_MOUSE) {
        let end = if released { 'm' } else { 'M' };

        return Some(format!("\x1b[<{code};{};{}{end}", column + 1, line + 1).into_bytes());
    }

    // The legacy encoding cannot tell which button went up.
    let code = if released {
        RELEASE + (code & !3)
    } else {
        code
    };
    let utf8 = mode.contains(TermMode::UTF8_MOUSE);
    let mut bytes = b"\x1b[M".to_vec();

    bytes.push(code + 32);
    bytes.extend(legacy_coordinate(column, utf8)?);
    bytes.extend(legacy_coordinate(line, utf8)?);

    Some(bytes)
}

/// Without mouse reporting, a full-screen program that allows it reads the wheel as arrow keys, as in xterm.
pub fn wheel_as_arrows(up: bool, lines: usize, mode: TermMode) -> Option<Vec<u8>> {
    if reporting(mode) || !mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
        return None;
    }

    let arrow: &[u8] = match (up, mode.contains(TermMode::APP_CURSOR)) {
        (true, true) => b"\x1bOA",
        (true, false) => b"\x1b[A",
        (false, true) => b"\x1bOB",
        (false, false) => b"\x1b[B",
    };

    Some(arrow.repeat(lines))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: MouseModifiers = MouseModifiers {
        shift: false,
        alt: false,
        control: false,
    };

    #[test]
    fn says_nothing_to_a_program_that_did_not_ask() {
        assert_eq!(
            report(
                MouseAction::Press(Button::Left),
                0,
                0,
                NONE,
                TermMode::empty()
            ),
            None
        );
    }

    #[test]
    fn writes_sgr_presses_releases_and_drags_one_based() {
        let mode = TermMode::MOUSE_DRAG | TermMode::SGR_MOUSE;

        assert_eq!(
            report(MouseAction::Press(Button::Left), 4, 2, NONE, mode),
            Some(b"\x1b[<0;5;3M".to_vec())
        );
        assert_eq!(
            report(MouseAction::Release(Button::Right), 4, 2, NONE, mode),
            Some(b"\x1b[<2;5;3m".to_vec())
        );
        assert_eq!(
            report(MouseAction::Move(Button::Left), 5, 2, NONE, mode),
            Some(b"\x1b[<32;6;3M".to_vec())
        );
        assert_eq!(
            report(MouseAction::Move(Button::None), 5, 2, NONE, mode),
            None
        );
    }

    #[test]
    fn adds_modifiers_and_wheel_codes() {
        let mode = TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE;
        let control = MouseModifiers {
            control: true,
            ..NONE
        };

        assert_eq!(
            report(MouseAction::WheelUp, 0, 0, NONE, mode),
            Some(b"\x1b[<64;1;1M".to_vec())
        );
        assert_eq!(
            report(MouseAction::Press(Button::Left), 0, 0, control, mode),
            Some(b"\x1b[<16;1;1M".to_vec())
        );
    }

    #[test]
    fn writes_the_legacy_encoding_and_gives_up_past_its_reach() {
        let mode = TermMode::MOUSE_REPORT_CLICK;

        assert_eq!(
            report(MouseAction::Press(Button::Left), 0, 0, NONE, mode),
            Some(vec![0x1b, b'[', b'M', 32, 33, 33])
        );
        assert_eq!(
            report(MouseAction::Release(Button::Left), 1, 0, NONE, mode),
            Some(vec![0x1b, b'[', b'M', 35, 34, 33])
        );
        assert_eq!(
            report(MouseAction::Press(Button::Left), 300, 0, NONE, mode),
            None
        );
        assert_eq!(
            report(
                MouseAction::Press(Button::Left),
                300,
                0,
                NONE,
                mode | TermMode::UTF8_MOUSE
            )
            .map(|bytes| String::from_utf8(bytes[4..].to_vec()).ok()),
            Some(Some("\u{14d}!".to_owned()))
        );
    }

    #[test]
    fn turns_the_wheel_into_arrows_in_a_full_screen_program_without_mouse() {
        let full_screen = TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL;

        assert_eq!(
            wheel_as_arrows(true, 2, full_screen),
            Some(b"\x1b[A\x1b[A".to_vec())
        );
        assert_eq!(
            wheel_as_arrows(false, 1, full_screen | TermMode::APP_CURSOR),
            Some(b"\x1bOB".to_vec())
        );
        assert_eq!(wheel_as_arrows(true, 1, TermMode::ALTERNATE_SCROLL), None);
        assert_eq!(
            wheel_as_arrows(true, 1, full_screen | TermMode::MOUSE_REPORT_CLICK),
            None
        );
    }
}
