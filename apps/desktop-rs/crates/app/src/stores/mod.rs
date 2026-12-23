//! The app-wide stores (Electron's Zustand stores that more than one screen reads). A store that serves one
//! screen lives in that screen's folder, `views/<area>/store.rs`, and is registered there.

pub mod account;
pub mod announcements;
pub mod appearance;
pub mod channels;
pub mod gate;
pub mod load;
pub mod machine_history;
pub mod navigation;
pub mod pending;
pub mod restarts;
pub mod servers;
pub mod snapshot;

use data::servers::ServersStore;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::App;

use crate::fleet::Fleet;
use crate::stores::channels::{ChannelChange, Channels};
use crate::stores::navigation::Navigation;
use crate::stores::servers::{Servers, Switched};
use crate::stores::snapshot::Snapshot;

pub struct Boot {
    pub fleet: Fleet,
    pub store: Option<ServersStore>,
    /// What the agent client reports of its channels (`channels::wire`).
    pub channels: UnboundedReceiver<ChannelChange>,
}

/// After `Runtime`, `Memory` and `Appearance` are set: each store reads the ones above it.
pub fn init(boot: Boot, cx: &mut App) {
    Navigation::init(cx);
    Servers::init(boot.fleet, boot.store, cx);
    Channels::init(boot.channels, cx);
    Snapshot::init(cx);
    gate::init(cx);
    restarts::init(cx);

    let servers = Servers::get(cx);

    cx.subscribe(&servers, |_, _: &Switched, cx| {
        Navigation::get(cx).update(cx, |navigation, cx| navigation.reset(cx));
    })
    .detach();
}
