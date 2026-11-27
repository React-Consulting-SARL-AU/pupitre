use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::Column;
use alacritty_terminal::term::TermDamage;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};

use crate::screen::{Listener, Screen};

include!(concat!(env!("OUT_DIR"), "/ansi.rs"));

const CUBE_STEPS: [u32; 6] = [0x00, 0x5f, 0x87, 0xaf, 0xd7, 0xff];

/// Keeps an ANSI palette because Claude Code, Codex and CLI tools depend on it; the rest comes from the theme's tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub ansi: [u32; 16],
    pub foreground: u32,
    pub background: u32,
}

impl Palette {
    pub fn light(foreground: u32, background: u32) -> Self {
        Self {
            ansi: ANSI_LIGHT,
            foreground,
            background,
        }
    }

    pub fn dark(foreground: u32, background: u32) -> Self {
        Self {
            ansi: ANSI_DARK,
            foreground,
            background,
        }
    }

    fn indexed(&self, index: u8) -> u32 {
        match index {
            0..=15 => self.ansi[usize::from(index)],
            16..=231 => {
                let cube = u32::from(index - 16);
                let step = |value: u32| CUBE_STEPS[value as usize];

                (step(cube / 36) << 16) | (step(cube / 6 % 6) << 8) | step(cube % 6)
            }
            _ => {
                let grey = 8 + 10 * u32::from(index - 232);

                (grey << 16) | (grey << 8) | grey
            }
        }
    }

    fn named(&self, named: NamedColor) -> u32 {
        match named {
            NamedColor::Foreground | NamedColor::BrightForeground | NamedColor::DimForeground => {
                self.foreground
            }
            NamedColor::Background => self.background,
            NamedColor::Cursor => self.foreground,
            other => {
                let index = other as usize;
                let dim = (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize)
                    .contains(&index)
                    .then(|| index - NamedColor::DimBlack as usize);

                self.ansi[dim.unwrap_or(index).min(15)]
            }
        }
    }

