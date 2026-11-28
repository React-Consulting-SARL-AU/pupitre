use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};

use crate::screen::Screen;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Granularity {
    Cell,
    Word,
    Line,
}

impl Granularity {
    pub fn from_clicks(clicks: usize) -> Self {
        match clicks {
            0 | 1 => Self::Cell,
            2 => Self::Word,
            _ => Self::Line,
        }
    }
}

impl Screen {
    /// A viewport cell, scrollback included: the selection follows the text, not the window.
    fn grid_point(&self, column: usize, line: i32) -> Point {
        let columns = self.term().grid().columns();

        Point::new(
            self.grid_line(line),
            Column(column.min(columns.saturating_sub(1))),
        )
    }

    pub fn select(&mut self, column: usize, line: i32, right_half: bool, granularity: Granularity) {
        let kind = match granularity {
            Granularity::Cell => SelectionType::Simple,
            Granularity::Word => SelectionType::Semantic,
            Granularity::Line => SelectionType::Lines,
        };
        let point = self.grid_point(column, line);
        let side = if right_half { Side::Right } else { Side::Left };

        self.term_mut().selection = Some(Selection::new(kind, point, side));
    }

    pub fn extend_selection(&mut self, column: usize, line: i32, right_half: bool) {
        let point = self.grid_point(column, line);
        let side = if right_half { Side::Right } else { Side::Left };

        if let Some(selection) = self.term_mut().selection.as_mut() {
            selection.update(point, side);
        }
    }

    /// From the first line of the scrollback to the last of the screen.
    pub fn select_all(&mut self) {
        let grid = self.term().grid();
        let top = Point::new(
            alacritty_terminal::index::Line(-i32::try_from(grid.history_size()).unwrap_or(0)),
            Column(0),
        );
        let bottom = Point::new(
            alacritty_terminal::index::Line(i32::try_from(grid.screen_lines()).unwrap_or(1) - 1),
            Column(grid.columns().saturating_sub(1)),
        );
        let mut selection = Selection::new(SelectionType::Simple, top, Side::Left);

        selection.update(bottom, Side::Right);
        self.term_mut().selection = Some(selection);
    }

    pub fn clear_selection(&mut self) {
        self.term_mut().selection = None;
    }

    pub fn selected_text(&self) -> Option<String> {
        self.term()
            .selection_to_string()
            .filter(|text| !text.is_empty())
    }

    /// The selected columns of one viewport row, inclusive.
    pub fn selected_columns(&self, line: i32) -> Option<(usize, usize)> {
        let term = self.term();
        let range = term.selection.as_ref()?.to_range(term)?;
        let grid = term.grid();
        let at = self.grid_line(line);

        if at < range.start.line || at > range.end.line {
            return None;
        }

        let from = if at == range.start.line {
            range.start.column.0
        } else {
            0
        };
        let to = if at == range.end.line {
            range.end.column.0
        } else {
            grid.columns().saturating_sub(1)
        };

        (from <= to).then_some((from, to))
    }

    /// Positive goes back into the scrollback.
    pub fn scroll(&mut self, lines: i32) {
        self.term_mut().scroll_display(Scroll::Delta(lines));
    }

    pub fn scroll_to_bottom(&mut self) {
        self.term_mut().scroll_display(Scroll::Bottom);
    }

    /// One character per column of a viewport row, a wide character's second cell left blank.
    pub fn columns(&self, line: i32) -> Vec<char> {
        let grid = self.term().grid();
        let row = &grid[self.grid_line(line)];

        (0..grid.columns())
            .map(|column| row[Column(column)].c)
            .collect()
    }

    /// Lines above the viewport, and how many of them are scrolled into view.
    pub fn scroll_position(&self) -> (usize, usize) {
        let grid = self.term().grid();

        (grid.history_size(), grid.display_offset())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::Size;

    fn screen(bytes: &[u8]) -> Screen {
        let mut screen = Screen::new(Size { cols: 30, rows: 3 });

        screen.feed(bytes);

        screen
    }

    #[test]
    fn selects_everything_the_terminal_holds() {
        let mut screen = screen(b"one\r\ntwo\r\nthree\r\nfour");

        screen.select_all();

        assert_eq!(
            screen.selected_text().as_deref(),
            Some("one\ntwo\nthree\nfour")
        );
    }

    #[test]
    fn selects_cell_by_cell_across_rows() {
        let mut screen = screen(b"hello world\r\nsecond line");

        screen.select(6, 0, false, Granularity::Cell);
        screen.extend_selection(5, 1, true);

        assert_eq!(screen.selected_text().as_deref(), Some("world\nsecond"));
        assert_eq!(screen.selected_columns(0), Some((6, 29)));
        assert_eq!(screen.selected_columns(1), Some((0, 5)));
        assert_eq!(screen.selected_columns(2), None);
    }

    #[test]
    fn selects_a_word_on_double_click_and_a_line_on_triple_click() {
        let mut screen = screen(b"cargo test --release");

        screen.select(7, 0, false, Granularity::from_clicks(2));

        assert_eq!(screen.selected_text().as_deref(), Some("test"));

        screen.select(7, 0, false, Granularity::from_clicks(3));

        assert_eq!(
            screen.selected_text().as_deref(),
            Some("cargo test --release\n")
        );
    }

    #[test]
    fn scrolls_back_into_history_and_keeps_the_selection_on_its_text() {
        let mut screen = screen(b"one\r\ntwo\r\nthree\r\nfour\r\nfive");

        screen.scroll(2);

        assert_eq!(screen.scroll_position(), (2, 2));

        screen.select(0, 0, false, Granularity::Line);
        screen.scroll_to_bottom();

        assert_eq!(screen.selected_text().as_deref(), Some("one\n"));
        assert_eq!(screen.scroll_position(), (2, 0));
    }
}
