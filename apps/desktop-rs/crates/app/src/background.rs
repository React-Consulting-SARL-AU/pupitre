//! The app without a window (Electron's background mode): the tray holds it while the laptop's agents or a kept
//! forward still need it. Own folder only, like `os.rs`: a test never builds a tray.

use std::time::Duration;

use gpui::{App, AppContext, Entity, Global};
use integration::{BackgroundMode, LastWindow, on_last_window_closed};
use system::{
    BackgroundNeeds, NativeTray, SystemDock, Tray, TrayEntry, TrayForward, TrayLine, tray_entries,
};

use crate::i18n::{Strings, fill, spoken};
use crate::stores::servers::Servers;
use crate::views::forwards::store::Forwards;

/// The tray's clicks are polled: the system tray has no callback into GPUI's loop.
const POLL: Duration = Duration::from_millis(250);
const OPEN: &str = "open";
const QUIT: &str = "quit";

/// Whether the laptop's agents are being served (the MCP socket); written by whoever opens the socket.
#[derive(Default)]
pub struct AgentsListening(pub bool);

impl Global for AgentsListening {}

pub struct Background {
    mode: BackgroundMode<NativeTray, SystemDock>,
}

struct Held(Entity<Background>);

impl Global for Held {}

fn needs(cx: &mut App) -> BackgroundNeeds {
    let kept_forwards = Forwards::get(cx)
        .read(cx)
        .list()
        .iter()
        .filter(|forward| forward.kept)
        .count();

    BackgroundNeeds {
        agents_listening: cx
            .try_global::<AgentsListening>()
            .is_some_and(|held| held.0),
        kept_forwards,
    }
}

fn worded(entry: TrayEntry, strings: &Strings) -> TrayLine {
    let words = &strings.menu;
    let item = |id: &str, label: String, enabled: bool| TrayLine::Item {
        id: id.to_owned(),
        label,
        enabled,
    };

    match entry {
        TrayEntry::Open => item(OPEN, words.tray_open.to_owned(), true),
        TrayEntry::Quit => item(QUIT, words.quit.to_owned(), true),
        TrayEntry::Separator => TrayLine::Separator,
        TrayEntry::AgentsListening => item("agents", words.tray_agents.to_owned(), false),
        TrayEntry::Forward {
            id,
            label,
            port,
            server,
            down,
        } => {
            let port = port.to_string();
            let values = [
                ("label", label.as_str()),
                ("server", server.as_str()),
                ("port", port.as_str()),
            ];
            let said = if down {
                fill(words.tray_forward_down, &values)
            } else {
                fill(words.tray_forward, &values)
            };

            item(&id, said, !down)
        }
    }
}

fn lines(cx: &mut App) -> Vec<TrayLine> {
    let servers = Servers::get(cx).read(cx).list().to_vec();
    let forwards: Vec<TrayForward> = Forwards::get(cx)
        .read(cx)
        .list()
        .into_iter()
        .map(|forward| TrayForward {
            server: servers
                .iter()
                .find(|server| server.id == forward.server_id)
                .map_or_else(|| forward.server_id.clone(), |server| server.name.clone()),
            id: forward.id,
            label: forward.label,
            local_port: forward.local_port,
            reconnecting: forward.reconnecting,
        })
        .collect();
    let agents = needs(cx).agents_listening;
    let strings = spoken().strings();

    tray_entries(agents, &forwards)
        .into_iter()
        .map(|entry| worded(entry, strings))
        .collect()
}

/// The last window closed: the tray keeps the app when something still needs it, otherwise it quits.
pub fn install(reopen: fn(&mut App), cx: &mut App) {
    let background = cx.new(|_| Background {
        mode: BackgroundMode::new(NativeTray::default(), SystemDock),
    });

    cx.set_global(Held(background.clone()));

    cx.on_window_closed(move |cx, _| {
        if !cx.windows().is_empty() {
            return;
        }

        match on_last_window_closed(&needs(cx)) {
            LastWindow::Quit => cx.quit(),
            LastWindow::Background => {
                let shown = lines(cx);

                if let Some(held) = cx.try_global::<Held>().map(|held| held.0.clone()) {
                    held.update(cx, |background, _| {
                        if let Err(error) = background.mode.enter(&shown) {
                            log::error!("the tray did not show: {error}");
                        }
                    });
                }
            }
        }
    })
    .detach();

    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(POLL).await;

            let clicked = cx.update(|cx| {
                background.update(cx, |background, _| {
                    background
                        .mode
                        .active()
                        .then(|| background.mode.tray.clicked())
                        .flatten()
                })
            });

            match clicked.as_deref() {
                None => {}
                Some(QUIT) => cx.update(|cx| cx.quit()),
                Some(OPEN) => cx.update(|cx| {
                    background.update(cx, |background, _| background.mode.leave());
                    reopen(cx);
                    cx.activate(true);
                }),
                Some(forward) => cx.update(|cx| {
                    let port = Forwards::get(cx)
                        .read(cx)
                        .list()
                        .into_iter()
                        .find(|held| held.id == forward)
                        .map(|held| held.local_port);

                    if let Some(port) = port {
                        cx.open_url(&format!("http://localhost:{port}"));
                    }
                }),
            }
        }
    })
    .detach();
}
