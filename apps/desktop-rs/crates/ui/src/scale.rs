//! The app-wide zoom: sizes are design pixels through [`u`], rems that `set_rem_size(16 × scale)` scales together.

use gpui::{App, Global, Pixels, Rems, Window, px, rems};

/// Chromium's zoom, 1.2 to the power of the zoom level, from level -3 to 3 by halves as Electron's
/// `zoomIn` / `zoomOut` roles step; past three levels either way a desktop app stops reading well.
pub const STEPS: [f32; 13] = [
    0.578_704, 0.633_938, 0.694_444, 0.760_726, 0.833_333, 0.912_871, 1., 1.095_445, 1.2,
    1.314_534, 1.44, 1.577_441, 1.728,
];

/// The size of a rem at scale 1, gpui's own default.
const REM: f32 = 16.;

struct Scale(f32);

impl Global for Scale {}

/// The zoom in force, 1 until the app sets one.
pub fn get(cx: &App) -> f32 {
    cx.try_global::<Scale>().map_or(1., |scale| scale.0)
}

/// Sets the zoom for every open window; the app keeps it and sets it again at launch.
pub fn set(scale: f32, cx: &mut App) {
    let scale = scale.clamp(STEPS[0], STEPS[STEPS.len() - 1]);

    cx.set_global(Scale(scale));
    crate::theme::Theme::rescale(cx);
    // Deferred: the menu's shortcut arrives while its own window is being updated, which could not be reached now.
    cx.defer(move |cx| {
        for window in cx.windows() {
            window.update(cx, |_, window, _| apply(window, scale)).ok();
        }
    });
}

/// The next step up (`by` 1) or down (`by` -1) from the zoom in force, for Zoom In and Zoom Out.
pub fn step(by: i32, cx: &App) -> f32 {
    let now = get(cx);
    let at = STEPS
        .iter()
        .position(|step| (step - now).abs() < 0.001)
        .unwrap_or_else(|| STEPS.partition_point(|step| *step < now));
    let next = (at as i32 + by).clamp(0, STEPS.len() as i32 - 1);

    STEPS[next as usize]
}

/// For a window opened after the zoom was set: its rems take the zoom in force.
pub fn adopt(window: &mut Window, cx: &App) {
    apply(window, get(cx));
}

fn apply(window: &mut Window, scale: f32) {
    window.set_rem_size(px(REM * scale));
    window.refresh();
}

/// A design pixel as a length that follows the zoom.
pub fn u(design: f32) -> Rems {
    rems(design / REM)
}

/// A design pixel in the window's pixels at its zoom, for the few places gpui takes `Pixels`:
/// arithmetic against measured bounds, margins of anchored overlays, font sizes handed to the shaper.
pub fn on(design: f32, window: &Window) -> Pixels {
    u(design).to_pixels(window.rem_size())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_step_is_half_a_chromium_zoom_level() {
        for pair in STEPS.windows(2) {
            assert!(
                (pair[1] / pair[0] - 1.2_f32.sqrt()).abs() < 0.001,
                "{pair:?}"
            );
        }
    }

    #[gpui::test]
    fn the_steps_walk_up_and_down_and_stop_at_the_bounds(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            crate::init(cx);
            assert_eq!(step(1, cx), 1.095_445);
            set(step(-1, cx), cx);
            assert_eq!(get(cx), 0.912_871);
            set(9., cx);
            assert_eq!(get(cx), 1.728);
            assert_eq!(step(1, cx), 1.728);
        });
    }

    struct Host;

    impl gpui::Render for Host {
        fn render(
            &mut self,
            _: &mut Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::{InteractiveElement, ParentElement, Styled, div};

            div().flex().child(
                div()
                    .debug_selector(|| "zoomed-button".into())
                    .child(crate::button::Button::new("save", "Save the configuration")),
            )
        }
    }

    #[gpui::test]
    fn zoom_in_from_a_shortcut_grows_text_and_boxes_of_its_own_window(
        cx: &mut gpui::TestAppContext,
    ) {
        let (_, cx) = crate::testing::rooted(cx, |_, _| Host);
        let before = cx.debug_bounds("zoomed-button").unwrap_or_default();

        cx.update(|_, cx| set(1.25, cx));
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();

        let after = cx.debug_bounds("zoomed-button").unwrap_or_default();
        let grown = after.size.height / before.size.height;

        assert!((grown - 1.25).abs() < 0.05, "{before:?} → {after:?}");
        assert!(
            after.size.width > before.size.width * 1.2,
            "the label grew with its box"
        );
    }
}
