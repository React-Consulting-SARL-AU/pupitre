use crate::i18n::Locale;
use crate::screenshots::{both_themes, headless, shell_narrow, shell_on};
use crate::stores::navigation::View;

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_ports() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::Fr, View::Ports);

    both_themes(&mut cx, window, "ports");

    let mut cx = headless();
    let narrow = shell_narrow(&mut cx, Locale::Fr, View::Ports);

    both_themes(&mut cx, narrow, "ports-narrow");
}
