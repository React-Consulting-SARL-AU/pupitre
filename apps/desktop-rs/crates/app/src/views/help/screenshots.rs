use std::sync::Arc;

use gpui::HeadlessAppContext;

use crate::i18n::Locale;
use crate::screenshots::{both_themes, shell_narrow, shell_on};
use crate::stores::navigation::View;

fn headless() -> HeadlessAppContext {
    HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(ui::Assets),
        gpui_platform::current_headless_renderer,
    )
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_help() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::En, View::Help);

    both_themes(&mut cx, window, "help");

    let mut cx = headless();
    let narrow = shell_narrow(&mut cx, Locale::Fr, View::Help);

    both_themes(&mut cx, narrow, "help-narrow-fr");
}
