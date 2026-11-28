use gpui::{App, IntoElement, ParentElement, RenderOnce, Styled, Window, div, relative};
use ui::scale::u;
use ui::tokens::RADIUS_SM;
use ui::{ActiveTheme, StatusDot, StatusShape, Tone, TypeExt};

use super::access::{Access, Reach};
use crate::i18n::{fill, t};

/// What the address answered, then what the account would need: read before the server exists.
#[derive(IntoElement)]
pub struct ReachNotice {
    reach: Reach,
}

impl ReachNotice {
    pub fn new(reach: Reach) -> Self {
        Self { reach }
    }
}

impl RenderOnce for ReachNotice {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let strings = t(cx);
        let words = &strings.servers;
        let colors = cx.theme().colors;

        let (dot, said, detail, help) = match &self.reach {
            Reach::Failed(phrase) => {
                let (message, fix) = phrase.said(strings);

                (
                    StatusDot::new(StatusShape::Struck, Tone::Danger),
                    message,
                    fix,
                    None,
                )
            }
            Reach::Reached {
                software,
                ms,
                access,
            } => {
                let reached = fill(
                    words.add_reached,
                    &[("software", software), ("ms", &ms.to_string())],
                );

                match access {
                    Access::Opens => (
                        StatusDot::new(StatusShape::Filled, Tone::Ok),
                        reached,
                        Some(words.add_access_opens.to_owned()),
                        None,
                    ),
                    Access::Password => (
                        StatusDot::new(StatusShape::Filled, Tone::Ok),
                        reached,
                        Some(words.add_access_password.to_owned()),
                        None,
                    ),
                    Access::Manual(phrase) => (
                        StatusDot::new(StatusShape::Empty, Tone::Warn),
                        reached,
                        Some(phrase.said(strings).0),
                        Some(words.add_access_manual_help),
                    ),
                }
            }
        };

        let failed = matches!(self.reach, Reach::Failed(_));
        let note = |text: String| {
            let line = div()
                .mt(u(2.))
                .text_small()
                .line_height(relative(1.625))
                .text_color(colors.ink_3)
                .child(text);

            if failed { line.font_data() } else { line }
        };

        div()
            .flex()
            .items_start()
            .gap(u(10.))
            .rounded(u(RADIUS_SM))
            .bg(colors.sunken)
            .px_3()
            .py(u(10.))
            .child(div().mt(u(2.)).child(dot.size(11.)))
            .child(
                div()
                    .min_w_0()
                    .child(div().text_color(colors.ink).child(said))
                    .children(detail.map(note))
                    .children(help.map(|help| note(help.to_owned()))),
            )
    }
}
