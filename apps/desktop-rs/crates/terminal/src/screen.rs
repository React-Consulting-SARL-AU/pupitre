use std::cell::RefCell;
use std::rc::Rc;

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{CursorShape, CursorStyle, Processor};

use crate::prompt::Prompt;
use crate::settings::TerminalSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        usize::from(self.rows.max(1))
    }

    fn columns(&self) -> usize {
        usize::from(self.cols.max(1))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorLook {
    pub column: usize,
    pub line: i32,
    pub shape: CursorShape,
    pub blinking: bool,
    pub wide: bool,
}

#[derive(Default)]
struct Signals {
    title: Option<String>,
    title_changed: bool,
    bell: bool,
    replies: Vec<String>,
}

#[derive(Clone, Default)]
pub struct Listener(Rc<RefCell<Signals>>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let mut signals = self.0.borrow_mut();

        match event {
            Event::Title(title) => {
                signals.title_changed |= signals.title.as_ref() != Some(&title);
                signals.title = Some(title);
            }
            Event::ResetTitle => {
                signals.title_changed |= signals.title.is_some();
                signals.title = None;
            }
            Event::Bell => signals.bell = true,
            Event::PtyWrite(text) => signals.replies.push(text),
            _ => {}
        }
    }
}

/// The headless grid tmux's output is played into: it serves the painted view and the login-address reading alike.
pub struct Screen {
    term: Term<Listener>,
    parser: Processor,
    signals: Listener,
    size: Size,
    prompt: Prompt,
}

impl Screen {
    pub fn new(size: Size) -> Self {
        Self::with_settings(size, &TerminalSettings::default())
    }

    fn config(settings: &TerminalSettings) -> Config {
        Config {
            scrolling_history: settings.scrollback,
            default_cursor_style: CursorStyle {
                shape: CursorShape::Block,
                blinking: settings.cursor_blink,
            },
            ..Config::default()
        }
    }

    pub fn with_settings(size: Size, settings: &TerminalSettings) -> Self {
        let signals = Listener::default();

        Self {
            term: Term::new(Self::config(settings), &size, signals.clone()),
            parser: Processor::new(),
            signals,
            size,
            prompt: Prompt::default(),
        }
    }

    /// A shorter history drops its oldest lines at once; a longer one keeps what is there and grows.
    pub fn apply_settings(&mut self, settings: &TerminalSettings) {
        self.term.set_options(Self::config(settings));
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.feed_marked(bytes);
    }

    pub(crate) fn feed_plain(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
    }

    pub(crate) fn prompt(&self) -> &Prompt {
        &self.prompt
    }

    pub(crate) fn prompt_mut(&mut self) -> &mut Prompt {
        &mut self.prompt
    }

