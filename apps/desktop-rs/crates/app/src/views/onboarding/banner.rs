use agent_client::ChannelState;
use gpui::{AnyElement, App, IntoElement, ParentElement, Styled, div};
use ui::scale::u;
use ui::{Callout, CalloutTone};

use crate::i18n::{fill, t};
use crate::stores::account::AccountArea;
use crate::stores::channels::Channels;
use crate::views::scaffold::account_said;

/// Above every step: the licence that holds the install, else the connection being sought again.
pub fn banner(server: Option<(&str, &str)>, cx: &mut App) -> Option<AnyElement> {
    let strings = t(cx);
    let words = &strings.onboarding;
    let refusal = AccountArea::get(cx)
        .read(cx)
        .state
        .as_ref()
        .and_then(|state| state.refusal.clone());

    let callout = if let Some(refusal) = refusal {
        let (_, fix) = account_said(strings, &refusal);

        Callout::new(CalloutTone::Warn, words.usage_held).fix(fix)
    } else {
        let (id, name) = server?;

        if Channels::get(cx).read(cx).state_of(id) != ChannelState::Lost {
            return None;
        }

        Callout::new(
            CalloutTone::Warn,
            fill(words.channel_lost, &[("name", name)]),
        )
        .fix(Some(words.channel_retrying))
    };

    Some(
        div()
            .flex_none()
            .px(u(32.))
            .pt_3()
            .child(callout)
            .into_any_element(),
    )
}
