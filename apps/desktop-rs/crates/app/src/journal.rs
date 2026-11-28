use std::collections::VecDeque;

use gpui::SharedString;
use ui::{JournalContent, JournalMarkKind, JournalPiece, JournalRow};

use crate::format::clock;
use crate::i18n::{Locale, Strings, fill};
use crate::links::addresses;

const ESCAPE: char = '\x1b';
const TAB_STOP: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: u64,
    pub text: SharedString,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    Up,
    Down,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub kind: MarkKind,
    pub at: String,
}

/// `=== pupitre up|down <RFC 3339> ===`, written by the agent at each start and stop.
pub fn mark_of(text: &str) -> Option<Mark> {
    let inner = text.strip_prefix("=== pupitre ")?.strip_suffix(" ===")?;
    let (kind, at) = inner.split_once(' ')?;

    if at.is_empty() || at.contains(char::is_whitespace) {
        return None;
    }

    let kind = match kind {
        "up" => MarkKind::Up,
        "down" => MarkKind::Down,
        _ => return None,
    };

    Some(Mark {
        kind,
        at: at.to_owned(),
    })
}

/// A line cut where its addresses sit, so the pane opens them.
fn pieces(text: &SharedString) -> Vec<JournalPiece> {
    let mut pieces = Vec::new();
    let mut from = 0;

    for range in addresses(text) {
        if range.start > from {
            pieces.push(JournalPiece::Text(
                text[from..range.start].to_owned().into(),
            ));
        }

        pieces.push(JournalPiece::Address(text[range.clone()].to_owned().into()));
        from = range.end;
    }

    if from < text.len() || pieces.is_empty() {
        pieces.push(JournalPiece::Text(text[from..].to_owned().into()));
    }

    pieces
}

/// The buffer as `ui::JournalPane` draws it: Pupitre's start and stop marks become rules with their time.
pub fn pane_rows(buffer: &JournalBuffer, strings: &Strings, locale: Locale) -> Vec<JournalRow> {
    let words = &strings.ui;

    buffer
        .rows()
        .map(|row| {
            let content = match mark_of(&row.text) {
                Some(mark) => {
                    let (kind, said) = match mark.kind {
                        MarkKind::Up if buffer.restarts_at(row) => {
                            (JournalMarkKind::Restart, words.journal_restart)
                        }
                        MarkKind::Up => (JournalMarkKind::Up, words.journal_up),
                        MarkKind::Down => (JournalMarkKind::Down, words.journal_down),
                    };
                    let time = clock(locale, &mark.at);

                    JournalContent::Mark(kind, fill(said, &[("time", &time)]).into())
                }
                None => JournalContent::Line(pieces(&row.text)),
            };

            JournalRow {
                id: row.id,
                content,
            }
        })
        .collect()
}

/// A process's journal held like a terminal holds it: carriage returns and cursor moves are honoured,
/// or every progress redraw would glue into one line; colours are dropped, the design is monochrome.
pub struct JournalBuffer {
    rows: VecDeque<Row>,
    limit: usize,
    row: usize,
    col: usize,
    next: u64,
    up_marks: VecDeque<u64>,
}

impl JournalBuffer {
    pub fn new(limit: usize) -> Self {
        Self {
            rows: VecDeque::new(),
            limit: limit.max(1),
            row: 0,
            col: 0,
            next: 1,
            up_marks: VecDeque::new(),
        }
    }

    /// A follow event is one line with its newline implied.
    pub fn write(&mut self, line: &str) {
        self.feed(line);
        self.newline();
    }

    pub fn rows(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter()
    }

    /// An `up` mark after an earlier one in what is held is a restart.
    pub fn restarts_at(&self, row: &Row) -> bool {
        self.up_marks.front().is_some_and(|first| *first < row.id)
    }

    fn feed(&mut self, text: &str) {
        let mut chars = text.chars().peekable();
        let mut run = String::new();

        while let Some(c) = chars.next() {
            if !c.is_control() || c == '\u{85}' {
                run.push(c);
                continue;
            }

            if !run.is_empty() {
                self.put(&std::mem::take(&mut run));
            }

            match c {
                '\n' => self.newline(),
                '\r' => self.col = 0,
                '\u{8}' => self.col = self.col.saturating_sub(1),
                '\t' => self.put(&" ".repeat(TAB_STOP - (self.col % TAB_STOP))),
                ESCAPE => self.escape(&mut chars),
                _ => {}
            }
        }

        if !run.is_empty() {
            self.put(&run);
        }
    }

