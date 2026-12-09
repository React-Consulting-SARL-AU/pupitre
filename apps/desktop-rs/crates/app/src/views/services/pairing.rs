use agent_client::CallError;
use gpui::{AnyElement, App, Entity, IntoElement, ParentElement, Styled, div};
use ui::{ActiveTheme, Button, ButtonSize, Callout, CalloutTone, IconName, Section, TypeExt};

use crate::i18n::t;
use crate::runtime::Runtime;
use crate::views::forwards::store::Refused;
use crate::views::project::editors::encoded;
use crate::views::scaffold::refused;
use crate::views::services::store::ServicesStore;

pub const PAIR_COMMAND: &str = "agent.pair";
pub const T3CODE: &str = "ai.t3code";
const LABEL_FALLBACK: &str = "Pupitre";
const LABEL_MAX: usize = 64;

#[derive(Debug)]
pub enum PairingProblem {
    Forward(Refused),
    Agent(CallError),
    Unreadable,
}

/// The agent holds a label to `^[A-Za-z0-9][A-Za-z0-9 ._-]{0,63}$`: what else the computer's name holds becomes a dash.
pub fn pairing_label(name: &str) -> String {
    let label: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || " ._-".contains(c) {
                c
            } else {
                '-'
            }
        })
        .skip_while(|c| !c.is_ascii_alphanumeric())
        .take(LABEL_MAX)
        .collect();

    if label.is_empty() {
        LABEL_FALLBACK.to_owned()
    } else {
        label
    }
}

/// The agent answers with the server's loopback; T3 Code reaches it at this computer's end of the tunnel.
pub fn pairing_link(url: &str, local_port: u16) -> Option<String> {
    let (_, path) = url.strip_prefix("http://127.0.0.1:")?.split_once('/')?;

    if !path.starts_with("pair#token=") {
        return None;
    }

    let local = format!("http://127.0.0.1:{local_port}/{path}");

    Some(format!("t3code://pair?pairingUrl={}", encoded(&local)))
}

fn problem(problem: &PairingProblem, cx: &App) -> AnyElement {
    let strings = t(cx);
    let words = &strings.services;

    match problem {
        PairingProblem::Forward(refusal) => {
            let (message, fix) = refusal.said(strings);

            Callout::new(CalloutTone::Danger, message)
                .fix(fix)
                .into_any_element()
        }
        PairingProblem::Agent(error) => refused("service-pairing-refused", error, cx)
            .bare()
            .into_any_element(),
        PairingProblem::Unreadable => Callout::new(CalloutTone::Danger, words.pairing_unreadable)
            .fix(Some(words.pairing_unreadable_fix.to_owned()))
            .into_any_element(),
    }
}

/// Shown only where the agent serves `agent.pair`: an older one would refuse the gesture.
pub fn pairing(
    module: &str,
    port: Option<u16>,
    server: &str,
    store: &Entity<ServicesStore>,
    cx: &App,
) -> Option<AnyElement> {
    let port = port.filter(|_| module == T3CODE)?;
    let served = Runtime::client(cx)
        .session(server)
        .is_none_or(|hello| hello.allows(PAIR_COMMAND));

    if !served {
        return None;
    }

    let words = &t(cx).services;
    let held = store.read(cx);
    let pairer = store.clone();

    Some(
        Section::new(words.pairing_title)
            .action(
                Button::new("service-pairing-open", words.pairing_open)
                    .icon(IconName::ExternalLink)
                    .size(ButtonSize::Sm)
                    .loading(held.is_pairing())
                    .on_click(move |_, _, cx| {
                        pairer.update(cx, |store, cx| store.pair(port, cx));
                    }),
            )
            .children(held.pairing_problem().map(|found| problem(found, cx)))
            .child(
                div()
                    .text_small()
                    .text_color(cx.theme().colors.ink_3)
                    .child(words.pairing_help),
            )
            .into_any_element(),
    )
}
