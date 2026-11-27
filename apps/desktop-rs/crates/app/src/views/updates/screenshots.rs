use std::sync::Arc;

use agent_client::agent_binary::CarriedAgent;
use contract::compat::Compatibility;
use contract::schema::{ConfigRevision, ConfigState};
use gpui::{
    AppContext, Context, HeadlessAppContext, IntoElement, ParentElement, Render, Styled, Window,
    div,
};
use platform::{AgentOffer, AgentUpdateState, OfferSource, VersionOrder};
use ui::ActiveTheme;

use crate::i18n::Locale;
use crate::screenshots::{both_themes, open};
use crate::testing;
use crate::views::updates::banner::banner;
use crate::views::updates::store::AgentUpdate;

fn headless() -> HeadlessAppContext {
    HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(ui::Assets),
        gpui_platform::current_headless_renderer,
    )
}

struct Host;

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .p_6()
            .bg(cx.theme().colors.base)
            .children(banner(cx))
    }
}

fn state(order: VersionOrder, config: ConfigState) -> AgentUpdateState {
    AgentUpdateState {
        installed: Some("2.7.0".to_owned()),
        config: Some(ConfigRevision {
            revision: 9,
            expected: 10,
            state: config,
        }),
        offer: Some(AgentOffer {
            agent: CarriedAgent {
                version: "2.8.0".to_owned(),
                arch: "amd64".to_owned(),
                notes: vec!["Port spans follow a project's processes across restarts.".to_owned()],
                signed: true,
            },
            source: OfferSource::App,
        }),
        order,
        platform: true,
        verdict: Compatibility::Ok,
        floor: None,
    }
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_agent_update() {
    for (order, config, name) in [
        (VersionOrder::Ahead, ConfigState::Current, "update-ahead"),
        (VersionOrder::Same, ConfigState::Pending, "update-migration"),
        (VersionOrder::Behind, ConfigState::Current, "update-behind"),
    ] {
        let mut cx = headless();

        cx.update(|cx| {
            testing::app(Locale::En, cx);
            testing::show_recording("demo-atelier", cx);
            AgentUpdate::get(cx);
        });

        let window = open(&mut cx, 940., 420., |_, cx| cx.new(|_| Host));

        // The first read is refused by the test's launcher; the state shown is laid once it settled.
        cx.run_until_parked();
        cx.update(|cx| {
            let update = AgentUpdate::get(cx);
            let server = crate::stores::servers::Servers::get(cx)
                .read(cx)
                .active()
                .unwrap_or_default()
                .to_owned();

            update.update(cx, |update, cx| {
                update.take(&server, Ok(state(order, config)), cx)
            });
        });

        both_themes(&mut cx, window, name);
    }
}
