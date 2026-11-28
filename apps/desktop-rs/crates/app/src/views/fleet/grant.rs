use gpui::{AnyElement, App, IntoElement, ParentElement, Styled, div, relative};
use platform::ServerGrant;
use ui::scale::u;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, ErrorNotice, Fact, IconName, Label, StatusDot,
    StatusShape, Tone, TypeExt, WaitingNotice,
};

use super::store::{Fleet, Opening};
use crate::i18n::{Strings, t};
use crate::views::install::duration::spoken;

fn look(grant: &ServerGrant, strings: &Strings) -> (StatusShape, Tone, &'static str) {
    let words = &strings.fleet;

    if grant.withdrawn() {
        (StatusShape::Struck, Tone::Danger, words.row_withdrawn)
    } else if grant.pending() {
        (StatusShape::Breathing, Tone::Warn, words.row_pending)
    } else {
        (StatusShape::Filled, Tone::Ok, words.row_granted)
    }
}

/// A status this version does not name is shown as the platform wrote it.
fn status_label(grant: &ServerGrant, strings: &Strings) -> String {
    let words = &strings.fleet;

    match grant.status.as_str() {
        "active" => words.status_active,
        "enrolling" => words.status_enrolling,
        "grace" => words.status_grace,
        "revoked" => words.status_revoked,
        "suspended" => words.status_suspended,
        other => other,
    }
    .to_owned()
}

/// The console's word on a granted server, then the organization that granted it.
pub fn grant_detail(grant: &ServerGrant, cx: &App) -> Vec<AnyElement> {
    let strings = t(cx);
    let colors = cx.theme().colors;
    let (shape, tone, label) = look(grant, strings);

    let state = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(Label::new(strings.fleet.row_platform_state))
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(6.))
                .font_data()
                .text_small()
                .text_color(colors.ink_2)
                .child(StatusDot::new(shape, tone).size(9.))
                .child(format!("{label} · {}", status_label(grant, strings))),
        )
        .into_any_element();

    let organization = grant.organization.as_ref().map(|organization| {
        Fact::new(strings.fleet.row_organization, organization.name.clone())
            .prose()
            .into_any_element()
    });

    std::iter::once(state).chain(organization).collect()
}

/// Opening a granted server: withdrawn says why, pending waits for the console's key, a refusal offers again.
pub fn grant_open(server_id: &str, grant: &ServerGrant, cx: &mut App) -> Option<AnyElement> {
    let strings = t(cx);
    let words = &strings.fleet;
    let colors = cx.theme().colors;

    if grant.withdrawn() {
        return Some(
            div()
                .mt_4()
                .pl(u(28.))
                .line_height(relative(1.625))
                .text_color(colors.ink_3)
                .child(words.row_withdrawn_detail)
                .into_any_element(),
        );
    }

    let fleet = Fleet::get(cx);
    let opening = fleet.read(cx).opening.clone();
    let waiting = opening == Opening::Waiting(server_id.to_owned());
    let refused = opening == Opening::Refused(server_id.to_owned());

    if grant.opened && !(waiting || refused) {
        return None;
    }

    let open = |id: &str| {
        let fleet = fleet.clone();
        let id = id.to_owned();

        move |_: &mut gpui::Window, cx: &mut App| fleet.update(cx, |fleet, cx| fleet.open(&id, cx))
    };
    let press = open(server_id);

    Some(
        div()
            .mt_4()
            .pl(u(28.))
            .flex()
            .flex_col()
            .gap_4()
            .children((!grant.opened).then(|| {
                div().child(
                    Button::new(format!("fleet-open-{server_id}"), words.row_open)
                        .icon(IconName::ArrowRight)
                        .size(ButtonSize::Sm)
                        .variant(ButtonVariant::Inverse)
                        .disabled(grant.pending())
                        .on_click(move |_, window, cx| press(window, cx)),
                )
            }))
            .children(waiting.then(|| {
                WaitingNotice::new(format!("fleet-waiting-{server_id}"), words.waiting_title)
                    .detail(words.waiting_detail)
                    .elapsed(spoken(cx))
            }))
            .children(refused.then(|| {
                ErrorNotice::new(
                    format!("fleet-refused-{server_id}"),
                    words.refusal_withdrawn,
                )
                .fix(Some(words.refusal_withdrawn_fix))
                .retry(strings.common.retry, open(server_id))
            }))
            .into_any_element(),
    )
}
