mod cache;
mod completer;
mod input;
mod paint;
mod style;
mod text_input;

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, Context, EventEmitter, FocusHandle, Focusable, Hsla, InteractiveElement,
    IntoElement, KeyBinding, NoAction, ParentElement, Pixels, Point, Render, Styled, Task, Window,
    canvas, div, point, px, size,
};
use ui::{ActiveTheme, Appearance};

use crate::addresses::{Address, Span};
use crate::cells::{Palette, Style};
use crate::mouse::Button;
use crate::screen::{CursorLook, Screen, Size};
use crate::scrolling::{Scrolling, Thumb, thumb};
use crate::search::{Direction, Search};
use crate::settings::{FontFamily, TerminalSettings};
use crate::shortcuts::Shortcut;
use crate::view::cache::{CachedRow, RowCache};
use crate::view::completer::Completer;
use crate::view::style::{base_font, hex};

const BLINK: Duration = Duration::from_millis(600);
const BAR_IDLE: Duration = Duration::from_millis(900);
const GLIDE: Duration = Duration::from_millis(120);
const SEARCH_REFRESH: Duration = Duration::from_millis(250);
const BAR_ZONE: f32 = 12.;
const BAR_WIDTH: f32 = 4.;
const BAR_WIDE: f32 = 6.;
const BAR_INSET: f32 = 4.;
const MARK_HEIGHT: f32 = 2.;
const CURSOR_BAR: f32 = 2.;
const MAX_CELLS: f32 = 1000.;
const KEY_CONTEXT: &str = "Terminal";
/// Keys an outer layer binds that a program reads too: gpui-base's root moves the focus on Tab and copies on
/// Control-C off macOS, the shell goes back, forward and to its palette. A binding runs before any key handler,
/// so while a terminal has the keys these are unbound and reach it.
const PROGRAM_KEYS: [&str; 10] = [
    "tab",
    "shift-tab",
    "ctrl-c",
    "cmd-c",
    "cmd-k",
    "ctrl-k",
    "cmd-[",
    "cmd-]",
    "alt-left",
    "alt-right",
];

/// Called once at start, after the layers whose keys it takes back.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys(PROGRAM_KEYS.map(|key| KeyBinding::new(key, NoAction, Some(KEY_CONTEXT))));
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalEvent {
    /// Bytes for the program, keys or a bracketed paste, to hand to `Attach::write`.
    Input(Vec<u8>),
    Resize(Size),
    OpenLink(String),
    Bell,
    /// The program set or reset its title.
    Title(Option<String>),
    /// A tab, search, clear or zoom chord, for the screen that holds the terminal.
    Shortcut(Shortcut),
    /// A shell completion needs the listing of this folder, relative to the projects root.
    Paths(String),
    /// The reader ran this line at the prompt, for the history the completions offer.
    Command(String),
}

/// What drawing needs from the cells, without the scene: enough for the pointer to be read back into cells.
#[derive(Clone, Copy)]
struct Layout {
    bounds: Bounds<Pixels>,
    cell: Pixels,
    fits: Size,
}

enum Press {
    Select,
    Thumb { grab: f32 },
    Link { url: String, at: (usize, i32) },
    Report(Button),
}

struct Glide {
    from: f32,
    to: f32,
    started: Instant,
}

#[derive(Clone, Copy)]
struct Colours {
    selection: Hsla,
    found: Hsla,
    found_current: Hsla,
    thumb: Hsla,
    thumb_held: Hsla,
    mark: Hsla,
    mark_current: Hsla,
}

struct CursorPaint {
    look: CursorLook,
    focused: bool,
    glyph: Option<(String, Style)>,
}

struct Bar {
    thumb: Thumb,
    wide: bool,
    marks: Vec<(f32, bool)>,
}

struct Frame {
    rows: Vec<Rc<CachedRow>>,
    selected: Vec<Span>,
    found: Vec<(Span, bool)>,
    link: Vec<Span>,
    cursor: Option<CursorPaint>,
    palette: Palette,
    colours: Colours,
    fraction: f32,
    line_height: f32,
    font_size: f32,
    family: FontFamily,
    cell: Pixels,
    chrome: Chrome,
    bar: Option<Bar>,
    /// Text an IME or a dead key is still composing, at the cursor's cell.
    marked: Option<(String, usize, i32)>,
    focus: FocusHandle,
}

