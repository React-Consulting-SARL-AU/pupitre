use std::sync::Arc;

use contract::schema::AccessListResult;
use gpui::HeadlessAppContext;

use crate::i18n::Locale;
use crate::screenshots::{both_themes, shell_on};
use crate::stores::navigation::View;
use crate::views::access::store::Access;

const RECORDED: &str = include_str!("../../../demo/access/keys.json");

fn headless() -> HeadlessAppContext {
    HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(ui::Assets),
        gpui_platform::current_headless_renderer,
    )
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_access() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::En, View::Access);
    let listed: AccessListResult =
        serde_json::from_str(RECORDED).unwrap_or_else(|error| panic!("{error}"));

    cx.run_until_parked();
    cx.update(|cx| {
        Access::get(cx).update(cx, |access, cx| access.take("demo-atelier", Ok(listed), cx));
    });

    both_themes(&mut cx, window, "access");
}
