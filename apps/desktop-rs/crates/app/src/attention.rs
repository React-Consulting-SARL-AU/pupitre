//! Electron's `attention.ts`: a coding agent stopped on a question is announced once by a system notification
//! while the window is not in front, and the dock badge counts the sessions waiting. Own folder only.

use gpui::{App, AppContext};
use system::{AppIdentity, Attention, AttentionSink, Badge, DockBadge, Notifier, SystemNotifier};

use crate::i18n::{Strings, fill, t};
use crate::views::settings::SettingsStore;
use crate::views::terminals::Terminals;

/// What one reading of the terminals hands the system: the badge, and a notification per new waiting session.
pub struct Sink<'a> {
    pub notifier: &'a dyn Notifier,
    pub badge: &'a dyn Badge,
    pub focused: bool,
    pub allowed: bool,
    pub strings: &'a Strings,
    /// The waiting sessions by id, with how a notification names them.
    pub named: &'a [(String, String)],
}

impl AttentionSink for Sink<'_> {
    fn badge(&mut self, count: usize) {
        self.badge.set(count);
    }

    fn focused(&self) -> bool {
        self.focused
    }

    fn allowed(&self) -> bool {
        self.allowed
    }

    fn notify(&mut self, session: &str) {
        let Some((_, title)) = self.named.iter().find(|(id, _)| id == session) else {
            return;
        };
        let words = &self.strings.settings;
        let body = fill(words.attention_body, &[("title", title)]);

        match self.notifier.notify(words.attention_title, &body) {
            Ok(()) => log::info!("attention: {title} announced"),
            Err(error) => log::warn!("attention: the notification was not shown: {error}"),
        }
    }
}

struct Watcher {
    attention: Attention,
    notifier: SystemNotifier,
}

fn focused(cx: &mut App) -> bool {
    cx.windows().into_iter().any(|window| {
        window
            .update(cx, |_, window, _| window.is_window_active())
            .unwrap_or(false)
    })
}

/// Follows the terminals' states for the run; the notifier carries the run's identity, so a trial is named so.
pub fn install(identity: &AppIdentity, cx: &mut App) {
    let watcher = cx.new(|_| Watcher {
        attention: Attention::default(),
        notifier: SystemNotifier::new(identity),
    });
    let terminals = Terminals::get(cx);

    cx.observe(&terminals, move |terminals, cx| {
        let strings = t(cx);
        let named = terminals.read(cx).waiting(strings);
        let allowed = SettingsStore::get(cx).read(cx).preferences().notifications;
        let focused = focused(cx);

        watcher.update(cx, |watcher, _| {
            let mut sink = Sink {
                notifier: &watcher.notifier,
                badge: &DockBadge,
                focused,
                allowed,
                strings,
                named: &named,
            };

            watcher
                .attention
                .read(named.iter().map(|(id, _)| id.as_str()), &mut sink);
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::i18n::Locale;

    #[derive(Default)]
    struct Shown(RefCell<Vec<(String, String)>>);

    impl Notifier for Shown {
        fn notify(&self, title: &str, body: &str) -> Result<(), String> {
            self.0
                .borrow_mut()
                .push((title.to_owned(), body.to_owned()));
            Ok(())
        }
    }

    #[derive(Default)]
    struct Counted(RefCell<Vec<usize>>);

    impl Badge for Counted {
        fn set(&self, count: usize) {
            self.0.borrow_mut().push(count);
        }
    }

    fn named(ids: &[&str]) -> Vec<(String, String)> {
        ids.iter()
            .map(|id| ((*id).to_owned(), format!("Claude · {id}")))
            .collect()
    }

    fn read(
        attention: &mut Attention,
        waiting: &[&str],
        focused: bool,
        allowed: bool,
        notifier: &Shown,
        badge: &Counted,
    ) {
        let named = named(waiting);
        let mut sink = Sink {
            notifier,
            badge,
            focused,
            allowed,
            strings: Locale::Fr.strings(),
            named: &named,
        };

        attention.read(waiting.iter().copied(), &mut sink);
    }

    #[test]
    fn a_waiting_session_is_announced_once_and_the_badge_counts_them() {
        let (mut attention, shown, badge) =
            (Attention::default(), Shown::default(), Counted::default());

        read(&mut attention, &["shop"], false, true, &shown, &badge);
        read(
            &mut attention,
            &["shop", "blog"],
            false,
            true,
            &shown,
            &badge,
        );
        read(&mut attention, &[], false, true, &shown, &badge);

        assert_eq!(
            shown.0.borrow().as_slice(),
            [
                (
                    "Une session a besoin de vous".to_owned(),
                    "Claude · shop vous attend.".to_owned()
                ),
                (
                    "Une session a besoin de vous".to_owned(),
                    "Claude · blog vous attend.".to_owned()
                ),
            ]
        );
        assert_eq!(badge.0.borrow().as_slice(), [1, 2, 0]);
    }

    #[gpui::test]
    fn the_terminals_name_each_session_stopped_on_a_question(cx: &mut gpui::TestAppContext) {
        use std::collections::HashMap;

        use terminal::AgentState;
        use terminal::run::TabKind;

        use crate::views::terminals::TerminalInfo;

        let info = |id: &str, kind: TabKind| TerminalInfo {
            id: id.to_owned(),
            kind,
            title: id.to_owned(),
            automatic: None,
            project: Some("shop".to_owned()),
            dir: None,
            session: None,
            dormant: false,
        };

        cx.update(|cx| crate::testing::app(Locale::En, cx));

        let terminals = cx.update(Terminals::get);
        let waiting = terminals.update(cx, |terminals, cx| {
            terminals.hold(
                vec![
                    info(
                        "a",
                        TabKind::Agent(contract::schema::AgentOpenParamsKind::Claude),
                    ),
                    info("b", TabKind::Shell),
                ],
                cx,
            );
            terminals.set_states(
                HashMap::from([
                    ("a".to_owned(), AgentState::Attention),
                    ("b".to_owned(), AgentState::Working),
                ]),
                cx,
            );

            terminals.waiting(Locale::En.strings())
        });

        assert_eq!(waiting, [("a".to_owned(), "Claude · shop".to_owned())]);
    }

    #[test]
    fn the_preference_off_or_the_window_in_front_leaves_only_the_badge() {
        let (mut attention, shown, badge) =
            (Attention::default(), Shown::default(), Counted::default());

        read(&mut attention, &["shop"], false, false, &shown, &badge);
        read(
            &mut Attention::default(),
            &["shop"],
            true,
            true,
            &shown,
            &badge,
        );

        assert!(shown.0.borrow().is_empty());
        assert_eq!(badge.0.borrow().as_slice(), [1, 1]);
    }
}
