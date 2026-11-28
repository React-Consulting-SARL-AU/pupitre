use crate::screen::Screen;

pub const THUMB_MIN: f32 = 32.;

/// The scrollback position in pixels: the grid scrolls by whole lines, the rest is drawn as an offset.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Scrolling {
    fraction: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thumb {
    pub top: f32,
    pub length: f32,
}

impl Scrolling {
    /// How far the rows are pushed down, between zero and one line.
    pub fn fraction(&self) -> f32 {
        self.fraction
    }

    /// The viewport row drawn first: the one above the top shows only while a fraction is revealed.
    pub fn first_line(&self) -> i32 {
        if self.fraction > 0. { -1 } else { 0 }
    }

    /// Pixels scrolled back from the live bottom.
    pub fn position(&self, screen: &Screen, line_height: f32) -> f32 {
        let (_, offset) = screen.scroll_position();

        offset as f32 * line_height + self.fraction
    }

    pub fn limit(screen: &Screen, line_height: f32) -> f32 {
        let (history, _) = screen.scroll_position();

        history as f32 * line_height
    }

    pub fn set(&mut self, screen: &mut Screen, line_height: f32, position: f32) {
        let (_, offset) = screen.scroll_position();
        let position = position.clamp(0., Self::limit(screen, line_height));
        let lines = (position / line_height).floor();

        self.fraction = position - lines * line_height;
        screen.scroll(lines as i32 - offset as i32);
    }

    /// Positive goes back into the scrollback.
    pub fn scroll_by(&mut self, screen: &mut Screen, line_height: f32, delta: f32) {
        let position = self.position(screen, line_height) + delta;

        self.set(screen, line_height, position);
    }

    pub fn to_bottom(&mut self, screen: &mut Screen) {
        self.fraction = 0.;
        screen.scroll_to_bottom();
    }

    pub fn at_bottom(&self, screen: &Screen) -> bool {
        self.fraction == 0. && screen.scroll_position().1 == 0
    }
}

/// The thumb on a track as tall as the viewport, or none when there is nothing to scroll back to.
pub fn thumb(track: f32, viewport: f32, limit: f32, position: f32) -> Option<Thumb> {
    if limit <= 0. || track <= 0. {
        return None;
    }

    let length = (track * viewport / (viewport + limit)).clamp(THUMB_MIN.min(track), track);
    let top = (track - length) * (1. - position / limit);

    Some(Thumb { top, length })
}

/// The position a thumb dragged to `top` stands for.
pub fn position_at(track: f32, length: f32, limit: f32, top: f32) -> f32 {
    let room = track - length;

    if room <= 0. {
        return 0.;
    }

    limit * (1. - (top / room).clamp(0., 1.))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::Size;

    const LINE: f32 = 17.;

    fn screen_with_history(lines: usize) -> Screen {
        let mut screen = Screen::new(Size { cols: 20, rows: 4 });

        for index in 0..lines + 4 {
            screen.feed(format!("line {index}\r\n").as_bytes());
        }

        screen
    }

    #[test]
    fn scrolls_by_pixels_keeping_the_part_of_a_line_as_an_offset() {
        let mut screen = screen_with_history(10);
        let mut scrolling = Scrolling::default();

        scrolling.scroll_by(&mut screen, LINE, 40.);

        assert_eq!(screen.scroll_position().1, 2);
        assert!((scrolling.fraction() - 6.).abs() < 0.001);
        assert_eq!(scrolling.first_line(), -1);
        assert!((scrolling.position(&screen, LINE) - 40.).abs() < 0.001);
    }

    #[test]
    fn stops_at_both_ends_of_the_scrollback() {
        let mut screen = screen_with_history(10);
        let mut scrolling = Scrolling::default();
        let (history, _) = screen.scroll_position();

        scrolling.scroll_by(&mut screen, LINE, 10_000.);

        assert_eq!(screen.scroll_position().1, history);
        assert_eq!(scrolling.fraction(), 0.);

        scrolling.scroll_by(&mut screen, LINE, -20_000.);

        assert!(scrolling.at_bottom(&screen));
        assert_eq!(scrolling.first_line(), 0);
    }

    #[test]
    fn keeps_the_text_in_place_while_new_output_arrives() {
        let mut screen = screen_with_history(10);
        let mut scrolling = Scrolling::default();

        scrolling.scroll_by(&mut screen, LINE, 20.);
        screen.feed(b"more\r\n");

        assert_eq!(screen.scroll_position().1, 2);
        assert!((scrolling.fraction() - 3.).abs() < 0.001);
    }

    #[test]
    fn sizes_the_thumb_by_what_is_shown_and_places_it_by_the_position() {
        let at_bottom = thumb(200., 200., 600., 0.).expect("a thumb");
        let at_top = thumb(200., 200., 600., 600.).expect("a thumb");

        assert_eq!(at_bottom.length, 50.);
        assert_eq!(at_bottom.top, 150.);
        assert_eq!(at_top.top, 0.);
        assert_eq!(thumb(200., 200., 0., 0.), None);
        assert_eq!(
            thumb(200., 200., 100_000., 0.).map(|thumb| thumb.length),
            Some(THUMB_MIN)
        );
    }

    #[test]
    fn turns_a_dragged_thumb_back_into_a_position() {
        assert_eq!(position_at(200., 50., 600., 150.), 0.);
        assert_eq!(position_at(200., 50., 600., 0.), 600.);
        assert_eq!(position_at(200., 50., 600., 75.), 300.);
        assert_eq!(position_at(200., 50., 600., -30.), 600.);
    }
}
