use gpui::{AnyElement, App, Entity, IntoElement, ParentElement, Styled, div};
use platform::PendingKeyApproval;
use ui::{
    ActiveTheme, Button, ButtonSize, Callout, CalloutTone, ErrorNotice, Icon, IconName, Panel,
    Section, TypeExt,
};

use crate::i18n::{fill, t};
use crate::stores::account::approvals::{Approvals, Progress, approval_key, approval_said};

fn row(approval: &PendingKeyApproval, store: &Entity<Approvals>, cx: &App) -> AnyElement {
    let strings = t(cx);
    let words = &strings.key_approvals;
    let colors = cx.theme().colors;
    let key = approval_key(approval);
    let progress = store.read(cx).progress.get(&key).cloned();
    let person = if approval.user.name.is_empty() {
        approval.user.email.as_str()
    } else {
        approval.user.name.as_str()
    };
    let named = [
        ("device", approval.device.name.as_str()),
        ("person", person),
        ("server", approval.server.name.as_str()),
    ];

    let allow = (progress != Some(Progress::Allowed)).then(|| {
        let (approver, held) = (store.clone(), approval.clone());

        Button::new(format!("approval-allow-{key}"), words.allow)
            .icon(IconName::ShieldCheck)
            .size(ButtonSize::Sm)
            .loading(progress == Some(Progress::Signing))
            .on_click(move |_, _, cx| approver.update(cx, |store, cx| store.approve(&held, cx)))
    });

    let outcome: Option<AnyElement> = match &progress {
        Some(Progress::Allowed) => Some(
            Callout::new(CalloutTone::Ok, fill(words.allowed, &named))
                .bare()
                .into_any_element(),
        ),
        Some(Progress::Refused(error)) => {
            let (message, fix) = approval_said(error, approval, strings);

            Some(
                ErrorNotice::new(format!("approval-refused-{key}"), message)
                    .fix(fix)
                    .bare()
                    .into_any_element(),
            )
        }
        Some(Progress::Signing) | None => None,
    };

    div()
        .flex()
        .flex_col()
        .gap_3()
        .px_4()
        .py_3()
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(Icon::new(IconName::KeyRound, colors.ink_3).size(14.))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .truncate()
                                .text_control()
                                .text_color(colors.ink)
                                .child(fill(words.request, &named)),
                        )
                        .child(
                            div()
                                .flex()
                                .min_w_0()
                                .gap_2()
                                .font_data()
                                .text_caption()
                                .text_color(colors.ink_3)
                                .child(div().truncate().child(approval.user.email.clone()))
                                .child(div().truncate().child(approval.device.fingerprint.clone())),
                        ),
                )
                .children(allow),
        )
        .children(outcome)
        .into_any_element()
}

/// Electron's `AccountKeyApprovals`: shown only while the console asks this computer for something.
pub fn approvals(store: &Entity<Approvals>, cx: &App) -> Option<AnyElement> {
    let listed = store
        .read(cx)
        .list
        .as_ref()
        .filter(|listed| !listed.is_empty())?;

    Some(
        Section::new(t(cx).key_approvals.heading)
            .child(
                Panel::new()
                    .list()
                    .children(listed.iter().map(|approval| row(approval, store, cx))),
            )
            .into_any_element(),
    )
}
