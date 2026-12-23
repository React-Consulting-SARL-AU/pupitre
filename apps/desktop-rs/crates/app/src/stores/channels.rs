use std::collections::HashMap;
use std::sync::Arc;

use agent_client::{ChannelState, Purpose};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use gpui::{App, AppContext, Context, Entity, EventEmitter, Global};

use crate::i18n::{fill, t};
use crate::runtime::Runtime;
use crate::stores::announcements::{Urgency, announce};
use crate::stores::restarts::Restarts;

/// One channel to one server, as the client reported it from its own thread.
pub type ChannelChange = (String, Purpose, ChannelState);

/// A channel came back after it was lost: a screen that waited on it reads again by itself.
pub struct Reconnected {
    pub server: String,
}

/// Electron's `useChannel`: whether each channel of each server is open, and its lost → open transitions.
pub struct Channels {
    states: HashMap<(String, Purpose), ChannelState>,
}

impl EventEmitter<Reconnected> for Channels {}

struct Held(Entity<Channels>);

impl Global for Held {}

pub type OnChannel = Arc<dyn Fn(&str, Purpose, ChannelState) + Send + Sync>;

/// The hook `ClientOptions::on_channel` takes, and the queue the store reads it from.
pub fn wire() -> (OnChannel, UnboundedReceiver<ChannelChange>) {
    let (sender, receiver) = unbounded();
    let hook = move |server: &str, purpose: Purpose, state: ChannelState| {
        let _ = sender.unbounded_send((server.to_owned(), purpose, state));
    };

    (Arc::new(hook), receiver)
}

impl Channels {
    pub fn init(mut changes: UnboundedReceiver<ChannelChange>, cx: &mut App) {
        let channels = cx.new(|cx| {
            cx.spawn(async move |this, cx| {
                while let Some((server, purpose, state)) = changes.next().await {
                    if this
                        .update(cx, |channels: &mut Self, cx| {
                            channels.note(&server, purpose, state, cx);
                        })
                        .is_err()
                    {
                        return;
                    }
                }
            })
            .detach();

            Self {
                states: HashMap::new(),
            }
        });

        cx.set_global(Held(channels));
    }

    pub fn get(cx: &App) -> Entity<Self> {
        cx.global::<Held>().0.clone()
    }

    /// A server none of whose channels is lost reads open; one never opened reads open too. The sessions of the
    /// files come and go with their gestures: a cut one says nothing of the server.
    pub fn state_of(&self, server: &str) -> ChannelState {
        let lost = self.states.iter().any(|((held, purpose), state)| {
            held == server
                && *state == ChannelState::Lost
                && !matches!(purpose, Purpose::Files(_) | Purpose::Removal(_))
        });

        if lost {
            ChannelState::Lost
        } else {
            ChannelState::Open
        }
    }

    /// A server back from the restart we asked for: a screen that waited on it reads again.
    pub fn back(&mut self, server: &str, cx: &mut Context<Self>) {
        cx.emit(Reconnected {
            server: server.to_owned(),
        });
    }

    pub fn note(
        &mut self,
        server: &str,
        purpose: Purpose,
        state: ChannelState,
        cx: &mut Context<Self>,
    ) {
        if Restarts::silences(server, cx) {
            self.states
                .insert((server.to_owned(), purpose), ChannelState::Open);
            return;
        }

        let was = self.state_of(server);
        let before = self.states.insert((server.to_owned(), purpose), state);
        let now = self.state_of(server);

        if before == Some(ChannelState::Lost) && state == ChannelState::Open {
            cx.emit(Reconnected {
                server: server.to_owned(),
            });
        }

        if before.is_some() && was != now {
            said_aloud(server, now, cx);
        }

        cx.notify();
    }
}

/// The server as the reader named it, and whether its connection went or came back.
fn said_aloud(server: &str, state: ChannelState, cx: &mut App) {
    let words = &t(cx).onboarding;
    let name = Runtime::server(cx, server).map_or_else(|| server.to_owned(), |held| held.name);
    let (said, urgency) = if state == ChannelState::Lost {
        (words.channel_lost, Urgency::Assertive)
    } else {
        (words.channel_back, Urgency::Polite)
    };

    announce(fill(said, &[("name", &name)]), urgency, cx);
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::TestAppContext;

    use super::*;
    use crate::i18n::Locale;
    use crate::stores::announcements::Announcements;
    use crate::testing;

    #[gpui::test]
    fn a_channel_back_after_a_loss_is_announced_once(cx: &mut TestAppContext) {
        let (_, receiver) = wire();
        let channels = cx.update(|cx| {
            testing::app(Locale::En, cx);
            Channels::init(receiver, cx);
            Channels::get(cx)
        });
        let heard = Rc::new(RefCell::new(Vec::new()));
        let held = heard.clone();

        cx.update(|cx| {
            cx.subscribe(&channels, move |_, event: &Reconnected, _| {
                held.borrow_mut().push(event.server.clone());
            })
            .detach();
        });

        channels.update(cx, |channels, cx| {
            channels.note("atelier", Purpose::Work, ChannelState::Open, cx);
            channels.note("atelier", Purpose::Work, ChannelState::Lost, cx);

            assert_eq!(channels.state_of("atelier"), ChannelState::Lost);

            channels.note("atelier", Purpose::Work, ChannelState::Open, cx);
            channels.note("atelier", Purpose::Work, ChannelState::Open, cx);
        });

        assert_eq!(*heard.borrow(), vec!["atelier".to_owned()]);

        cx.update(|cx| {
            let said = Announcements::get(cx);
            let said = said.read(cx);

            assert_eq!(said.assertive.as_ref(), "Connection to atelier lost.");
            assert_eq!(said.polite.as_ref(), "Connection to atelier is back.");
        });
    }
}
