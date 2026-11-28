use contract::FREE_SERVERS;
use contract::schema::License;
use gpui::{AnyElement, App, IntoElement, ParentElement, Styled, div};
use platform::UsageRight;
use ui::{Button, ButtonSize, ButtonVariant, Callout, CalloutTone, IconName};

use crate::i18n::{fill, t};
use crate::runtime::reenroll::{Reenroll, Repair};
use crate::stores::account::AccountArea;
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::scaffold::refused;

/// Without a usage right or a known device the platform would refuse the enrolment anyway.
fn repairable(cx: &mut App) -> bool {
    AccountArea::get(cx)
        .read(cx)
        .state
        .as_ref()
        .is_some_and(|state| {
            matches!(state.usage, UsageRight::Granted { .. }) && state.view.device.is_some()
        })
}

/// Electron's `ServerRestrictedNotice`: the server reads, refuses the rest, and says how to get it back.
pub fn restricted_notice(cx: &mut App) -> Option<AnyElement> {
    let server = Servers::get(cx).read(cx).active()?.to_owned();
    let machine = Snapshot::get(cx)
        .read(cx)
        .of(Some(&server))
        .filter(|snapshot| snapshot.license == License::Restricted)
        .map(|snapshot| snapshot.machine.arch.as_str().to_owned())?;
    let strings = t(cx);
    let words = &strings.shell;
    let repair = Reenroll::get(cx).read(cx).of(&server);
    let console = AccountArea::get(cx)
        .read(cx)
        .state
        .as_ref()
        .map(|state| state.console_url.clone());

    let mut actions = div().flex().items_center().gap_2();

    if repairable(cx) {
        let (target, arch) = (server.clone(), machine);

        actions = actions.child(
            Button::new("restricted-repair", words.restricted_repair)
                .icon(IconName::KeyRound)
                .variant(ButtonVariant::Inverse)
                .size(ButtonSize::Sm)
                .loading(matches!(repair, Repair::Running(_)))
                .on_click(move |_, _, cx| {
                    let arch = arch.clone();

                    Reenroll::get(cx).update(cx, |reenroll, cx| reenroll.repair(&target, arch, cx));
                }),
        );
    }

    if let Some(console) = console {
        actions = actions.child(
            Button::new("restricted-console", words.restricted_console)
                .icon(IconName::ExternalLink)
                .size(ButtonSize::Sm)
                .on_click(move |_, _, cx| cx.open_url(&console)),
        );
    }

    let failure = match &repair {
        Repair::Failed(_, error) => Some(refused("restricted-repair-refused", error, cx)),
        _ => None,
    };

    Some(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                Callout::new(CalloutTone::Danger, words.restricted_message)
                    .fix(Some(fill(
                        words.restricted_fix,
                        &[
                            ("free", &FREE_SERVERS.to_string()),
                            ("support", platform::SUPPORT_CONTACT),
                        ],
                    )))
                    .action(actions),
            )
            .children(failure)
            .into_any_element(),
    )
}
