use std::collections::BTreeSet;

/// The dock badge, the system notification and what decides whether one is wanted.
pub trait AttentionSink {
    fn badge(&mut self, count: usize);

    /// A reader looking at the window needs no notification.
    fn focused(&self) -> bool;

    fn allowed(&self) -> bool;

    fn notify(&mut self, session: &str);
}

/// Acts on the difference with the last reading, so a session that keeps waiting is announced once.
#[derive(Default)]
pub struct Attention {
    waiting: BTreeSet<String>,
}

impl Attention {
    pub fn read<'a>(
        &mut self,
        waiting: impl IntoIterator<Item = &'a str>,
        sink: &mut dyn AttentionSink,
    ) {
        let now: BTreeSet<String> = waiting.into_iter().map(str::to_owned).collect();

        sink.badge(now.len());

        if sink.allowed() && !sink.focused() {
            for session in now.difference(&self.waiting) {
                sink.notify(session);
            }
        }

        self.waiting = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        badges: Vec<usize>,
        notified: Vec<String>,
        focused: bool,
        denied: bool,
    }

    impl AttentionSink for Fake {
        fn badge(&mut self, count: usize) {
            self.badges.push(count);
        }

        fn focused(&self) -> bool {
            self.focused
        }

        fn allowed(&self) -> bool {
            !self.denied
        }

        fn notify(&mut self, session: &str) {
            self.notified.push(session.to_owned());
        }
    }

    #[test]
    fn a_session_that_keeps_waiting_is_announced_once() {
        let mut attention = Attention::default();
        let mut sink = Fake::default();

        attention.read(["a"], &mut sink);
        attention.read(["a", "b"], &mut sink);
        attention.read(["b"], &mut sink);
        attention.read(["a", "b"], &mut sink);

        assert_eq!(sink.notified, ["a", "b", "a"]);
        assert_eq!(sink.badges, [1, 2, 1, 2]);
    }

    #[test]
    fn a_focused_window_or_a_refusal_only_moves_the_badge() {
        let mut attention = Attention::default();
        let mut focused = Fake {
            focused: true,
            ..Fake::default()
        };
        let mut denied = Fake {
            denied: true,
            ..Fake::default()
        };

        attention.read(["a"], &mut focused);
        Attention::default().read(["a"], &mut denied);

        assert!(focused.notified.is_empty());
        assert!(denied.notified.is_empty());
        assert_eq!(focused.badges, [1]);
        assert_eq!(denied.badges, [1]);
    }

    #[test]
    fn a_session_seen_while_focused_is_not_announced_later() {
        let mut attention = Attention::default();
        let mut sink = Fake {
            focused: true,
            ..Fake::default()
        };

        attention.read(["a"], &mut sink);
        sink.focused = false;
        attention.read(["a"], &mut sink);

        assert!(sink.notified.is_empty());
        assert_eq!(sink.badges, [1, 1]);
    }
}
