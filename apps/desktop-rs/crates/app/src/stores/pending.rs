use std::collections::HashMap;
use std::future::Future;

use gpui::{Context, SharedString, Task};

/// The gestures a store is waiting on, by key: the button that made one shows it until the answer lands.
#[derive(Default)]
pub struct Pending {
    running: HashMap<SharedString, Task<()>>,
}

impl Pending {
    pub fn is(&self, key: &str) -> bool {
        self.running.contains_key(key)
    }

    pub fn any(&self) -> bool {
        !self.running.is_empty()
    }
}

/// Electron's `usePending`, held by the store rather than the button, so a redraw never loses it.
pub trait Gestures: Sized + 'static {
    fn pending(&mut self) -> &mut Pending;

    /// Runs `work` once per key at a time: a second press while the first is out is ignored.
    fn gesture<T: 'static>(
        &mut self,
        key: impl Into<SharedString>,
        cx: &mut Context<Self>,
        work: impl Future<Output = T> + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) -> bool {
        let key = key.into();

        if self.pending().is(&key) {
            return false;
        }

        let held = key.clone();
        let task = cx.spawn(async move |this, cx| {
            let answer = work.await;

            let _ = this.update(cx, |this, cx| {
                this.pending().running.remove(&held);
                done(this, answer, cx);
                cx.notify();
            });
        });

        self.pending().running.insert(key, task);
        cx.notify();

        true
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext, TestAppContext};

    use super::*;

    #[derive(Default)]
    struct Held {
        pending: Pending,
        answers: Vec<u8>,
    }

    impl Gestures for Held {
        fn pending(&mut self) -> &mut Pending {
            &mut self.pending
        }
    }

    #[gpui::test]
    fn a_gesture_is_pending_until_its_answer_lands(cx: &mut TestAppContext) {
        let held = cx.new(|_| Held::default());
        let (sender, receiver) = futures::channel::oneshot::channel::<u8>();

        held.update(cx, |held, cx| {
            let first = held.gesture(
                "stop",
                cx,
                async move { receiver.await.unwrap_or_default() },
                |held, answer, _| held.answers.push(answer),
            );
            let second = held.gesture("stop", cx, async { 9 }, |held, answer, _| {
                held.answers.push(answer)
            });

            assert!(first);
            assert!(!second);
            assert!(held.pending.is("stop"));
        });

        let _ = sender.send(4);
        cx.run_until_parked();

        held.read_with(cx, |held, _| {
            assert!(!held.pending.any());
            assert_eq!(held.answers, vec![4]);
        });
    }
}