    pub fn resize(&mut self, size: Size) {
        self.size = size;
        self.term.resize(size);
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn term(&self) -> &Term<Listener> {
        &self.term
    }

    pub fn term_mut(&mut self) -> &mut Term<Listener> {
        &mut self.term
    }

    pub fn title(&self) -> Option<String> {
        self.signals.0.borrow().title.clone()
    }

    /// The new title once per change since the last call; `Some(None)` when the program reset it.
    pub fn take_title_change(&mut self) -> Option<Option<String>> {
        let mut signals = self.signals.0.borrow_mut();

        std::mem::take(&mut signals.title_changed).then(|| signals.title.clone())
    }

    /// The grid line shown on a viewport row, `-1` being the row half-revealed above while scrolling by pixels.
    pub fn grid_line(&self, viewport: i32) -> Line {
        let grid = self.term.grid();
        let offset = i32::try_from(grid.display_offset()).unwrap_or(0);
        let top = -i32::try_from(grid.history_size()).unwrap_or(0);
        let bottom = i32::try_from(grid.screen_lines()).unwrap_or(1) - 1;

        Line((viewport - offset).clamp(top, bottom))
    }

    /// True once per bell rung since the last call.
    pub fn take_bell(&mut self) -> bool {
        std::mem::take(&mut self.signals.0.borrow_mut().bell)
    }

    /// What the program asked the terminal to answer (cursor position, device attributes), to send back as keys.
    pub fn take_replies(&mut self) -> Vec<String> {
        std::mem::take(&mut self.signals.0.borrow_mut().replies)
    }

    pub fn is_alternate(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    pub fn mode(&self) -> TermMode {
        *self.term.mode()
    }

    pub fn cursor(&self) -> (usize, usize) {
        let point = self.term.grid().cursor.point;

        (point.column.0, usize::try_from(point.line.0).unwrap_or(0))
    }

    /// Where and how to draw the cursor in viewport rows; `None` while the program hides it.
    pub fn cursor_look(&self) -> Option<CursorLook> {
        let style = self.term.cursor_style();
        let grid = self.term.grid();
        let point = grid.cursor.point;

        if !self.term.mode().contains(TermMode::SHOW_CURSOR) || style.shape == CursorShape::Hidden {
            return None;
        }

        let offset = i32::try_from(grid.display_offset()).unwrap_or(0);
        let wide = grid[point]
            .flags
            .contains(alacritty_terminal::term::cell::Flags::WIDE_CHAR);

        Some(CursorLook {
            column: point.column.0,
            line: point.line.0 + offset,
            shape: style.shape,
            blinking: style.blinking,
            wide,
        })
    }

    pub fn row_text(&self, line: i32) -> String {
        let grid = self.term.grid();
        let row = &grid[Line(line)];
        let mut text = String::with_capacity(grid.columns());

        for column in 0..grid.columns() {
            let cell = &row[Column(column)];

            if !cell
                .flags
                .contains(alacritty_terminal::term::cell::Flags::WIDE_CHAR_SPACER)
            {
                text.push(cell.c);
            }
        }

        text.trim_end().to_owned()
    }

    /// xterm's `clear()`: the cursor's row goes to the top, everything above it and the scrollback are dropped.
    pub fn clear(&mut self) {
        let (column, line) = self.cursor();

        if line > 0 {
            self.feed(format!("\x1b[{line}S\x1b[1;{}H", column + 1).as_bytes());
        }

        self.term.grid_mut().clear_history();
        self.term
            .scroll_display(alacritty_terminal::grid::Scroll::Bottom);
    }

    /// The whole output, scrollback included, as the reader would copy it.
    pub fn text(&self) -> String {
        let lines = self.lines();
        let kept = lines
            .iter()
            .rposition(|line| !line.is_empty())
            .map_or(0, |last| last + 1);

        lines[..kept].join("\n")
    }

    /// The live screen alone, whatever is scrolled into view: where a login address is printed.
    pub fn visible_lines(&self) -> Vec<String> {
        let rows = i32::try_from(self.term.grid().screen_lines()).unwrap_or(0);

        (0..rows).map(|line| self.row_text(line)).collect()
    }

    /// Scrollback then screen, top to bottom, trailing blanks trimmed.
    pub fn lines(&self) -> Vec<String> {
        let grid = self.term.grid();
        let history = i32::try_from(grid.history_size()).unwrap_or(i32::MAX);
        let screen = i32::try_from(grid.screen_lines()).unwrap_or(i32::MAX);

        (-history..screen).map(|line| self.row_text(line)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{Captured, PaneState, restore_sequence};

    fn strings(text: &[&str]) -> Vec<String> {
        text.iter().map(|line| (*line).to_owned()).collect()
    }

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

    fn drawn(sequence: &str) -> Screen {
        let mut screen = Screen::new(Size { cols: 20, rows: 3 });

        screen.feed(sequence.as_bytes());

        screen
    }

    #[test]
    fn puts_the_history_in_the_scrollback_and_the_screen_where_it_was_cursor_included() {
        let screen = drawn(&restore_sequence(&Captured {
            history: strings(&["un", "deux"]),
            saved: vec![],
            screen: strings(&["trois", "$ ls", ""]),
            state: PaneState {
                cursor_x: 4,
                cursor_y: 1,
                ..state()
            },
        }));

        assert_eq!(screen.lines(), ["un", "deux", "trois", "$ ls", ""]);
        assert!(!screen.is_alternate());
        assert_eq!(screen.cursor(), (4, 1));
    }

    #[test]
    fn brings_back_a_full_screen_program_over_the_screen_it_hides() {
        let screen = drawn(&restore_sequence(&Captured {
            history: strings(&["avant"]),
            saved: strings(&["$ turbo dev", "", ""]),
            screen: strings(&["┌ web ─┐", "│ ready│", "└──────┘"]),
            state: PaneState {
                alternate_on: 1,
                cursor_flag: 0,
                keypad_cursor_flag: 1,
                mouse_all_flag: 1,
                mouse_sgr_flag: 1,
                ..state()
            },
        }));
        let mode = screen.mode();

        assert!(screen.is_alternate());
        assert_eq!(screen.lines(), ["┌ web ─┐", "│ ready│", "└──────┘"]);
        assert!(mode.contains(TermMode::MOUSE_MOTION));
        assert!(mode.contains(TermMode::APP_CURSOR));
        assert!(mode.contains(TermMode::BRACKETED_PASTE));
    }

    #[test]
    fn a_history_setting_changed_live_trims_or_grows_the_scrollback() {
        let mut screen = Screen::new(Size { cols: 20, rows: 3 });

        for index in 0..3000 {
            screen.feed(format!("line {index}\r\n").as_bytes());
        }

        assert_eq!(screen.scroll_position().0, 2998);

        screen.apply_settings(&TerminalSettings {
            scrollback: 1000,
            ..TerminalSettings::default()
        });

        assert_eq!(screen.scroll_position().0, 1000);

        screen.apply_settings(&TerminalSettings {
            scrollback: 100_000,
            ..TerminalSettings::default()
        });

        for index in 0..5000 {
            screen.feed(format!("more {index}\r\n").as_bytes());
        }

        assert_eq!(screen.scroll_position().0, 6000);
    }

    #[test]
    fn starts_from_a_blank_terminal_so_a_reattach_never_doubles_the_scrollback() {
        let sequence = restore_sequence(&Captured {
            history: strings(&["un"]),
            saved: vec![],
            screen: strings(&["deux", "", ""]),
            state: state(),
        });
        let screen = drawn(&format!("{sequence}{sequence}"));

        assert_eq!(
            screen.lines().iter().filter(|line| *line == "un").count(),
            1
        );
    }

    #[test]
    fn rings_the_bell_and_takes_the_title() {
        let mut screen = Screen::new(Size { cols: 20, rows: 3 });

        screen.feed(b"\x1b]0;web\x07\x07");

        assert_eq!(screen.title().as_deref(), Some("web"));
        assert_eq!(screen.take_title_change(), Some(Some("web".into())));
        assert_eq!(screen.take_title_change(), None);
        assert!(screen.take_bell());
        assert!(!screen.take_bell());

        screen.feed(b"\x1b]0;web\x07");

        assert_eq!(screen.take_title_change(), None);
    }

    #[test]
    fn clears_everything_but_the_line_being_typed() {
        let mut screen = Screen::new(Size { cols: 20, rows: 3 });

        for index in 0..10 {
            screen.feed(format!("line {index}\r\n").as_bytes());
        }

        screen.feed(b"$ ls");
        screen.clear();

        assert_eq!(screen.lines(), ["$ ls", "", ""]);
        assert_eq!(screen.cursor(), (4, 0));
        assert_eq!(screen.text(), "$ ls");
    }

    #[test]
    fn follows_the_cursor_shape_and_blink_a_program_asks_for() {
        let mut screen = Screen::new(Size { cols: 20, rows: 3 });
        let start = screen.cursor_look().expect("a visible cursor");

        assert_eq!((start.shape, start.blinking), (CursorShape::Block, true));

        screen.feed(b"\x1b[6 q");

        let beam = screen.cursor_look().expect("a visible cursor");

        assert_eq!((beam.shape, beam.blinking), (CursorShape::Beam, false));

        screen.feed(b"\x1b[?25l");

        assert_eq!(screen.cursor_look(), None);
    }

    #[test]
    fn keeps_a_wide_character_whole() {
        let mut screen = Screen::new(Size { cols: 20, rows: 3 });

        screen.feed("日本 ok".as_bytes());

        assert_eq!(screen.row_text(0), "日本 ok");
    }
}
