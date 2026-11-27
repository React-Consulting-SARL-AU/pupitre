use std::sync::Arc;

use contract::schema::ProcessesListResult;
use gpui::HeadlessAppContext;

use crate::i18n::Locale;
use crate::screenshots::{both_themes, shell_on};
use crate::stores::navigation::View;
use crate::views::activity::Activity;

const RECORDED: &str = include_str!("../../../demo/activity/processes.json");

fn headless() -> HeadlessAppContext {
    HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(ui::Assets),
        gpui_platform::current_headless_renderer,
    )
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_activity() {
    let mut cx = headless();
    let window = shell_on(&mut cx, Locale::En, View::Activity);
    let recorded: serde_json::Value =
        serde_json::from_str(RECORDED).unwrap_or_else(|error| panic!("{error}"));
    let listed: ProcessesListResult =
        serde_json::from_value(serde_json::json!({ "processes": recorded["demo-atelier"] }))
            .unwrap_or_else(|error| panic!("{error}"));

    cx.update(|cx| {
        Activity::get(cx).update(cx, |activity, cx| activity.show(listed, &[61234], cx));
    });

    both_themes(&mut cx, window, "activity");
}
