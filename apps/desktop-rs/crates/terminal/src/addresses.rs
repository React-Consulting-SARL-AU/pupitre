use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::Column;
use alacritty_terminal::term::cell::Flags;

use crate::folded::{FoldedLine, ScreenRow, fold_rows, locate};
use crate::screen::Screen;

const SCHEMES: [&str; 4] = ["https://", "http://", "ssh://", "file://"];
const BODY_MIN: usize = 4;
const BODY_MAX: usize = 2048;
/// Rows read on either side of the hovered one; an address rarely spans more.
const REACH: i32 = 32;

/// Cells of one viewport row an address covers, `to` exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub line: i32,
    pub from: usize,
    pub to: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub url: String,
    pub spans: Vec<Span>,
}

impl Address {
    pub fn covers(&self, column: usize, line: i32) -> bool {
        self.spans
            .iter()
            .any(|span| span.line == line && (span.from..span.to).contains(&column))
    }
}

fn ends_body(character: char) -> bool {
    character.is_whitespace() || matches!(character, '"' | '\'' | '<' | '>' | '`')
}

fn count(text: &str, glyph: char) -> usize {
    text.chars().filter(|character| *character == glyph).count()
}

/// A closing bracket only belongs to the address when it closes one opened inside it.
pub fn trimmed_address(raw: &str) -> &str {
    let trailing: &[char] = &['.', ',', ';', ':', '!', '?', '\'', '"'];
    let mut address = raw.trim_end_matches(trailing);

    while address.ends_with(')') && count(address, '(') < count(address, ')') {
        address = address[..address.len() - 1].trim_end_matches(trailing);
    }

    address
}

/// Every address in a text, with the character it starts at.
pub fn addresses_in(text: &str) -> Vec<(usize, String)> {
    let characters: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut at = 0;

    while at < characters.len() {
        let scheme = SCHEMES.iter().find(|scheme| {
            scheme
                .chars()
                .enumerate()
                .all(|(offset, character)| characters.get(at + offset) == Some(&character))
        });
        let Some(scheme) = scheme else {
            at += 1;

            continue;
        };
        let body_start = at + scheme.len();
        let body = characters[body_start..]
            .iter()
            .take_while(|character| !ends_body(**character))
            .take(BODY_MAX)
            .count();

        if body < BODY_MIN {
            at += 1;

            continue;
        }

        let end = body_start + body;
        let raw: String = characters[at..end].iter().collect();

        found.push((at, trimmed_address(&raw).to_owned()));
        at = end;
    }

    found
}

struct ReadRow {
    row: ScreenRow,
    columns: Vec<usize>,
}

impl Screen {
    fn read_row(&self, line: i32) -> ReadRow {
        let grid = self.term().grid();
        let cells = &grid[self.grid_line(line)];
        let mut text = String::new();
        let mut columns = Vec::new();
        let mut width = 0;

        for column in 0..grid.columns() {
            let cell = &cells[Column(column)];

            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }

            let mut characters = vec![cell.c];

            characters.extend(cell.zerowidth().unwrap_or_default());

            for character in &characters {
                text.push(*character);
                columns.push(column);
            }

            if !cell.c.is_whitespace() {
                width = column
                    + if cell.flags.contains(Flags::WIDE_CHAR) {
                        2
                    } else {
                        1
                    };
            }
        }

        let kept = text.trim_end().to_owned();

        columns.truncate(kept.chars().count());

        ReadRow {
            row: ScreenRow { text: kept, width },
            columns,
        }
    }

    fn spans(&self, from: (i32, usize), to: (i32, usize)) -> Vec<Span> {
        let cols = self.term().grid().columns();

        (from.0..=to.0)
            .map(|line| Span {
                line,
                from: if line == from.0 { from.1 } else { 0 },
                to: if line == to.0 { to.1 + 1 } else { cols },
            })
            .collect()
    }

    /// TUIs such as Codex or Claude write each row themselves, so an address cut over several rows is read back whole.
    pub fn address_at(&self, column: usize, line: i32) -> Option<Address> {
        let (history, offset) = self.scroll_position();
        let rows = i32::try_from(self.term().grid().screen_lines()).unwrap_or(0);
        let top = i32::try_from(offset).unwrap_or(0) - i32::try_from(history).unwrap_or(0);
        let bottom = rows - 1 + i32::try_from(offset).unwrap_or(0);
        let first = (line - REACH).max(top);
        let last = (line + REACH).min(bottom);
        let read: Vec<ReadRow> = (first..=last).map(|at| self.read_row(at)).collect();
        let screen_rows: Vec<ScreenRow> = read.iter().map(|row| row.row.clone()).collect();
        let target = usize::try_from(line - first).ok()?;
        let cell_of = |folded: &FoldedLine, offset: usize| {
            let (row, character) = locate(folded, offset)?;
            let column = *read.get(row)?.columns.get(character)?;

            Some((first + i32::try_from(row).ok()?, column))
        };

        for folded in fold_rows(&screen_rows, self.term().grid().columns()) {
            if !folded.pieces.iter().any(|piece| piece.row == target) {
                continue;
            }

            for (start, url) in addresses_in(&folded.text) {
                let length = url.chars().count();
                let (Some(from), Some(to)) = (
                    cell_of(&folded, start),
                    cell_of(&folded, start + length - 1),
                ) else {
                    continue;
                };
                let address = Address {
                    url,
                    spans: self.spans(from, to),
                };

                if address.covers(column, line) {
                    return Some(address);
                }
            }
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::Size;

    #[test]
    fn trims_punctuation_and_unopened_brackets() {
        assert_eq!(trimmed_address("https://a.test/x."), "https://a.test/x");
        assert_eq!(
            trimmed_address("https://a.test/(x))."),
            "https://a.test/(x)"
        );
        assert_eq!(trimmed_address("https://a.test/x),"), "https://a.test/x");
    }

    #[test]
    fn finds_every_scheme_the_app_opens() {
        let found = addresses_in(
            "see http://localhost:3000/a, ssh://dev@box and file:///tmp/x 'https://q.test'",
        );
        let urls: Vec<&str> = found.iter().map(|(_, url)| url.as_str()).collect();

        assert_eq!(
            urls,
            [
                "http://localhost:3000/a",
                "ssh://dev@box",
                "file:///tmp/x",
                "https://q.test"
            ]
        );
        assert_eq!(found[0].0, 4);
        assert!(addresses_in("https://ab").is_empty());
    }

    #[test]
    fn reads_an_address_under_the_mouse_even_when_the_terminal_wrapped_it() {
        let mut screen = Screen::new(Size { cols: 20, rows: 4 });

        screen.feed(b"go https://example.test/a/long/path now");

        let address = screen
            .address_at(5, 1)
            .expect("an address on the second row");

        assert_eq!(address.url, "https://example.test/a/long/path");
        assert_eq!(
            address.spans,
            [
                Span {
                    line: 0,
                    from: 3,
                    to: 20
                },
                Span {
                    line: 1,
                    from: 0,
                    to: 15
                },
            ]
        );
        assert_eq!(screen.address_at(1, 0), None);
        assert_eq!(screen.address_at(17, 1), None);
    }
}
