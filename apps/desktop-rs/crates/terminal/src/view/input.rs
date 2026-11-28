use std::time::Instant;

use alacritty_terminal::term::TermMode;
use gpui::{
    ClipboardItem, Context, KeyDownEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent, Window, px,
};

use crate::commands::{PASTE_END, PASTE_START};
use crate::keys::key_bytes;
use crate::mouse::{Button, MouseAction, MouseModifiers, report, reporting, wheel_as_arrows};
use crate::scrolling::{Scrolling, position_at};
use crate::selection::Granularity;
use crate::shortcuts::{Shortcut, shortcut_of};
use crate::view::{Glide, Press, TerminalEvent, TerminalView, in_bar_zone, thumb_bounds};

fn button_of(button: MouseButton) -> Option<Button> {
    match button {
        MouseButton::Left => Some(Button::Left),
        MouseButton::Middle => Some(Button::Middle),
        MouseButton::Right => Some(Button::Right),
        _ => None,
    }
}

fn modifiers_of(modifiers: &Modifiers) -> MouseModifiers {
    MouseModifiers {
        shift: modifiers.shift,
        alt: modifiers.alt,
        control: modifiers.control,
    }
}

/// Shift-Page Up and Page Down page through the history, as in xterm.js; `true` goes back.
fn history_page(keystroke: &Keystroke) -> Option<bool> {
    let modifiers = &keystroke.modifiers;

    if !modifiers.shift || modifiers.control || modifiers.alt || modifiers.platform {
        return None;
    }

    match keystroke.key.as_str() {
        "pageup" => Some(true),
        "pagedown" => Some(false),
        _ => None,
    }
}

/// Shift or Option takes the mouse back from a program that reads it, as in xterm.
fn forces_selection(modifiers: &Modifiers) -> bool {
    modifiers.shift || modifiers.alt
}

impl TerminalView {
    /// The cell under a window position, its viewport row, and whether it sits on the cell's right half.
    fn cell_at(&self, position: Point<Pixels>) -> Option<(usize, i32, bool)> {
        let layout = self.layout.get()?;
        let origin = layout.bounds.origin;
        let x = f32::from(position.x - origin.x).max(0.) / f32::from(layout.cell);
        let y = (f32::from(position.y - origin.y) - self.scrolling.fraction()) / self.line_height();
        let column = (x as usize).min(usize::from(layout.fits.cols).saturating_sub(1));
        let line = (y.floor() as i32).clamp(
            self.scrolling.first_line(),
            i32::from(self.screen.size().rows) - 1,
        );

        Some((column, line, x.fract() >= 0.5))
    }

    fn report_mouse(
        &mut self,
        action: MouseAction,
        at: (usize, i32),
        modifiers: &Modifiers,
        cx: &mut Context<Self>,
    ) -> bool {
        let line = usize::try_from(at.1).unwrap_or(0);
        let bytes = report(
            action,
            at.0,
            line,
            modifiers_of(modifiers),
            self.screen.mode(),
        );

        match bytes {
            Some(bytes) if !self.read_only => {
                cx.emit(TerminalEvent::Input(bytes));

                true
            }
            _ => false,
        }
    }

    pub(super) fn send(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }

