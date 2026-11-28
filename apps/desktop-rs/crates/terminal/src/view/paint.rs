use gpui::{
    App, Bounds, ContentMask, CursorStyle, DispatchPhase, Entity, Hitbox, Hsla, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, ScrollEvent, SharedString, TextAlign, Window, fill,
    point, px, size,
};

use crate::addresses::Span;
use crate::cells::Style;
use crate::screen::CursorLook;
use crate::timing::{self, Step};
use crate::view::style::{colour, text_run};
use crate::view::{CursorPaint, Frame, TerminalView, thumb_bounds};
use alacritty_terminal::vte::ansi::CursorShape;

/// The pointer is read window-wide, so a drag that leaves the terminal still ends where it should.
pub(super) fn listen(
    view: &Entity<TerminalView>,
    hitbox: &Hitbox,
    window: &mut Window,
    _: &mut App,
) {
    let target = view.clone();
    let area = hitbox.clone();

    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble && area.is_hovered(window) {
            target.update(cx, |view, cx| view.mouse_down(event, window, cx));
        }
    });

    let target = view.clone();

    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble {
            target.update(cx, |view, cx| view.mouse_up(event, window, cx));
        }
    });

    let target = view.clone();

    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble {
            target.update(cx, |view, cx| view.mouse_move(event, window, cx));
        }
    });

    let target = view.clone();
    let area = hitbox.clone();

    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble && area.is_hovered(window) {
            target.update(cx, |view, cx| view.scroll(event, window, cx));
        }
    });
}

struct Grid {
    origin: gpui::Point<Pixels>,
    cell: Pixels,
    line_height: Pixels,
    fraction: Pixels,
}

impl Grid {
    fn area(&self, line: i32, from: usize, cells: usize) -> Bounds<Pixels> {
        Bounds::new(
            point(
                self.origin.x + self.cell * from as f32,
                self.origin.y + self.line_height * line as f32 + self.fraction,
            ),
            size(self.cell * cells as f32, self.line_height),
        )
    }

    fn span(&self, span: &Span) -> Bounds<Pixels> {
        self.area(span.line, span.from, span.to.saturating_sub(span.from))
    }
}

fn paint_cursor(
    grid: &Grid,
    cursor: &CursorPaint,
    frame: &Frame,
    window: &mut Window,
    cx: &mut App,
) {
    let CursorLook {
        column,
        line,
        shape,
        wide,
        ..
    } = cursor.look;
    let cells = if wide { 2 } else { 1 };
    let cell = grid.area(line, column, cells);
    let ink: Hsla = colour(frame.palette.foreground);
    let thin = px(frame.chrome.cursor);
    let hollow = !cursor.focused || shape == CursorShape::HollowBlock;

    if hollow {
        let edges = [
            Bounds::new(cell.origin, size(cell.size.width, px(1.))),
            Bounds::new(
                point(cell.origin.x, cell.origin.y + cell.size.height - px(1.)),
                size(cell.size.width, px(1.)),
            ),
            Bounds::new(cell.origin, size(px(1.), cell.size.height)),
            Bounds::new(
                point(cell.origin.x + cell.size.width - px(1.), cell.origin.y),
                size(px(1.), cell.size.height),
            ),
        ];

        for edge in edges {
            window.paint_quad(fill(edge, ink));
        }

        return;
    }

    match shape {
        CursorShape::Beam => window.paint_quad(fill(
            Bounds::new(cell.origin, size(thin, cell.size.height)),
            ink,
        )),
        CursorShape::Underline => window.paint_quad(fill(
            Bounds::new(
                point(cell.origin.x, cell.origin.y + cell.size.height - thin),
                size(cell.size.width, thin),
            ),
            ink,
        )),
        _ => {
            window.paint_quad(fill(cell, ink));

            if let Some((glyph, style)) = &cursor.glyph {
                let text: SharedString = glyph.clone().into();
                let shaped = window.text_system().shape_line(
                    text,
                    px(frame.font_size),
                    &[text_run(
                        style,
                        glyph.len(),
                        Some(frame.palette.background),
                        frame.family,
                    )],
                    Some(cell.size.width),
                );

                if let Err(error) = shaped.paint(
                    cell.origin,
                    grid.line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                ) {
                    log::warn!("terminal cursor: {error}");
                }
            }
        }
    }
}

