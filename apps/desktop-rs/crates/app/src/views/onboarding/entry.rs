use gpui::{App, IntoElement, ParentElement, Styled, div};
use ui::{ActiveTheme, Button, ButtonSize, ButtonVariant, IconName, StatusDot, StatusShape, Tone};

use super::store::Onboarding;
use crate::i18n::t;

/// Under a server's row: an install left half-way, or a machine the agent was never seen on.
pub fn entry(server_id: &str, cx: &mut App) -> Option<impl IntoElement> {
    let onboarding = Onboarding::get(cx);
    let held = onboarding.read(cx);

    // A channel is only ever noted after the agent's greeting, so even a lost one proves the agent is there.
    let bare = held
        .probes
        .get(server_id)
        .is_some_and(|probe| probe.agent_version.is_none());
    let unfinished = Onboarding::unfinished(server_id, cx);

    if held.is_open() || !(bare || unfinished) {
        return None;
    }

    let words = &t(cx).onboarding;
    let colors = cx.theme().colors;
    let id = server_id.to_owned();

    Some(
        div()
            .mt_4()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .border_t_1()
            .border_color(colors.line)
            .pt_4()
            .child(StatusDot::new(StatusShape::Empty, Tone::Neutral).size(11.))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_color(colors.ink_2)
                    .child(if unfinished {
                        words.entry_unfinished
                    } else {
                        words.entry_no_agent
                    }),
            )
            .child(
                Button::new(
                    format!("onboarding-entry-{id}"),
                    if unfinished {
                        words.entry_resume
                    } else {
                        words.entry_install
                    },
                )
                .icon(IconName::Download)
                .size(ButtonSize::Sm)
                .variant(ButtonVariant::Inverse)
                .on_click(move |_, _, cx| {
                    onboarding.update(cx, |onboarding, cx| {
                        if unfinished {
                            onboarding.resume(cx);
                        } else {
                            onboarding.begin(&id, cx);
                        }
                    });
                }),
            ),
    )
}