pub struct TerminalView {
    screen: Screen,
    settings: TerminalSettings,
    /// The app's zoom when last drawn.
    zoom: f32,
    focus: FocusHandle,
    layout: Rc<Cell<Option<Layout>>>,
    scrolling: Scrolling,
    wheel_rest: f32,
    glide: Option<Glide>,
    hovered: Option<Address>,
    press: Option<Press>,
    reported_cell: Option<(usize, i32)>,
    search: Search,
    search_refreshed_at: Instant,
    search_refresh: Option<Task<()>>,
    cache: RowCache,
    blink_on: bool,
    blink_wanted: bool,
    blink_running: bool,
    blink_rest_until: Option<Instant>,
    bar_until: Option<Instant>,
    bar_hovered: bool,
    was_focused: bool,
    read_only: bool,
    marked: Option<String>,
    focus_requested: bool,
    completer: Option<Completer>,
}

impl EventEmitter<TerminalEvent> for TerminalView {}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn ease_out(progress: f32) -> f32 {
    1. - (1. - progress).powi(3)
}

impl TerminalView {
    pub fn new(screen: Screen, settings: TerminalSettings, cx: &mut Context<Self>) -> Self {
        Self {
            screen,
            settings,
            zoom: ui::scale::get(cx),
            focus: cx.focus_handle(),
            layout: Rc::new(Cell::new(None)),
            scrolling: Scrolling::default(),
            wheel_rest: 0.,
            glide: None,
            hovered: None,
            press: None,
            reported_cell: None,
            search: Search::default(),
            search_refreshed_at: Instant::now(),
            search_refresh: None,
            cache: RowCache::default(),
            blink_on: true,
            blink_wanted: false,
            blink_running: false,
            blink_rest_until: None,
            bar_until: None,
            bar_hovered: false,
            was_focused: false,
            read_only: false,
            marked: None,
            focus_requested: false,
            completer: None,
        }
    }

    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    pub fn screen_mut(&mut self) -> &mut Screen {
        &mut self.screen
    }

