use gpui::{
    App, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role, SharedString,
    StatefulInteractiveElement, Styled, Window, div,
};

/// What assistive readers announce: a polite status and an assertive alert, never drawn.
/// Mounted once at the shell's root, so a step that swaps the whole panel does not drop the words.
#[derive(IntoElement)]
pub struct LiveRegion {
    polite: SharedString,
    assertive: SharedString,
}

impl LiveRegion {
    pub fn new(polite: impl Into<SharedString>, assertive: impl Into<SharedString>) -> Self {
        Self {
            polite: polite.into(),
            assertive: assertive.into(),
        }
    }
}

impl RenderOnce for LiveRegion {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let unseen = |id: &'static str, role: Role, words: SharedString| {
            div()
                .id(id)
                .absolute()
                .size_0()
                .overflow_hidden()
                .role(role)
                .aria_label(words)
        };

        div()
            .debug_selector(|| LIVE_REGION.into())
            .absolute()
            .size_0()
            .child(unseen("live-polite", Role::Status, self.polite))
            .child(unseen("live-assertive", Role::Alert, self.assertive))
    }
}

const LIVE_REGION: &str = "live-region";

#[cfg(test)]
mod tests {
    use gpui::{Context, Render, TestAppContext, px};

    use super::*;
    use crate::testing::rooted;

    struct Host;

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(LiveRegion::new(
                "The server is reachable",
                "The install stopped",
            ))
        }
    }

    #[gpui::test]
    fn the_announcements_take_no_room(cx: &mut TestAppContext) {
        let (_, cx) = rooted(cx, |_, _| Host);
        let region = cx.debug_bounds(LIVE_REGION).expect("the region is mounted");

        assert_eq!(region.size, gpui::size(px(0.), px(0.)));
    }
}
