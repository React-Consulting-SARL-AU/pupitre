use std::sync::Arc;

use gpui::{
    AppContext, Context, Entity, HeadlessAppContext, IntoElement, ParentElement, Render, Styled,
    Window, div, px,
};
use ui::ActiveTheme;

use super::host_key::{HostKeyState, HostKeys};
use super::panel::ServersPanel;
use super::store::ServersArea;
use crate::i18n::{Locale, t};
use crate::screenshots::{both_themes, open};
use crate::testing;
use crate::views::scaffold::Screen;

fn headless() -> HeadlessAppContext {
    HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(ui::Assets),
        gpui_platform::current_headless_renderer,
    )
}

/// The panel as Settings frames it: a page column.
struct Frame {
    panel: Entity<ServersPanel>,
}

impl Render for Frame {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(cx.theme().colors.base).child(
            Screen::new("servers-frame", t(cx).servers.panel_heading)
                .child(div().max_w(px(720.)).child(self.panel.clone())),
        )
    }
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_servers() {
    let mut cx = headless();

    cx.update(|cx| testing::app(Locale::En, cx));

    let mut held = None;
    let window = open(&mut cx, 1180., 1400., |window, cx| {
        let panel = cx.new(|cx| ServersPanel::new(window, cx));

        held = Some(panel.clone());
        cx.new(|_| Frame { panel })
    });
    let panel = held.unwrap_or_else(|| panic!("no panel"));

    both_themes(&mut cx, window, "servers-panel");

    cx.update_window(window, |_, window, cx| {
        let first = ServersArea::get(cx)
            .read(cx)
            .servers()
            .first()
            .map(|server| server.id.clone())
            .unwrap_or_default();

        panel.update(cx, |panel, cx| panel.toggle_edit(&first, window, cx));
    })
    .unwrap_or_else(|error| panic!("{error}"));
    both_themes(&mut cx, window, "servers-panel-edit");

    cx.update_window(window, |_, window, cx| {
        panel.update(cx, |panel, cx| {
            panel.editing = None;
            panel.open_form(window, cx);
        });
    })
    .unwrap_or_else(|error| panic!("{error}"));
    both_themes(&mut cx, window, "servers-panel-add");

    cx.update_window(window, |_, _, cx| {
        let first = ServersArea::get(cx)
            .read(cx)
            .servers()
            .first()
            .map(|server| server.id.clone())
            .unwrap_or_default();

        panel.update(cx, |panel, cx| {
            panel.adding = None;
            cx.notify();
        });
        HostKeys::get(cx).update(cx, |keys, cx| {
            keys.state = HostKeyState::Changed {
                server_id: first,
                expected: "SHA256:q3Vb0rJm7XoQ1h8yZk5cT2uWnE4pLs9dFgA6iRvMxYw".into(),
                observed: Some("SHA256:Zt7KcN1pQe4bRw8yHu2mXs5vLd9fGj3aEo6iTkBnYrc".into()),
            };
            cx.notify();
        });
    })
    .unwrap_or_else(|error| panic!("{error}"));
    both_themes(&mut cx, window, "servers-panel-host-key");
}