    /// A process console shows its program and takes no keys.
    pub fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
    }

    /// Takes the keys on its next drawing: a tab just opened or brought to front is where the reader types.
    pub fn request_focus(&mut self, cx: &mut Context<Self>) {
        self.focus_requested = true;
        cx.notify();
    }

    /// A request left by a view never drawn would take the keys the first time it is shown.
    pub fn withdraw_focus_request(&mut self) {
        self.focus_requested = false;
    }

    pub fn settings(&self) -> TerminalSettings {
        self.settings
    }

    /// One size and face for every session: the reader's settings, zoom included, apply at once.
    pub fn set_settings(&mut self, settings: TerminalSettings, cx: &mut Context<Self>) {
        if settings.scrollback != self.settings.scrollback
            || settings.cursor_blink != self.settings.cursor_blink
        {
            self.screen.apply_settings(&settings);
            self.search.refresh(&self.screen);
        }

        self.settings = settings;
        cx.notify();
    }

    /// Plays the program's bytes into the grid and passes on what it asked of the terminal.
    pub fn feed(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        self.screen.feed(bytes);

        for reply in self.screen.take_replies() {
            cx.emit(TerminalEvent::Input(reply.into_bytes()));
        }

        if self.screen.take_bell() {
            cx.emit(TerminalEvent::Bell);
        }

        if let Some(title) = self.screen.take_title_change() {
            cx.emit(TerminalEvent::Title(title));
        }

        self.refresh_search_soon(cx);
        self.completion_after_output(cx);
        cx.notify();
    }

    /// Reading 100 000 lines again takes about 0.1 s: under a flood the matches follow a few times a second.
    fn refresh_search_soon(&mut self, cx: &mut Context<Self>) {
        if self.search.query().is_empty() || self.search_refresh.is_some() {
            return;
        }

        let since = self.search_refreshed_at.elapsed();

        if since >= SEARCH_REFRESH {
            self.search.refresh(&self.screen);
            self.search_refreshed_at = Instant::now();

            return;
        }

        self.search_refresh = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(SEARCH_REFRESH - since).await;
            view.update(cx, |view, cx| {
                view.search_refresh = None;
                view.search.refresh(&view.screen);
                view.search_refreshed_at = Instant::now();
                cx.notify();
            })
            .ok();
        }));
    }

    pub fn search(&self) -> &Search {
        &self.search
    }

    pub fn set_search(&mut self, query: &str, cx: &mut Context<Self>) {
        self.search.set_query(&mut self.screen, query);
        self.search_refreshed_at = Instant::now();
        self.search_refresh = None;
        self.glide = None;
        self.show_bar();
        cx.notify();
    }

    pub fn search_step(&mut self, direction: Direction, cx: &mut Context<Self>) {
        self.search.step(&mut self.screen, direction);
        self.glide = None;
        self.show_bar();
        cx.notify();
    }

    pub fn clear_search(&mut self, cx: &mut Context<Self>) {
        self.search.clear();
        cx.notify();
    }

    pub fn at_bottom(&self) -> bool {
        self.scrolling.at_bottom(&self.screen)
    }

    pub fn scroll_to_bottom(&mut self, cx: &mut Context<Self>) {
        self.glide = None;
        self.scrolling.to_bottom(&mut self.screen);
        cx.notify();
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.screen.clear_selection();
        cx.notify();
    }

    pub fn selected_text(&self) -> Option<String> {
        self.screen.selected_text()
    }

    /// Rows read and shaped again for the last frame: the rest came from the cache.
    pub fn rows_shaped_last_frame(&self) -> usize {
        self.cache.shaped_last_frame()
    }

    fn line_height(&self) -> f32 {
        self.drawn().line_height()
    }

    fn show_bar(&mut self) {
        self.bar_until = Some(Instant::now() + BAR_IDLE);
    }

    fn fit(&mut self, cx: &mut Context<Self>) {
        let Some(layout) = self.layout.get() else {
            return;
        };

        if layout.fits != self.screen.size() {
            self.screen.resize(layout.fits);
            self.search.refresh(&self.screen);
            cx.emit(TerminalEvent::Resize(layout.fits));
        }
    }

    fn advance_glide(&mut self, window: &mut Window) {
        let Some(glide) = &self.glide else {
            return;
        };
        let progress = (glide.started.elapsed().as_secs_f32() / GLIDE.as_secs_f32()).min(1.);
        let position = glide.from + (glide.to - glide.from) * ease_out(progress);
        let line_height = self.line_height();

        self.scrolling.set(&mut self.screen, line_height, position);

        if progress >= 1. {
            self.glide = None;
        } else {
            window.request_animation_frame();
        }
    }

    fn schedule_bar_hide(&mut self, cx: &mut Context<Self>) {
        let Some(until) = self.bar_until else {
            return;
        };
        let wait = until.saturating_duration_since(Instant::now());

        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(wait).await;
            view.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
    }

    fn keep_blinking(&mut self, cx: &mut Context<Self>) {
        if !self.blink_wanted {
            self.blink_on = true;

            return;
        }

        if self.blink_running {
            return;
        }

        self.blink_running = true;

        cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor().timer(BLINK).await;

                let going = view.update(cx, |view, cx| {
                    if !view.blink_wanted {
                        view.blink_running = false;
                        view.blink_on = true;

                        return false;
                    }

                    let resting = view
                        .blink_rest_until
                        .is_some_and(|until| Instant::now() < until);

                    let blink_on = resting || !view.blink_on;

                    if blink_on != view.blink_on {
                        view.blink_on = blink_on;
                        cx.notify();
                    }

                    true
                });

                if !matches!(going, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// The cursor shows steadily for a moment after each keystroke, as in xterm.
    fn rest_blink(&mut self) {
        self.blink_on = true;
        self.blink_rest_until = Some(Instant::now() + BLINK);
    }

    fn palette(cx: &App) -> (Palette, Colours) {
        let theme = cx.theme();
        let colours = &theme.colors;
        let (foreground, background) = (hex(colours.ink), hex(colours.sunken));
        let palette = match theme.appearance {
            Appearance::Light => Palette::light(foreground, background),
            Appearance::Dark => Palette::dark(foreground, background),
        };

        (
            palette,
            Colours {
                selection: colours.raised,
                found: colours.raised,
                found_current: colours.line_strong,
                thumb: colours.line_strong,
                thumb_held: colours.ink_4,
                mark: colours.ink_4,
                mark_current: colours.ink,
            },
        )
    }

    /// Whole pixels: rows shape with each glyph forced to the cell, so a rounded cell never drifts from the text.
    fn cell_width(&self, window: &mut Window) -> Pixels {
        let drawn = self.drawn();
        let text_system = window.text_system();
        let font_id = text_system.resolve_font(&base_font(drawn.font_family));
        let advance = text_system
            .advance(font_id, px(drawn.font_size), 'm')
            .map_or(drawn.font_size * 0.6, |advance| f32::from(advance.width));

        px(advance.round().max(1.))
    }

    /// The settings as drawn: the font follows the app's zoom as the rest of the window does.
    fn drawn(&self) -> TerminalSettings {
        TerminalSettings {
            font_size: self.settings.font_size * self.zoom,
            ..self.settings
        }
    }

    fn chrome(&self) -> Chrome {
        Chrome::at(self.zoom)
    }

    fn cursor_paint(&self, rows: &[Rc<CachedRow>], focused: bool) -> Option<CursorPaint> {
        let look = self.screen.cursor_look()?;
        let blink_hidden = focused && look.blinking && !self.blink_on;

        if blink_hidden {
            return None;
        }

        let glyph = rows
            .iter()
            .find(|row| row.line == look.line)
            .and_then(|row| {
                row.runs.iter().find(|shaped| {
                    (shaped.run.column..shaped.run.column + shaped.run.cells).contains(&look.column)
                })
            })
            .and_then(|shaped| {
                let index = if shaped.run.wide {
                    0
                } else {
                    look.column - shaped.run.column
                };
                let character = shaped.run.text.chars().nth(index)?;

                (!character.is_whitespace()).then(|| (character.to_string(), shaped.run.style))
            });

        Some(CursorPaint {
            look,
            focused,
            glyph,
        })
    }

    fn selected_spans(&self, first: i32, last: i32) -> Vec<Span> {
        (first..=last)
            .filter_map(|line| {
                let (from, to) = self.screen.selected_columns(line)?;

                Some(Span {
                    line,
                    from,
                    to: to + 1,
                })
            })
            .collect()
    }

    /// Where the thumb stands, shown or not: the scrollbar's edge can be grabbed before it appears.
    fn thumb_in(&self, bounds: Bounds<Pixels>) -> Option<Thumb> {
        let line_height = self.line_height();
        let height = f32::from(bounds.size.height);

        thumb(
            height - 2. * self.chrome().inset,
            height,
            Scrolling::limit(&self.screen, line_height),
            self.scrolling.position(&self.screen, line_height),
        )
    }

    fn bar(&self, bounds: Option<Bounds<Pixels>>) -> Option<Bar> {
        let found = self.thumb_in(bounds?)?;
        let shown = matches!(self.press, Some(Press::Thumb { .. }))
            || self.bar_hovered
            || self.bar_until.is_some_and(|until| Instant::now() < until)
            || !self.scrolling.at_bottom(&self.screen);

        shown.then(|| Bar {
            thumb: found,
            wide: self.bar_hovered || matches!(self.press, Some(Press::Thumb { .. })),
            marks: self.search.marks(&self.screen),
        })
    }

    fn frame(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Frame {
        let (palette, colours) = Self::palette(cx);
        let cell = self.cell_width(window);
        let first = self.scrolling.first_line();
        let last = i32::from(self.screen.size().rows) - 1;
        let drawn = self.drawn();
        let rows = self
            .cache
            .rows(&mut self.screen, palette, cell, &drawn, first, window);
        let focused = self.focus.is_focused(window);
        let link = self
            .hovered
            .as_ref()
            .map(|address| address.spans.clone())
            .unwrap_or_default();

        Frame {
            cursor: self.cursor_paint(&rows, focused),
            selected: self.selected_spans(first, last),
            found: self.search.spans(&self.screen, first, last),
            link,
            rows,
            palette,
            colours,
            fraction: self.scrolling.fraction(),
            line_height: self.line_height(),
            font_size: drawn.font_size,
            family: drawn.font_family,
            cell,
            chrome: self.chrome(),
            bar: self.bar(self.layout.get().map(|layout| layout.bounds)),
            marked: self.marked.clone().map(|text| {
                let (column, line) = self.screen.cursor();

                (text, column, i32::try_from(line).unwrap_or(0))
            }),
            focus: self.focus.clone(),
        }
    }

    fn focus_changed(&mut self, window: &Window, cx: &mut Context<Self>) {
        let focused = self.focus.is_focused(window);

        if focused == self.was_focused {
            return;
        }

        self.was_focused = focused;

        if self
            .screen
            .mode()
            .contains(alacritty_terminal::term::TermMode::FOCUS_IN_OUT)
            && !self.read_only
        {
            let report: &[u8] = if focused { b"\x1b[I" } else { b"\x1b[O" };

            cx.emit(TerminalEvent::Input(report.to_vec()));
        }
    }
}

/// The terminal's own drawn chrome, its design pixels at the app's zoom.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Chrome {
    zone: f32,
    width: f32,
    wide: f32,
    inset: f32,
    mark: f32,
    cursor: f32,
}

impl Chrome {
    fn at(zoom: f32) -> Self {
        Self {
            zone: BAR_ZONE * zoom,
            width: BAR_WIDTH * zoom,
            wide: BAR_WIDE * zoom,
            inset: BAR_INSET * zoom,
            mark: MARK_HEIGHT * zoom,
            cursor: CURSOR_BAR * zoom,
        }
    }
}

/// The scrollbar's thumb in window coordinates.
fn thumb_bounds(
    bounds: Bounds<Pixels>,
    thumb: Thumb,
    wide: bool,
    chrome: Chrome,
) -> Bounds<Pixels> {
    let (width, inset) = if wide {
        (
            chrome.wide,
            chrome.inset - (chrome.wide - chrome.width) / 2.,
        )
    } else {
        (chrome.width, chrome.inset)
    };

    Bounds::new(
        point(
            bounds.origin.x + bounds.size.width - px(width + inset),
            bounds.origin.y + px(chrome.inset + thumb.top),
        ),
        size(px(width), px(thumb.length)),
    )
}

fn in_bar_zone(bounds: Bounds<Pixels>, position: Point<Pixels>, chrome: Chrome) -> bool {
    bounds.contains(&position)
        && position.x >= bounds.origin.x + bounds.size.width - px(chrome.zone)
}

fn fits(bounds: Bounds<Pixels>, cell: Pixels, line_height: f32) -> Size {
    let cols = f32::from(bounds.size.width) / f32::from(cell);
    let rows = f32::from(bounds.size.height) / line_height;

    Size {
        cols: cols.floor().clamp(1., MAX_CELLS) as u16,
        rows: rows.floor().clamp(1., MAX_CELLS) as u16,
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.zoom = ui::scale::get(cx);
        self.fit(cx);

        if std::mem::take(&mut self.focus_requested) {
            window.focus(&self.focus, cx);
        }

        self.focus_changed(window, cx);
        self.advance_glide(window);

        let look = self.screen.cursor_look();

        self.blink_wanted =
            self.was_focused && window.is_window_active() && look.is_some_and(|look| look.blinking);
        self.keep_blinking(cx);

        if self.bar_until.is_some_and(|until| Instant::now() < until) {
            self.schedule_bar_hide(cx);
        }

        let frame = self.frame(window, cx);
        let layout = self.layout.clone();
        let view = cx.entity();
        let size_before = self.screen.size();
        let line_height = self.line_height();
        let overlay = self.completion_overlay(cx);

        div()
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .key_context(KEY_CONTEXT)
            .on_key_down(cx.listener(Self::key_down))
            .child(
                canvas(
                    move |bounds, window, _| {
                        let measured = fits(bounds, frame.cell, line_height);

                        layout.set(Some(Layout {
                            bounds,
                            cell: frame.cell,
                            fits: measured,
                        }));

                        if measured != size_before {
                            window.refresh();
                        }

                        let hitbox = window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal);

                        (frame, hitbox)
                    },
                    move |bounds, (frame, hitbox), window, cx| {
                        window.handle_input(
                            &frame.focus,
                            gpui::ElementInputHandler::new(bounds, view.clone()),
                            cx,
                        );
                        paint::listen(&view, &hitbox, window, cx);
                        paint::paint(bounds, &frame, &hitbox, window, cx);
                    },
                )
                .size_full(),
            )
            .children(overlay)
    }
}

#[cfg(test)]
mod key_tests;
#[cfg(test)]
mod tests;