/// What a dead key or an IME holds, underlined over the cells it will land in, as macOS shows it.
fn paint_marked(
    grid: &Grid,
    (text, column, line): &(String, usize, i32),
    frame: &Frame,
    window: &mut Window,
    cx: &mut App,
) {
    let style = Style {
        foreground: frame.palette.foreground,
        background: None,
        bold: false,
        italic: false,
        underline: true,
        strikeout: false,
        dim: false,
    };
    let shaped = window.text_system().shape_line(
        SharedString::from(text.clone()),
        px(frame.font_size),
        &[text_run(&style, text.len(), None, frame.family)],
        None,
    );
    let area = grid.area(*line, *column, 1);
    let cover = Bounds::new(
        area.origin,
        size(shaped.width.max(area.size.width), area.size.height),
    );

    window.paint_quad(fill(cover, colour(frame.palette.background)));

    if let Err(error) = shaped.paint(
        area.origin,
        grid.line_height,
        TextAlign::Left,
        None,
        window,
        cx,
    ) {
        log::warn!("terminal composition: {error}");
    }
}

fn paint_bar(bounds: Bounds<Pixels>, frame: &Frame, window: &mut Window) {
    let Some(bar) = &frame.bar else {
        return;
    };
    let chrome = frame.chrome;
    let track = f32::from(bounds.size.height) - 2. * chrome.inset;
    let rect = thumb_bounds(bounds, bar.thumb, bar.wide, chrome);
    let thumb_colour = if bar.wide {
        frame.colours.thumb_held
    } else {
        frame.colours.thumb
    };

    for (place, current) in &bar.marks {
        let mark = Bounds::new(
            point(
                rect.origin.x - px(chrome.mark),
                bounds.origin.y + px(chrome.inset + place * track),
            ),
            size(rect.size.width + px(2. * chrome.mark), px(chrome.mark)),
        );
        let mark_colour = if *current {
            frame.colours.mark_current
        } else {
            frame.colours.mark
        };

        window.paint_quad(fill(mark, mark_colour));
    }

    window.paint_quad(fill(rect, thumb_colour).corner_radii(rect.size.width / 2.));
}

/// Backgrounds, selection and matches as quads, then each cached run at its own column, then the cursor and scrollbar.
pub(super) fn paint(
    bounds: Bounds<Pixels>,
    frame: &Frame,
    hitbox: &Hitbox,
    window: &mut Window,
    cx: &mut App,
) {
    timing::mark(Step::Painted, "view", 0);

    let grid = Grid {
        origin: bounds.origin,
        cell: frame.cell,
        line_height: px(frame.line_height),
        fraction: px(frame.fraction),
    };
    let pointer = if frame.link.is_empty() {
        CursorStyle::IBeam
    } else {
        CursorStyle::PointingHand
    };

    window.set_cursor_style(pointer, hitbox);

    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        window.paint_quad(fill(bounds, colour(frame.palette.background)));

        for row in &frame.rows {
            for shaped in &row.runs {
                if let Some(background) = shaped.run.style.background {
                    window.paint_quad(fill(
                        grid.area(row.line, shaped.run.column, shaped.run.cells),
                        colour(background),
                    ));
                }
            }
        }

        for (span, current) in &frame.found {
            let tint = if *current {
                frame.colours.found_current
            } else {
                frame.colours.found
            };

            window.paint_quad(fill(grid.span(span), tint));
        }

        for span in &frame.selected {
            window.paint_quad(fill(grid.span(span), frame.colours.selection));
        }

        for row in &frame.rows {
            for shaped in &row.runs {
                let Some(line) = &shaped.shaped else {
                    continue;
                };
                let origin = grid.area(row.line, shaped.run.column, 1).origin;

                if let Err(error) =
                    line.paint(origin, grid.line_height, TextAlign::Left, None, window, cx)
                {
                    log::warn!("terminal row {}: {error}", row.line);
                }
            }
        }

        for span in &frame.link {
            let area = grid.span(span);
            let underline = Bounds::new(
                point(area.origin.x, area.origin.y + area.size.height - px(2.)),
                size(area.size.width, px(1.)),
            );

            window.paint_quad(fill(underline, colour(frame.palette.foreground)));
        }

        match &frame.marked {
            Some(marked) => paint_marked(&grid, marked, frame, window, cx),
            None => {
                if let Some(cursor) = &frame.cursor {
                    paint_cursor(&grid, cursor, frame, window, cx);
                }
            }
        }

        paint_bar(bounds, frame, window);
    });
}