        self.screen.clear_selection();
        self.glide = None;
        self.scrolling.to_bottom(&mut self.screen);
        self.rest_blink();
        cx.emit(TerminalEvent::Input(bytes));
        cx.notify();
    }

    pub fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };

        self.send(format!("{PASTE_START}{text}{PASTE_END}").into_bytes(), cx);
    }

    pub fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.screen.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.screen.select_all();
        cx.notify();
    }

    pub(super) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;

        if let Some(shortcut) = shortcut_of(keystroke, cfg!(target_os = "macos")) {
            match shortcut {
                Shortcut::Copy => self.copy(cx),
                Shortcut::Paste => self.paste(cx),
                other => cx.emit(TerminalEvent::Shortcut(other)),
            }

            cx.stop_propagation();

            return;
        }

        if keystroke.modifiers.platform {
            return;
        }

        if self.marked.is_none() && self.completion_key(keystroke, cx) {
            cx.stop_propagation();

            return;
        }

        if let Some(back) = history_page(keystroke) {
            let line_height = self.line_height();
            let page = f32::from(self.screen.size().rows) * line_height;

            self.glide = None;
            self.scrolling.scroll_by(
                &mut self.screen,
                line_height,
                if back { page } else { -page },
            );
            self.show_bar();
            cx.stop_propagation();
            cx.notify();

            return;
        }

        let application_cursor = self.screen.mode().contains(TermMode::APP_CURSOR);

        if let Some(bytes) = key_bytes(keystroke, application_cursor) {
            cx.stop_propagation();
            self.send(bytes, cx);
        }
    }

    fn press_thumb(&mut self, position: Point<Pixels>) -> bool {
        let Some(layout) = self.layout.get() else {
            return false;
        };

        let chrome = self.chrome();

        if !in_bar_zone(layout.bounds, position, chrome) {
            return false;
        }

        let Some(thumb) = self.thumb_in(layout.bounds) else {
            return false;
        };
        let rect = thumb_bounds(layout.bounds, thumb, true, chrome);
        let top = f32::from(position.y - layout.bounds.origin.y) - chrome.inset;
        let grab = if position.y >= rect.origin.y && position.y <= rect.origin.y + rect.size.height
        {
            top - thumb.top
        } else {
            thumb.length / 2.
        };

        self.glide = None;
        self.press = Some(Press::Thumb { grab });
        self.drag_thumb(position);

        true
    }

    fn drag_thumb(&mut self, position: Point<Pixels>) {
        let (Some(layout), Some(Press::Thumb { grab })) = (self.layout.get(), &self.press) else {
            return;
        };
        let line_height = self.line_height();
        let inset = self.chrome().inset;
        let height = f32::from(layout.bounds.size.height);
        let track = height - 2. * inset;
        let limit = Scrolling::limit(&self.screen, line_height);
        let Some(bar) = crate::scrolling::thumb(track, height, limit, 0.) else {
            return;
        };
        let top = f32::from(position.y - layout.bounds.origin.y) - inset - grab;
        let target = position_at(track, bar.length, limit, top);

        self.scrolling.set(&mut self.screen, line_height, target);
        self.show_bar();
    }

    pub(super) fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);

        if event.button == MouseButton::Left && self.press_thumb(event.position) {
            cx.notify();

            return;
        }

        let Some(at) = self.cell_at(event.position) else {
            return;
        };
        let Some(button) = button_of(event.button) else {
            return;
        };

        if reporting(self.screen.mode())
            && !forces_selection(&event.modifiers)
            && self.report_mouse(
                MouseAction::Press(button),
                (at.0, at.1),
                &event.modifiers,
                cx,
            )
        {
            self.press = Some(Press::Report(button));
            self.reported_cell = Some((at.0, at.1));

            return;
        }

        if button != Button::Left {
            return;
        }

        if let Some(address) = &self.hovered
            && event.click_count == 1
            && !event.modifiers.shift
            && address.covers(at.0, at.1)
        {
            self.press = Some(Press::Link {
                url: address.url.clone(),
                at: (at.0, at.1),
            });

            return;
        }

        if event.modifiers.shift && self.screen.selected_text().is_some() {
            self.screen.extend_selection(at.0, at.1, at.2);
        } else {
            self.screen.select(
                at.0,
                at.1,
                at.2,
                Granularity::from_clicks(event.click_count),
            );
        }

        self.press = Some(Press::Select);
        cx.notify();
    }

    pub(super) fn mouse_up(
        &mut self,
        event: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let press = self.press.take();
        let at = self.cell_at(event.position);

        match press {
            Some(Press::Report(button)) => {
                if let Some(at) = at.or(self.reported_cell.map(|cell| (cell.0, cell.1, false))) {
                    self.report_mouse(
                        MouseAction::Release(button),
                        (at.0, at.1),
                        &event.modifiers,
                        cx,
                    );
                }

                self.reported_cell = None;
            }
            Some(Press::Link { url, .. }) => cx.emit(TerminalEvent::OpenLink(url)),
            Some(Press::Thumb { .. }) => {
                self.show_bar();
                cx.notify();
            }
            Some(Press::Select) | None => {}
        }
    }

    /// A release the window never saw (focus lost mid-drag): the drag ends, and a program reading the mouse is told.
    fn drop_lost_press(&mut self, modifiers: &Modifiers, cx: &mut Context<Self>) {
        match self.press.take() {
            Some(Press::Report(button)) => {
                if let Some(cell) = self.reported_cell.take() {
                    self.report_mouse(MouseAction::Release(button), cell, modifiers, cx);
                }
            }
            Some(Press::Thumb { .. }) => {
                self.show_bar();
                cx.notify();
            }
            Some(Press::Select | Press::Link { .. }) | None => {}
        }
    }

    pub(super) fn mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.press.is_some() && event.pressed_button.is_none() {
            self.drop_lost_press(&event.modifiers, cx);
        }

        if matches!(self.press, Some(Press::Thumb { .. })) {
            self.drag_thumb(event.position);
            cx.notify();

            return;
        }

        let Some(layout) = self.layout.get() else {
            return;
        };
        let inside = layout.bounds.contains(&event.position);
        let over_bar = in_bar_zone(layout.bounds, event.position, self.chrome());

        if over_bar != self.bar_hovered {
            self.bar_hovered = over_bar;
            cx.notify();
        }

        let Some(at) = self.cell_at(event.position) else {
            return;
        };

        match &self.press {
            Some(Press::Report(button)) => {
                let button = *button;

                if self.reported_cell != Some((at.0, at.1)) {
                    self.reported_cell = Some((at.0, at.1));
                    self.report_mouse(
                        MouseAction::Move(button),
                        (at.0, at.1),
                        &event.modifiers,
                        cx,
                    );
                }

                return;
            }
            Some(Press::Link { at: start, .. }) if *start != (at.0, at.1) => {
                let start = *start;

                self.screen
                    .select(start.0, start.1, false, Granularity::Cell);
                self.screen.extend_selection(at.0, at.1, at.2);
                self.press = Some(Press::Select);
                cx.notify();

                return;
            }
            Some(Press::Select) if event.pressed_button == Some(MouseButton::Left) => {
                self.screen.extend_selection(at.0, at.1, at.2);
                cx.notify();

                return;
            }
            _ => {}
        }

        if !inside {
            if self.hovered.take().is_some() {
                cx.notify();
            }

            return;
        }

        if event.pressed_button.is_none()
            && reporting(self.screen.mode())
            && self.reported_cell != Some((at.0, at.1))
        {
            self.reported_cell = Some((at.0, at.1));
            self.report_mouse(
                MouseAction::Move(Button::None),
                (at.0, at.1),
                &event.modifiers,
                cx,
            );
        }

        let hovered = if over_bar {
            None
        } else {
            self.hovered
                .as_ref()
                .filter(|address| address.covers(at.0, at.1))
                .cloned()
                .or_else(|| self.screen.address_at(at.0, at.1))
        };

        if hovered != self.hovered {
            self.hovered = hovered;
            cx.notify();
        }
    }

    /// Trackpads give pixels and scroll by them; a wheel's notches glide there in a few frames.
    pub(super) fn scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let line_height = self.line_height();
        let delta = f32::from(event.delta.pixel_delta(px(line_height)).y);
        let mode = self.screen.mode();
        let program_wants_it = reporting(mode) && !forces_selection(&event.modifiers);

        if program_wants_it || wheel_as_arrows(true, 1, mode).is_some() {
            self.wheel_rest += delta;

            let lines = (self.wheel_rest / line_height).trunc();

            if lines == 0. {
                return;
            }

            self.wheel_rest -= lines * line_height;

            let count = lines.abs() as usize;
            let up = lines > 0.;

            if program_wants_it {
                let at = self.cell_at(event.position).unwrap_or((0, 0, false));
                let action = if up {
                    MouseAction::WheelUp
                } else {
                    MouseAction::WheelDown
                };

                for _ in 0..count {
                    self.report_mouse(action, (at.0, at.1), &event.modifiers, cx);
                }
            } else if let Some(arrows) = wheel_as_arrows(up, count, mode)
                && !self.read_only
            {
                cx.emit(TerminalEvent::Input(arrows));
            }

            return;
        }

        let current = self.scrolling.position(&self.screen, line_height);

        match event.delta {
            ScrollDelta::Pixels(_) => {
                self.glide = None;
                self.scrolling
                    .scroll_by(&mut self.screen, line_height, delta);
            }
            ScrollDelta::Lines(_) => {
                let from_target = self.glide.as_ref().map_or(current, |glide| glide.to);
                let limit = Scrolling::limit(&self.screen, line_height);

                self.glide = Some(Glide {
                    from: current,
                    to: (from_target + delta).clamp(0., limit),
                    started: Instant::now(),
                });
            }
        }

        self.show_bar();
        cx.notify();
    }
}
