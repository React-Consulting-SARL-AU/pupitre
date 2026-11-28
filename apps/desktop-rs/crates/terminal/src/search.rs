use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;

use crate::addresses::Span;
use crate::screen::Screen;

/// One occurrence, from its first cell to its last, both in grid lines (negative in the scrollback).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    pub start: (i32, usize),
    pub end: (i32, usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Next,
    Previous,
}

/// Plain text, case ignored, across the lines the terminal wrapped: what the Electron search bar finds.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Search {
    query: String,
    matches: Vec<Match>,
    current: Option<usize>,
}

fn folded(character: char) -> char {
    character.to_lowercase().next().unwrap_or(character)
}

impl Screen {
    pub fn find_all(&self, query: &str) -> Vec<Match> {
        let needle: Vec<char> = query.chars().map(folded).collect();

        if needle.is_empty() {
            return Vec::new();
        }

        let grid = self.term().grid();
        let top = -i32::try_from(grid.history_size()).unwrap_or(0);
        let bottom = i32::try_from(grid.screen_lines()).unwrap_or(0);
        let columns = grid.columns();
        let mut matches = Vec::new();
        let mut text: Vec<char> = Vec::new();
        let mut cells: Vec<(i32, usize)> = Vec::new();

        for line in top..bottom {
            let row = &grid[Line(line)];

            for column in 0..columns {
                let cell = &row[Column(column)];

                if !cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    text.push(folded(cell.c));
                    cells.push((line, column));
                }
            }

            let wraps = row[Column(columns - 1)].flags.contains(Flags::WRAPLINE);

            if wraps && line + 1 < bottom {
                continue;
            }

            let mut at = 0;

            while at + needle.len() <= text.len() {
                if text[at..at + needle.len()] == needle[..] {
                    matches.push(Match {
                        start: cells[at],
                        end: cells[at + needle.len() - 1],
                    });
                    at += needle.len();
                } else {
                    at += 1;
                }
            }

            text.clear();
            cells.clear();
        }

        matches
    }

    /// Scrolls the least that brings a grid line into view.
    pub fn reveal(&mut self, line: i32) {
        let (_, offset) = self.scroll_position();
        let offset = i32::try_from(offset).unwrap_or(0);
        let rows = i32::from(self.size().rows);
        let viewport = line + offset;

        if viewport < 0 {
            self.scroll(-viewport);
        } else if viewport >= rows {
            self.scroll(rows - 1 - viewport);
        }
    }
}

impl Search {
    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn count(&self) -> usize {
        self.matches.len()
    }

    /// One-based, for "3 of 12".
    pub fn position(&self) -> Option<usize> {
        self.current.map(|index| index + 1)
    }

    pub fn current(&self) -> Option<Match> {
        self.current
            .and_then(|index| self.matches.get(index).copied())
    }

    /// A new query starts from the top of what is shown, as typing does in the Electron bar.
    pub fn set_query(&mut self, screen: &mut Screen, query: &str) {
        self.query = query.to_owned();
        self.matches = screen.find_all(query);

        let (_, offset) = screen.scroll_position();
        let top = -i32::try_from(offset).unwrap_or(0);

        self.current = self
            .matches
            .iter()
            .position(|found| found.start.0 >= top)
            .or_else(|| (!self.matches.is_empty()).then_some(0));
        self.reveal(screen);
    }

    /// New output moved the text: the matches are read again, the current one kept by its place in the list.
    pub fn refresh(&mut self, screen: &Screen) {
        if self.query.is_empty() {
            return;
        }

        self.matches = screen.find_all(&self.query);
        self.current = self
            .current
            .map(|index| index.min(self.matches.len().saturating_sub(1)))
            .filter(|_| !self.matches.is_empty());
    }

