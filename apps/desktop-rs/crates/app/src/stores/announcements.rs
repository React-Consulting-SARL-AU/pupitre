use gpui::{App, AppContext, Entity, Global, SharedString};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Urgency {
    Polite,
    Assertive,
}

/// Electron's `useAnnouncements`: what the shell's live region says to assistive readers.
#[derive(Default)]
pub struct Announcements {
    pub polite: SharedString,
    pub assertive: SharedString,
}

struct Held(Entity<Announcements>);

impl Global for Held {}

impl Announcements {
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let announcements = cx.new(|_| Self::default());

        cx.set_global(Held(announcements.clone()));
        announcements
    }
}

pub fn announce(text: impl Into<SharedString>, urgency: Urgency, cx: &mut App) {
    let text = text.into();

    Announcements::get(cx).update(cx, |announcements, cx| {
        match urgency {
            Urgency::Polite => announcements.polite = text,
            Urgency::Assertive => announcements.assertive = text,
        }

        cx.notify();
    });
}
