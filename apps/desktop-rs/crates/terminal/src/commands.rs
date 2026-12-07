const ESC: &str = "\x1b";
const KEYS_PER_COMMAND: usize = 256;
const PASTE_PER_COMMAND: usize = 4096;
const PASTE_BUFFER: &str = "pupitre-paste";

pub const PASTE_START: &str = "\x1b[200~";
pub const PASTE_END: &str = "\x1b[201~";

/// Bytes, never key names: what the reader typed reaches the program exactly, Ctrl-C included.
pub fn keys_commands(data: &[u8]) -> Vec<String> {
    data.chunks(KEYS_PER_COMMAND)
        .map(|part| {
            let hex: Vec<String> = part.iter().map(|byte| format!("{byte:02x}")).collect();

            format!("send-keys -H {}", hex.join(" "))
        })
        .collect()
}

/// Inside double quotes tmux would expand `$` and end on `"`; a control byte would end the command line.
pub fn tmux_quoted(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);

    quoted.push('"');

    for character in text.chars() {
        match character {
            '\0'..='\x1f' | '\x7f' => quoted.push_str(&format!("\\{:03o}", character as u32)),
            '"' | '$' | '\\' => {
                quoted.push('\\');
                quoted.push(character);
            }
            _ => quoted.push(character),
        }
    }

    quoted.push('"');

    quoted
}

pub fn is_own_paste(buffer: &str) -> bool {
    buffer == PASTE_BUFFER
}

pub fn show_buffer_command(buffer: &str) -> String {
    format!("show-buffer -b {}", tmux_quoted(buffer))
}

/// tmux brackets the paste only if the program asked for it, which only tmux knows after an attach.
pub fn paste_commands(text: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut piece = String::new();

    for character in text.chars() {
        if piece.len() + character.len_utf8() > PASTE_PER_COMMAND {
            parts.push(std::mem::take(&mut piece));
        }

        piece.push(character);
    }

    if !piece.is_empty() {
        parts.push(piece);
    }

    let mut commands: Vec<String> = parts
        .iter()
        .enumerate()
        .map(|(index, part)| {
            let append = if index > 0 { " -a" } else { "" };

            format!("set-buffer -b {PASTE_BUFFER}{append} {}", tmux_quoted(part))
        })
        .collect();

    commands.push(format!("paste-buffer -p -r -d -b {PASTE_BUFFER}"));

    commands
}

pub fn pasted(data: &str) -> Option<&str> {
    data.strip_prefix(PASTE_START)?.strip_suffix(PASTE_END)
}

pub fn resize_command(cols: u16, rows: u16) -> String {
    format!("refresh-client -C {cols},{rows}")
}

/// Past this many seconds of output queued for us, tmux pauses the pane instead of letting the queue grow.
pub const PAUSE_AFTER_SECONDS: u32 = 1;

pub fn pause_after_command(on: bool) -> String {
    if on {
        format!("refresh-client -f pause-after={PAUSE_AFTER_SECONDS}")
    } else {
        "refresh-client -f !pause-after".to_owned()
    }
}

pub fn continue_command(pane: &str) -> String {
    format!("refresh-client -A '{pane}:continue'")
}