    pub fn step(&mut self, screen: &mut Screen, direction: Direction) {
        let count = self.matches.len();

        if count == 0 {
            return;
        }

        self.current = Some(match (self.current, direction) {
            (None, _) => 0,
            (Some(index), Direction::Next) => (index + 1) % count,
            (Some(index), Direction::Previous) => (index + count - 1) % count,
        });
        self.reveal(screen);
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    fn reveal(&self, screen: &mut Screen) {
        if let Some(found) = self.current() {
            screen.reveal(found.start.0);
        }
    }

    /// The cells of every match on the viewport rows, with whether it is the current one.
    pub fn spans(&self, screen: &Screen, first: i32, last: i32) -> Vec<(Span, bool)> {
        let (_, offset) = screen.scroll_position();
        let offset = i32::try_from(offset).unwrap_or(0);
        let columns = usize::from(screen.size().cols);
        let mut spans = Vec::new();

        for (index, found) in self.matches.iter().enumerate() {
            let (start, end) = (found.start.0 + offset, found.end.0 + offset);

            if end < first || start > last {
                continue;
            }

            for line in start.max(first)..=end.min(last) {
                let from = if line == start { found.start.1 } else { 0 };
                let to = if line == end {
                    found.end.1 + 1
                } else {
                    columns
                };

                spans.push((Span { line, from, to }, self.current == Some(index)));
            }
        }

        spans
    }

    /// Where the matches sit along the whole scrollback, from 0 (oldest) to 1 (live bottom), for the scrollbar's marks.
    pub fn marks(&self, screen: &Screen) -> Vec<(f32, bool)> {
        let (history, _) = screen.scroll_position();
        let total = (history + usize::from(screen.size().rows)).max(1) as f32;
        let history = i32::try_from(history).unwrap_or(0);

        self.matches
            .iter()
            .enumerate()
            .map(|(index, found)| {
                (
                    (found.start.0 + history) as f32 / total,
                    self.current == Some(index),
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::Size;

    fn screen(rows: u16, text: &str) -> Screen {
        let mut screen = Screen::new(Size { cols: 20, rows });

        screen.feed(text.as_bytes());

        screen
    }

    #[test]
    fn finds_text_case_ignored_even_across_a_wrapped_line() {
        let screen = screen(4, "Error: one\r\nan ERROR came at error");

        let found = screen.find_all("error");

        assert_eq!(found.len(), 3);
        assert_eq!(
            found[0],
            Match {
                start: (0, 0),
                end: (0, 4)
            }
        );
        assert_eq!(
            found[1],
            Match {
                start: (1, 3),
                end: (1, 7)
            }
        );
        assert_eq!(
            found[2],
            Match {
                start: (1, 17),
                end: (2, 1)
            }
        );
        assert!(screen.find_all("").is_empty());
    }

    #[test]
    fn steps_through_matches_both_ways_and_wraps() {
        let mut screen = screen(4, "a x\r\nb x\r\nc x");
        let mut search = Search::default();

        search.set_query(&mut screen, "x");

        assert_eq!((search.position(), search.count()), (Some(1), 3));

        search.step(&mut screen, Direction::Previous);

        assert_eq!(search.position(), Some(3));

        search.step(&mut screen, Direction::Next);

        assert_eq!(search.position(), Some(1));
    }

    #[test]
    fn scrolls_a_match_in_the_scrollback_into_view() {
        let mut lines = String::from("needle\r\n");

        for index in 0..20 {
            lines.push_str(&format!("line {index}\r\n"));
        }

        let mut screen = screen(4, &lines);
        let mut search = Search::default();

        search.set_query(&mut screen, "needle");

        let found = search.current().expect("one match");
        let (_, offset) = screen.scroll_position();

        assert_eq!(found.start.0 + i32::try_from(offset).unwrap_or(0), 0);
        assert_eq!(
            search.spans(&screen, 0, 3),
            [(
                Span {
                    line: 0,
                    from: 0,
                    to: 6
                },
                true
            )]
        );
        assert_eq!(search.marks(&screen), [(0., true)]);
    }
}
