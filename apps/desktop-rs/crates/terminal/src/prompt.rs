use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use url::Url;

use crate::screen::Screen;

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
const OSC_START: u8 = b']';
const STRING_END: u8 = b'\\';

/// Where the shell's prompt ends and what it said about itself, read from the OSC 133 and OSC 7 marks the
/// `.zshrc` block the agent writes emits; a prompt is never guessed from its drawing.
#[derive(Debug, Default)]
pub struct Prompt {
    pending: Pending,
    /// The prompt's end, counted from the top of the scrollback, so new output does not move it.
    mark: Option<(usize, usize)>,
    typing: bool,
    dir: Option<String>,
    commands: Vec<String>,
}

#[derive(Debug, Default)]
enum Pending {
    #[default]
    Text,
    Escape,
    Osc(Vec<u8>),
    OscEscape(Vec<u8>),
}

enum Mark {
    Input,
    Command,
    Done,
    Dir(String),
}

fn mark_of(data: &[u8]) -> Option<Mark> {
    let text = String::from_utf8_lossy(data);
    let (code, rest) = text.split_once(';').unwrap_or((&text, ""));

    match code {
        "133" => match rest.split(';').next() {
            Some("B") => Some(Mark::Input),
            Some("C") => Some(Mark::Command),
            Some("D") => Some(Mark::Done),
            _ => None,
        },
        "7" => Url::parse(rest).ok().map(|url| {
            let path = url.path();
            let decoded = percent_decoded(path);

            Mark::Dir(decoded)
        }),
        _ => None,
    }
}

fn percent_decoded(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;

    while at < bytes.len() {
        let hex = bytes
            .get(at + 1..at + 3)
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());

        match (bytes[at], hex) {
            (b'%', Some(value)) => {
                out.push(value);
                at += 3;
            }
            (byte, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }

    String::from_utf8_lossy(&out).into_owned()
}

impl Prompt {
    /// Steps over one byte; a mark completed by it comes back, to be acted on once the bytes up to it are drawn.
    fn step(&mut self, byte: u8) -> Option<Mark> {
        let (next, done) = match (std::mem::take(&mut self.pending), byte) {
            (Pending::Text, ESC) => (Pending::Escape, None),
            (Pending::Text, _) => (Pending::Text, None),
            (Pending::Escape, OSC_START) => (Pending::Osc(Vec::new()), None),
            (Pending::Escape, ESC) => (Pending::Escape, None),
            (Pending::Escape, _) => (Pending::Text, None),
            (Pending::Osc(data), BEL) => (Pending::Text, mark_of(&data)),
            (Pending::Osc(data), ESC) => (Pending::OscEscape(data), None),
            (Pending::Osc(mut data), byte) => {
                data.push(byte);
                (Pending::Osc(data), None)
            }
            (Pending::OscEscape(data), STRING_END) => (Pending::Text, mark_of(&data)),
            (Pending::OscEscape(_), _) => (Pending::Text, None),
        };

        self.pending = next;

        done
    }
}

impl Screen {
    /// Plays bytes in, stopping at each prompt mark to note where the cursor stands then.
    pub(crate) fn feed_marked(&mut self, bytes: &[u8]) {
        let mut from = 0;

        for (at, byte) in bytes.iter().enumerate() {
            let Some(mark) = self.prompt_mut().step(*byte) else {
                continue;
            };

            self.feed_plain(&bytes[from..=at]);
            from = at + 1;
            self.marked(mark);
        }

        self.feed_plain(&bytes[from..]);
    }

    fn marked(&mut self, mark: Mark) {
        match mark {
            Mark::Input => {
                let (column, line) = self.cursor();
                let history = self.term().grid().history_size();
                let prompt = self.prompt_mut();

                prompt.mark = Some((history + line, column));
                prompt.typing = true;
            }
            Mark::Command => {
                if let Some(line) = self.prompt_line() {
                    self.prompt_mut().commands.push(line);
                }

                self.prompt_mut().typing = false;
            }
            Mark::Done => self.prompt_mut().typing = false,
            Mark::Dir(dir) => self.prompt_mut().dir = Some(dir),
        }
    }

    /// The folder the shell reported last, by OSC 7.
    pub fn dir(&self) -> Option<&str> {
        self.prompt().dir.as_deref()
    }

    /// Lines the reader ran since the last call, as the prompt held them.
    pub fn take_commands(&mut self) -> Vec<String> {
        std::mem::take(&mut self.prompt_mut().commands)
    }

    /// What is typed after the prompt, up to the cursor; `None` while a program runs or in a full-screen one.
    pub fn prompt_line(&self) -> Option<String> {
        let prompt = self.prompt();
        let (absolute, column) = prompt
            .mark
            .filter(|_| prompt.typing && !self.is_alternate())?;
        let grid = self.term().grid();
        let history = grid.history_size();
        let start = i32::try_from(absolute).ok()? - i32::try_from(history).ok()?;
        let (end_column, end) = self.cursor();
        let end = i32::try_from(end).ok()?;

        if start < -i32::try_from(history).ok()? || end < start {
            return None;
        }

        let mut text = String::new();

        for line in start..=end {
            let row = &grid[Line(line)];
            let from = if line == start { column } else { 0 };
            let to = if line == end {
                end_column
            } else {
                grid.columns()
            };

            for at in from..to.min(grid.columns()) {
                text.push(row[Column(at)].c);
            }
        }

        Some(text)
    }

    /// The cursor stands at the end of the typed line, with nothing after it on the screen.
    pub fn at_end_of_line(&self) -> bool {
        let grid = self.term().grid();
        let (column, line) = self.cursor();
        let row = &grid[Line(i32::try_from(line).unwrap_or(0))];

        (column..grid.columns()).all(|at| row[Column(at)].c == ' ')
    }
}

#[cfg(test)]
mod tests {
    use crate::screen::{Screen, Size};

    fn shell() -> Screen {
        let mut screen = Screen::new(Size { cols: 20, rows: 4 });

        screen.feed(b"\x1b]7;file://box/home/dev/my%20app\x07$ \x1b]133;B\x07");

        screen
    }

    #[test]
    fn reads_what_is_typed_after_the_prompt_and_the_folder_the_shell_reported() {
        let mut screen = shell();

        screen.feed(b"git st");

        assert_eq!(screen.prompt_line().as_deref(), Some("git st"));
        assert_eq!(screen.dir(), Some("/home/dev/my app"));
        assert!(screen.at_end_of_line());

        screen.feed(b"atus\x1b]133;C\x1b\\\r\nOn branch main\r\n");

        assert_eq!(screen.take_commands(), ["git status"]);
        assert_eq!(screen.prompt_line(), None);
    }

    #[test]
    fn follows_a_typed_line_that_wraps_and_a_mark_cut_between_two_reads() {
        let mut screen = Screen::new(Size { cols: 10, rows: 4 });

        screen.feed(b"$ \x1b]13");
        screen.feed(b"3;B\x07");
        screen.feed(b"echo 0123456789");

        assert_eq!(screen.prompt_line().as_deref(), Some("echo 0123456789"));
    }
}