const STATE_FIELDS: [&str; 18] = [
    "pane_id",
    "alternate_on",
    "cursor_x",
    "cursor_y",
    "cursor_flag",
    "keypad_cursor_flag",
    "keypad_flag",
    "mouse_standard_flag",
    "mouse_button_flag",
    "mouse_all_flag",
    "mouse_sgr_flag",
    "mouse_utf8_flag",
    "insert_flag",
    "wrap_flag",
    "origin_flag",
    "scroll_region_upper",
    "scroll_region_lower",
    "pane_height",
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PaneState {
    pub pane_id: String,
    pub alternate_on: u32,
    pub cursor_x: u32,
    pub cursor_y: u32,
    pub cursor_flag: u32,
    pub keypad_cursor_flag: u32,
    pub keypad_flag: u32,
    pub mouse_standard_flag: u32,
    pub mouse_button_flag: u32,
    pub mouse_all_flag: u32,
    pub mouse_sgr_flag: u32,
    pub mouse_utf8_flag: u32,
    pub insert_flag: u32,
    pub wrap_flag: u32,
    pub origin_flag: u32,
    pub scroll_region_upper: u32,
    pub scroll_region_lower: u32,
    pub pane_height: u32,
}

/// The modes a program set before the attach: without them a mouse-driven TUI would ignore every click.
pub fn state_command() -> String {
    let fields: Vec<String> = STATE_FIELDS
        .iter()
        .map(|field| format!("#{{{field}}}"))
        .collect();

    format!("display-message -p \"{}\"", fields.join("|"))
}

pub fn parse_state(line: &str) -> Option<PaneState> {
    let values: Vec<&str> = line.split('|').collect();

    if values.len() != STATE_FIELDS.len() || !values[0].starts_with('%') {
        return None;
    }

    let number = |index: usize| values[index].parse::<u32>().unwrap_or(0);

    Some(PaneState {
        pane_id: values[0].to_owned(),
        alternate_on: number(1),
        cursor_x: number(2),
        cursor_y: number(3),
        cursor_flag: number(4),
        keypad_cursor_flag: number(5),
        keypad_flag: number(6),
        mouse_standard_flag: number(7),
        mouse_button_flag: number(8),
        mouse_all_flag: number(9),
        mouse_sgr_flag: number(10),
        mouse_utf8_flag: number(11),
        insert_flag: number(12),
        wrap_flag: number(13),
        origin_flag: number(14),
        scroll_region_upper: number(15),
        scroll_region_lower: number(16),
        pane_height: number(17),
    })
}

/// What the attach asks for, in this order; the screen is only drawn once the last answer is in.
pub fn restore_commands(history: u32) -> [String; 4] {
    [
        format!("capture-pane -p -e -J -S -{history} -E -1"),
        "capture-pane -p -e -N".to_owned(),
        "capture-pane -p -e -N -a -q".to_owned(),
        state_command(),
    ]
}

pub struct Captured {
    pub history: Vec<String>,
    pub screen: Vec<String>,
    pub saved: Vec<String>,
    pub state: PaneState,
}

fn flag(on: u32, code: &str) -> String {
    if on != 0 {
        format!("{ESC}[?{code}h")
    } else {
        String::new()
    }
}

fn modes(state: &PaneState) -> String {
    let region =
        if state.scroll_region_upper != 0 || state.scroll_region_lower + 1 != state.pane_height {
            format!(
                "{ESC}[{};{}r",
                state.scroll_region_upper + 1,
                state.scroll_region_lower + 1
            )
        } else {
            String::new()
        };
    let row = if state.origin_flag != 0 {
        state.cursor_y.saturating_sub(state.scroll_region_upper)
    } else {
        state.cursor_y
    };

    [
        region,
        flag(state.origin_flag, "6"),
        if state.wrap_flag != 0 {
            String::new()
        } else {
            format!("{ESC}[?7l")
        },
        if state.insert_flag != 0 {
            format!("{ESC}[4h")
        } else {
            String::new()
        },
        flag(state.keypad_cursor_flag, "1"),
        if state.keypad_flag != 0 {
            format!("{ESC}=")
        } else {
            String::new()
        },
        flag(state.mouse_standard_flag, "1000"),
        flag(state.mouse_button_flag, "1002"),
        flag(state.mouse_all_flag, "1003"),
        flag(state.mouse_utf8_flag, "1005"),
        flag(state.mouse_sgr_flag, "1006"),
        // Always on: a paste goes through tmux, which brackets it only for a program that asked.
        format!("{ESC}[?2004h"),
        if state.cursor_flag != 0 {
            String::new()
        } else {
            format!("{ESC}[?25l")
        },
        format!("{ESC}[{};{}H", row + 1, state.cursor_x + 1),
    ]
    .concat()
}

/// Scrollback, then the screen row by row, then the program's modes: the terminal reads as if it had been there all along.
pub fn restore_sequence(captured: &Captured) -> String {
    let reset = format!("{ESC}[0m");
    let state = &captured.state;
    let normal = if state.alternate_on != 0 {
        &captured.saved
    } else {
        &captured.screen
    };
    let scrolled: Vec<String> = captured
        .history
        .iter()
        .chain(normal)
        .map(|line| format!("{line}{reset}"))
        .collect();
    let mut sequence = format!("{ESC}c{}", scrolled.join("\r\n"));

    if state.alternate_on != 0 {
        sequence.push_str(&format!("{ESC}[?1049h"));

        for (row, line) in captured.screen.iter().enumerate() {
            sequence.push_str(&format!("{ESC}[{};1H{line}{reset}", row + 1));
        }
    }

    sequence + &modes(state)
}

/// Sized at birth so a program started by the attach draws once, at the reader's size.
pub fn control_line(tmux: &str, cols: u16, rows: u16) -> String {
    let sized = match tmux.strip_prefix("new-session ") {
        Some(rest) => format!("new-session -x {cols} -y {rows} {rest}"),
        None => tmux.to_owned(),
    };

    format!("tmux -u -C {sized}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> PaneState {
        PaneState {
            pane_id: "%4".into(),
            cursor_flag: 1,
            wrap_flag: 1,
            pane_height: 3,
            scroll_region_lower: 2,
            ..PaneState::default()
        }
    }

    fn strings(text: &[&str]) -> Vec<String> {
        text.iter().map(|line| (*line).to_owned()).collect()
    }

    #[test]
    fn sends_keys_as_bytes_so_ctrl_c_and_arrows_reach_the_program_untouched() {
        assert_eq!(
            keys_commands("\x03\x1b[Aé".as_bytes()),
            ["send-keys -H 03 1b 5b 41 c3 a9"]
        );
    }

    #[test]
    fn splits_a_long_burst_of_keys_into_several_commands() {
        assert_eq!(keys_commands("a".repeat(600).as_bytes()).len(), 3);
    }

    #[test]
    fn quotes_a_paste_so_tmux_expands_nothing_and_the_line_never_breaks() {
        assert_eq!(
            tmux_quoted("a$HOME \"x\" \\ é\r\n\x1b"),
            "\"a\\$HOME \\\"x\\\" \\\\ é\\015\\012\\033\""
        );
    }

    #[test]
    fn hands_a_paste_to_tmux_which_brackets_it_only_if_the_program_asked() {
        let text = pasted("\x1b[200~ls -la\rpwd\x1b[201~");

        assert_eq!(text, Some("ls -la\rpwd"));
        assert_eq!(
            paste_commands("ls -la\rpwd"),
            [
                "set-buffer -b pupitre-paste \"ls -la\\015pwd\"",
                "paste-buffer -p -r -d -b pupitre-paste",
            ]
        );
        assert_eq!(pasted("ls"), None);
    }

    #[test]
    fn appends_a_long_paste_piece_by_piece_to_the_same_buffer() {
        let commands = paste_commands(&"x".repeat(9000));

        assert_eq!(commands.len(), 4);
        assert!(commands[1].starts_with("set-buffer -b pupitre-paste -a "));
    }

    #[test]
    fn sizes_a_session_the_attach_creates_and_only_that() {
        assert_eq!(
            control_line("new-session -A -s shell-web-t1 -c /home/dev/web", 132, 40),
            "tmux -u -C new-session -x 132 -y 40 -A -s shell-web-t1 -c /home/dev/web"
        );
        assert_eq!(
            control_line("attach-session -t =pupitre-view-1a2b", 132, 40),
            "tmux -u -C attach-session -t =pupitre-view-1a2b"
        );
    }

    #[test]
    fn reads_the_panes_modes_from_one_line_and_refuses_anything_else() {
        let line: Vec<&str> = STATE_FIELDS
            .iter()
            .map(|field| if *field == "pane_id" { "%7" } else { "1" })
            .collect();
        let parsed = parse_state(&line.join("|")).expect("a state line");

        assert_eq!((parsed.pane_id.as_str(), parsed.alternate_on), ("%7", 1));
        assert_eq!(parse_state("can't find pane"), None);
        assert!(state_command().contains("#{pane_id}|#{alternate_on}"));
    }

    #[test]
    fn resizes_through_the_client_not_the_window() {
        assert_eq!(resize_command(200, 60), "refresh-client -C 200,60");
    }

    #[test]
    fn restores_history_then_screen_then_cursor_from_a_blank_terminal() {
        let sequence = restore_sequence(&Captured {
            history: strings(&["un", "deux"]),
            saved: vec![],
            screen: strings(&["trois", "$ ls", ""]),
            state: PaneState {
                cursor_x: 4,
                cursor_y: 1,
                ..state()
            },
        });

        assert_eq!(
            sequence,
            "\x1bcun\x1b[0m\r\ndeux\x1b[0m\r\ntrois\x1b[0m\r\n$ ls\x1b[0m\r\n\x1b[0m\x1b[?2004h\x1b[2;5H"
        );
    }

    #[test]
    fn brings_back_a_full_screen_program_over_the_screen_it_hides() {
        let sequence = restore_sequence(&Captured {
            history: strings(&["avant"]),
            saved: strings(&["$ turbo dev"]),
            screen: strings(&["┌ web ─┐", "│ ready│"]),
            state: PaneState {
                alternate_on: 1,
                cursor_flag: 0,
                keypad_cursor_flag: 1,
                mouse_all_flag: 1,
                mouse_sgr_flag: 1,
                ..state()
            },
        });

        assert!(sequence.starts_with("\x1bcavant\x1b[0m\r\n$ turbo dev\x1b[0m\x1b[?1049h"));
        assert!(sequence.contains("\x1b[2;1H│ ready│\x1b[0m"));
        assert!(sequence.ends_with("\x1b[?1h\x1b[?1003h\x1b[?1006h\x1b[?2004h\x1b[?25l\x1b[1;1H"));
    }
}