    fn escape(&mut self, chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
        match chars.next() {
            Some('[') => self.csi(chars),
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\u{7}' || (c == ESCAPE && chars.next_if_eq(&'\\').is_some()) {
                        return;
                    }
                }
            }
            Some('(' | ')') => {
                chars.next();
            }
            _ => {}
        }
    }

    fn csi(&mut self, chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
        let mut params = String::new();

        while let Some(c) = chars.next_if(|c| c.is_ascii_digit() || *c == ';' || *c == '?') {
            params.push(c);
        }

        while chars.next_if(|c| (' '..='/').contains(c)).is_some() {}

        let Some(last) = chars.next() else {
            return;
        };

        if params.starts_with('?') {
            return;
        }

        let numbers: Vec<usize> = params
            .split(';')
            .map(|part| part.parse().unwrap_or(0))
            .collect();

        self.apply(last, &numbers);
    }

    fn apply(&mut self, last: char, params: &[usize]) {
        let first = params.first().copied().unwrap_or(0);
        let count = first.max(1);

        match last {
            'A' => self.row = self.row.saturating_sub(count),
            'B' => self.row += count,
            'C' => self.col += count,
            'D' => self.col = self.col.saturating_sub(count),
            'E' => {
                self.row += count;
                self.col = 0;
            }
            'F' => {
                self.row = self.row.saturating_sub(count);
                self.col = 0;
            }
            'G' => self.col = count - 1,
            'H' | 'f' => self.fresh_page(),
            'J' => self.erase_below(first),
            'K' => self.erase_in_line(first),
            'P' => self.splice_in_line(count, ""),
            'X' => self.splice_in_line(count, &" ".repeat(count)),
            _ => {}
        }
    }

    fn put(&mut self, run: &str) {
        self.ensured();

        let text = self.rows[self.row].text.clone();
        let length = text.chars().count();
        let added = run.chars().count();

        let filled = if self.col >= length {
            let mut filled = String::with_capacity(text.len() + run.len() + self.col - length);

            filled.push_str(&text);
            filled.extend(std::iter::repeat_n(' ', self.col - length));
            filled.push_str(run);
            filled
        } else {
            let mut kept: Vec<char> = text.chars().collect();
            let end = (self.col + added).min(kept.len());

            kept.splice(self.col..end, run.chars());
            kept.into_iter().collect()
        };

        self.replace(filled);
        self.col += added;
    }

    /// The next row only exists once text lands on it, so a journal never ends on an empty row.
    fn newline(&mut self) {
        self.row += 1;
        self.col = 0;
    }

    /// A cleared screen starts below what was written, never over it.
    fn fresh_page(&mut self) {
        self.row = self.rows.len();
        self.col = 0;
    }

    fn erase_below(&mut self, mode: usize) {
        if mode >= 2 {
            self.fresh_page();
            return;
        }

        if mode == 0 {
            self.erase_in_line(0);

            while self.rows.len() > self.row + 1 {
                if let Some(gone) = self.rows.pop_back() {
                    self.forget_mark(gone.id);
                }
            }
        }
    }

    fn erase_in_line(&mut self, mode: usize) {
        if self.row >= self.rows.len() {
            return;
        }

        let chars: Vec<char> = self.rows[self.row].text.chars().collect();

        let erased: String = match mode {
            1 => std::iter::repeat_n(' ', (self.col + 1).min(chars.len()))
                .chain(chars.iter().skip(self.col + 1).copied())
                .collect(),
            2 => String::new(),
            _ => chars.iter().take(self.col).collect(),
        };

        self.replace(erased);
    }

    fn splice_in_line(&mut self, count: usize, filler: &str) {
        let Some(row) = self.rows.get(self.row) else {
            return;
        };

        let mut chars: Vec<char> = row.text.chars().collect();

        if self.col < chars.len() {
            let end = (self.col + count).min(chars.len());

            chars.splice(self.col..end, filler.chars());
            self.replace(chars.into_iter().collect());
        }
    }

    /// Replaced, never mutated, so a screen keyed on ids only redraws what moved.
    fn replace(&mut self, text: String) {
        self.ensured();

        let row = &self.rows[self.row];

        if row.text.as_ref() == text {
            return;
        }

        let id = row.id;
        let was_up = mark_of(&row.text).is_some_and(|mark| mark.kind == MarkKind::Up);
        let is_up = mark_of(&text).is_some_and(|mark| mark.kind == MarkKind::Up);

        if was_up && !is_up {
            self.forget_mark(id);
        }

        if is_up && !was_up {
            let at = self.up_marks.partition_point(|held| *held < id);

            self.up_marks.insert(at, id);
        }

        self.rows[self.row] = Row {
            id,
            text: text.into(),
        };
    }

    fn forget_mark(&mut self, id: u64) {
        self.up_marks.retain(|held| *held != id);
    }

    fn ensured(&mut self) {
        while self.rows.len() <= self.row {
            self.rows.push_back(Row {
                id: self.next,
                text: SharedString::default(),
            });
            self.next += 1;
        }

        self.bound();
    }

    fn bound(&mut self) {
        let excess = self.rows.len().saturating_sub(self.limit);

        if excess == 0 {
            return;
        }

        for _ in 0..excess {
            if let Some(gone) = self.rows.pop_front() {
                self.forget_mark(gone.id);
            }
        }

        self.row = self.row.saturating_sub(excess);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ESC: &str = "\x1b";
    const BELL: &str = "\x07";

    fn filled(lines: &[&str], limit: usize) -> JournalBuffer {
        let mut buffer = JournalBuffer::new(limit);

        for line in lines {
            buffer.write(line);
        }

        buffer
    }

    fn texts(buffer: &JournalBuffer) -> Vec<String> {
        buffer.rows().map(|row| row.text.to_string()).collect()
    }

    #[test]
    fn keeps_one_entry_per_line_empty_ones_included() {
        assert_eq!(
            texts(&filled(&["one", "", "three"], 100)),
            ["one", "", "three"]
        );
    }

    #[test]
    fn restarts_the_line_on_carriage_return_like_a_download_counter() {
        let buffer = filled(
            &["12.8 KiB/56.5 KiB\r40.1 KiB/56.5 KiB\r56.5 KiB/56.5 KiB downloaded"],
            100,
        );

        assert_eq!(texts(&buffer), ["56.5 KiB/56.5 KiB downloaded"]);
    }

    #[test]
    fn erases_to_the_end_of_the_line_when_the_new_one_is_shorter() {
        assert_eq!(
            texts(&filled(
                &[&format!("a long progress line\r{ESC}[Kdone")],
                100
            )),
            ["done"]
        );
    }

    #[test]
    fn leaves_the_end_of_the_old_line_when_nothing_erases_it() {
        assert_eq!(texts(&filled(&["abcdef\rXY"], 100)), ["XYcdef"]);
    }

    #[test]
    fn rewrites_the_line_above_when_the_cursor_moves_up_the_way_gradle_does() {
        let buffer = filled(
            &[
                "> Task :compile",
                &format!("<=====-----> 40% EXECUTING [1s]{ESC}[1A\r{ESC}[K> Task :compile done"),
                &format!("\r{ESC}[K<======----> 50% EXECUTING [2s]"),
            ],
            100,
        );

        assert_eq!(
            texts(&buffer),
            ["> Task :compile done", "<======----> 50% EXECUTING [2s]"]
        );
    }

    #[test]
    fn drops_colours_and_the_sequences_it_does_not_follow() {
        let buffer = filled(
            &[&format!(
                "{ESC}[32mready{ESC}[0m in {ESC}[1m120 ms{ESC}[22m{ESC}[?25l{ESC}]0;title{BELL}"
            )],
            100,
        );

        assert_eq!(texts(&buffer), ["ready in 120 ms"]);
    }

    #[test]
    fn opens_a_fresh_page_when_the_process_clears_the_screen_losing_nothing() {
        let buffer = filled(
            &["first run", &format!("{ESC}[2J{ESC}[3J{ESC}[Hsecond run")],
            100,
        );

        assert_eq!(texts(&buffer), ["first run", "second run"]);
    }

    #[test]
    fn aligns_a_tab_on_the_next_column() {
        assert_eq!(texts(&filled(&["a\tb"], 100)), ["a       b"]);
    }

    #[test]
    fn caps_the_lines_at_its_limit() {
        let buffer = filled(&["1", "2", "3", "4", "5"], 3);

        assert_eq!(texts(&buffer), ["3", "4", "5"]);
    }

    #[test]
    fn a_rewritten_line_keeps_its_identity() {
        let mut buffer = filled(&["kept", "rewritten"], 100);
        let before: Vec<Row> = buffer.rows().cloned().collect();

        buffer.write(&format!("{ESC}[1A\r{ESC}[Knew"));

        let after: Vec<Row> = buffer.rows().cloned().collect();

        assert_eq!(after[0], before[0]);
        assert_eq!(after[1].id, before[1].id);
        assert_eq!(after[1].text.as_ref(), "new");
    }

    #[test]
    fn rows_cut_at_the_front_keep_rising_ids() {
        let mut buffer = filled(&["1", "2", "3"], 3);

        buffer.write("4");
        buffer.write("5");

        let ids: Vec<u64> = buffer.rows().map(|row| row.id).collect();

        assert_eq!(texts(&buffer), ["3", "4", "5"]);
        assert!(ids.windows(2).all(|pair| pair[1] == pair[0] + 1));
    }

    #[test]
    fn marks_read_a_start_and_a_stop() {
        assert_eq!(
            mark_of("=== pupitre up 2026-09-18T10:00:05Z ==="),
            Some(Mark {
                kind: MarkKind::Up,
                at: "2026-09-18T10:00:05Z".to_owned()
            })
        );
        assert_eq!(
            mark_of("=== pupitre down 2026-09-18T10:00:01Z ===").map(|mark| mark.kind),
            Some(MarkKind::Down)
        );
        assert_eq!(mark_of("=== pupitre up ==="), None);
        assert_eq!(mark_of("hello"), None);
    }

    #[test]
    fn a_second_start_reads_as_a_restart() {
        let buffer = filled(
            &[
                "=== pupitre up 2026-09-18T10:00:05Z ===",
                "ready",
                "=== pupitre up 2026-09-18T10:05:00Z ===",
            ],
            100,
        );
        let rows: Vec<&Row> = buffer.rows().collect();

        assert!(!buffer.restarts_at(rows[0]));
        assert!(buffer.restarts_at(rows[2]));
    }
}
