use contract::schema::SudoRule;
use gpui::{App, IntoElement};
use ui::{Button, ButtonSize, Callout, CalloutTone, IconName};

use crate::fleet::{Origin, Server};
use crate::i18n::t;
use crate::views::onboarding::Onboarding;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecuringNeed {
    Root,
    Sudo,
}

/// Still on root: the securing never finished; `nopasswd_all`: secured before sudo passwords (decision 0015).
pub fn needs_securing(server: &Server, sudo: Option<SudoRule>) -> Option<SecuringNeed> {
    if server.origin != Origin::App {
        return None;
    }

    if server.user == "root" {
        return Some(SecuringNeed::Root);
    }

    (sudo == Some(SudoRule::NopasswdAll)).then_some(SecuringNeed::Sudo)
}

/// Electron's `DashboardRootNotice`: what the securing left open, and the gesture that runs it again.
pub fn securing_notice(need: SecuringNeed, server: &str, cx: &App) -> impl IntoElement + use<> {
    let strings = t(cx);
    let (message, fix) = match need {
        SecuringNeed::Root => (
            strings.dashboard.root_open_message,
            strings.dashboard.root_open_fix,
        ),
        SecuringNeed::Sudo => (strings.sudo.notice_message, strings.sudo.notice_fix),
    };
    let server = server.to_owned();

    Callout::new(CalloutTone::Warn, message)
        .fix(Some(fix.to_owned()))
        .action(
            Button::new("dashboard-secure-again", strings.onboarding.secure_again)
                .icon(IconName::ShieldCheck)
                .size(ButtonSize::Sm)
                .on_click(move |_, _, cx| {
                    Onboarding::get(cx).update(cx, |onboarding, cx| onboarding.secure(&server, cx));
                }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(origin: Origin, user: &str) -> Server {
        Server {
            id: "cmabc".to_owned(),
            name: "Atelier".to_owned(),
            host: "203.0.113.4".to_owned(),
            port: 22,
            user: user.to_owned(),
            origin,
            slug: None,
            key_path: None,
            grant: None,
        }
    }

    #[test]
    fn root_or_a_passwordless_sudo_asks_for_the_securing_again_on_the_apps_servers_only() {
        assert_eq!(
            needs_securing(&server(Origin::App, "root"), None),
            Some(SecuringNeed::Root)
        );
        assert_eq!(
            needs_securing(&server(Origin::App, "dev"), Some(SudoRule::NopasswdAll)),
            Some(SecuringNeed::Sudo)
        );
        assert_eq!(
            needs_securing(&server(Origin::App, "dev"), Some(SudoRule::Password)),
            None
        );
        assert_eq!(needs_securing(&server(Origin::System, "root"), None), None);
    }
}
