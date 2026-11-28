use std::collections::HashMap;
use std::rc::Rc;

use gpui::{Pixels, ShapedLine, SharedString, Window, px};

use crate::cells::{Damage, Palette, Run};
use crate::screen::Screen;
use crate::settings::{FontFamily, TerminalSettings};
use crate::view::style::text_run;

pub(super) struct ShapedRun {
    pub run: Run,
    pub shaped: Option<ShapedLine>,
}

pub(super) struct CachedRow {
    pub line: i32,
    pub runs: Vec<ShapedRun>,
}

#[derive(Clone, Copy, PartialEq)]
struct Key {
    palette: Palette,
    cell: Pixels,
    font_size: f32,
    family: FontFamily,
}

/// Shaped rows kept from frame to frame: only the rows the program touched are read and shaped again.
#[derive(Default)]
pub(super) struct RowCache {
    key: Option<Key>,
    rows: HashMap<i32, Rc<CachedRow>>,
    shaped: usize,
}

fn shape(run: Run, cell: Pixels, settings: &TerminalSettings, window: &mut Window) -> ShapedRun {
    if run.text.trim().is_empty() && !run.style.underline {
        return ShapedRun { run, shaped: None };
    }

    let width = if run.wide { cell * 2. } else { cell };
    let text: SharedString = run.text.clone().into();
    let shaped = window.text_system().shape_line(
        text,
        px(settings.font_size),
        &[text_run(
            &run.style,
            run.text.len(),
            None,
            settings.font_family,
        )],
        Some(width),
    );

    ShapedRun {
        run,
        shaped: Some(shaped),
    }
}

impl RowCache {
    /// Rows shaped while drawing the last frame.
    pub fn shaped_last_frame(&self) -> usize {
        self.shaped
    }

    pub fn rows(
        &mut self,
        screen: &mut Screen,
        palette: Palette,
        cell: Pixels,
        settings: &TerminalSettings,
        first: i32,
        window: &mut Window,
    ) -> Vec<Rc<CachedRow>> {
        let key = Key {
            palette,
            cell,
            font_size: settings.font_size,
            family: settings.font_family,
        };

        if self.key != Some(key) {
            self.key = Some(key);
            self.rows.clear();
        }

        match screen.take_damage() {
            Damage::Full => self.rows.clear(),
            Damage::Rows(lines) => {
                for line in lines {
                    self.rows.remove(&i32::try_from(line).unwrap_or(-1));
                }
            }
        }

        let last = i32::from(screen.size().rows) - 1;

        self.rows.retain(|line, _| (first..=last).contains(line));
        self.shaped = 0;

        (first..=last)
            .map(|line| {
                if let Some(row) = self.rows.get(&line) {
                    return row.clone();
                }

                let runs = screen
                    .row(line, &palette)
                    .runs
                    .into_iter()
                    .map(|run| shape(run, cell, settings, window))
                    .collect();
                let row = Rc::new(CachedRow { line, runs });

                self.shaped += 1;
                self.rows.insert(line, row.clone());

                row
            })
            .collect()
    }
}