    fn resolve(&self, color: Color, overrides: &alacritty_terminal::term::color::Colors) -> u32 {
        let rgb = |Rgb { r, g, b }: Rgb| (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);

        match color {
            Color::Spec(spec) => rgb(spec),
            Color::Indexed(index) => {
                overrides[usize::from(index)].map_or_else(|| self.indexed(index), rgb)
            }
            Color::Named(named) => overrides[named].map_or_else(|| self.named(named), rgb),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    pub foreground: u32,
    pub background: Option<u32>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
    pub dim: bool,
}

/// Consecutive cells of one style, shaped as one piece of text; a wide character is a run of its own, two cells across.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub column: usize,
    pub cells: usize,
    pub text: String,
    pub style: Style,
    pub wide: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub line: i32,
    pub runs: Vec<Run>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Damage {
    Full,
    Rows(Vec<usize>),
}

fn style_of(
    cell: &Cell,
    palette: &Palette,
    overrides: &alacritty_terminal::term::color::Colors,
) -> Style {
    let mut foreground = palette.resolve(cell.fg, overrides);
    let mut background = match cell.bg {
        Color::Named(NamedColor::Background) => None,
        other => Some(palette.resolve(other, overrides)),
    };

    if cell.flags.contains(Flags::INVERSE) {
        let behind = background.unwrap_or(palette.background);

        background = Some(foreground);
        foreground = behind;
    }

    Style {
        foreground,
        background,
        bold: cell.flags.contains(Flags::BOLD),
        italic: cell.flags.contains(Flags::ITALIC),
        underline: cell.flags.intersects(Flags::ALL_UNDERLINES),
        strikeout: cell.flags.contains(Flags::STRIKEOUT),
        dim: cell.flags.contains(Flags::DIM),
    }
}

impl Screen {
    /// Rows the program touched since the last call, in viewport lines; a scroll or a resize is full.
    pub fn take_damage(&mut self) -> Damage {
        let term = self.term_mut();
        let damage = match term.damage() {
            TermDamage::Full => Damage::Full,
            TermDamage::Partial(lines) => Damage::Rows(lines.map(|bounds| bounds.line).collect()),
        };

        term.reset_damage();

        damage
    }

    /// One viewport row as styled runs: what the painted view shapes in one call per run.
    pub fn row(&self, line: i32, palette: &Palette) -> Row {
        let term: &alacritty_terminal::Term<Listener> = self.term();
        let grid = term.grid();
        let cells = &grid[self.grid_line(line)];
        let overrides = term.colors();
        let mut runs: Vec<Run> = Vec::new();

        for column in 0..grid.columns() {
            let cell = &cells[Column(column)];

            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                if let Some(last) = runs.last_mut() {
                    last.cells += 1;
                }

                continue;
            }

            let style = style_of(cell, palette, overrides);
            let wide = cell.flags.contains(Flags::WIDE_CHAR);
            let joins_last = runs
                .last()
                .is_some_and(|last| last.style == style && !last.wide && !wide);

            match runs.last_mut() {
                Some(last) if joins_last => {
                    last.text.push(cell.c);
                    last.cells += 1;
                }
                _ => runs.push(Run {
                    column,
                    cells: 1,
                    text: cell.c.to_string(),
                    style,
                    wide,
                }),
            }

            if let Some(zerowidth) = cell.zerowidth()
                && let Some(last) = runs.last_mut()
            {
                last.text.extend(zerowidth);
            }
        }

        Row { line, runs }
    }

    pub fn rows(&self, palette: &Palette) -> Vec<Row> {
        let rows = i32::try_from(self.term().grid().screen_lines()).unwrap_or(0);

        (0..rows).map(|line| self.row(line, palette)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::Size;

    fn palette() -> Palette {
        Palette::dark(0xf5f5f5, 0x101010)
    }

    fn screen(bytes: &[u8]) -> Screen {
        let mut screen = Screen::new(Size { cols: 20, rows: 3 });

        screen.feed(bytes);

        screen
    }

    #[test]
    fn takes_the_ansi_palette_from_the_design_tokens() {
        assert_eq!(ANSI_DARK[1], 0xe8705a);
        assert_eq!(ANSI_LIGHT[15], 0x0a0a0a);
    }

    #[test]
    fn groups_cells_of_one_style_into_one_run_with_true_colour_and_attributes() {
        let screen = screen(b"ab\x1b[1;31mcd\x1b[0;3;38;2;1;2;3mef\x1b[0m");
        let row = screen.row(0, &palette());

        assert_eq!(row.runs[0].text, "ab");
        assert_eq!(row.runs[0].style.foreground, 0xf5f5f5);
        assert_eq!(row.runs[1].text, "cd");
        assert_eq!(row.runs[1].style.foreground, ANSI_DARK[1]);
        assert!(row.runs[1].style.bold);
        assert_eq!(row.runs[2].text, "ef");
        assert_eq!(row.runs[2].style.foreground, 0x010203);
        assert!(row.runs[2].style.italic);
    }

    #[test]
    fn maps_the_256_colour_cube_and_the_grey_ramp() {
        let palette = palette();

        assert_eq!(palette.indexed(196), 0xff0000);
        assert_eq!(palette.indexed(232), 0x080808);
        assert_eq!(palette.indexed(4), ANSI_DARK[4]);
    }

    #[test]
    fn swaps_the_colours_of_an_inverse_cell() {
        let screen = screen(b"\x1b[7mx");
        let style = screen.row(0, &palette()).runs[0].style;

        assert_eq!(style.foreground, 0x101010);
        assert_eq!(style.background, Some(0xf5f5f5));
    }

    #[test]
    fn gives_a_wide_character_a_run_of_its_own_two_cells_across() {
        let screen = screen("a日x".as_bytes());
        let runs = screen.row(0, &palette()).runs;

        assert_eq!(runs[0].text, "a");
        assert_eq!(
            (runs[1].text.as_str(), runs[1].cells, runs[1].wide),
            ("日", 2, true)
        );
        assert_eq!(
            (runs[2].column, runs[2].text.chars().next()),
            (3, Some('x'))
        );
    }

    #[test]
    fn reports_only_the_rows_a_program_or_the_cursor_touched() {
        let mut screen = screen(b"one\r\ntwo");

        screen.take_damage();
        screen.feed(b"\x1b[1;1Hz");

        assert_eq!(screen.take_damage(), Damage::Rows(vec![0, 1]));
    }
}
