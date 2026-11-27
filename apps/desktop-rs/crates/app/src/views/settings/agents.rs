use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext, Context, Entity, Global, InteractiveElement, IntoElement,
    ParentElement, Styled, Task, div, prelude::FluentBuilder, px, relative,
};
use local_mcp::{
    APP_MCP_NAME, Client, ClientState, LocalAgentsState, MachineEntry, McpEntry, machine_mcp_name,
    sync_clients,
};
use ui::{
    ActiveTheme, AgentIcon, AgentKind, Inset, Panel, Section, StatusDot, StatusShape, SwitchLine,
    Tone, TypeExt, WaitingLine,
};

use crate::fleet::Server;
use crate::i18n::{Strings, fill, t};
use crate::runtime::{Runtime, Source, mcp};
use crate::stores::servers::Servers;
use crate::views::servers::{ListChanged, ServersArea};
use crate::views::settings::agents_clients::{Clients, RunClients, SystemClients};
use crate::views::settings::ssh::{names, user_ssh_config};
use crate::views::settings::store::SettingsStore;

/// Decision 0022: the laptop's Claude Code, Claude Desktop and Codex declare Pupitre's MCP servers on demand.
pub struct LocalAgents {
    clients: Arc<dyn Clients>,
    /// `None` until read: a switch drawn before the answer would flip on its own.
    pub state: Option<LocalAgentsState>,
    /// The last gesture wins: an earlier sync still out is dropped with its answer.
    syncing: Option<Task<()>>,
    /// A burst of server edits declares once, after the last.
    resync: Option<Task<()>>,
}

const RESYNC_DELAY: Duration = Duration::from_millis(500);

struct Held(Entity<LocalAgents>);

impl Global for Held {}

fn machines(servers: &[Server], user_config: &Path) -> Vec<MachineEntry> {
    let names = names(servers, user_config);

    servers
        .iter()
        .map(|server| MachineEntry {
            server_name: server.name.clone(),
            entry: machine_mcp_name(
                &names
                    .get(&server.id)
                    .cloned()
                    .unwrap_or_else(|| server.ssh_name()),
            ),
        })
        .collect()
}

impl LocalAgents {
    /// The real clients from our own folder only: the demo and the Electron folder never touch them.
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let clients: Arc<dyn Clients> = match &Runtime::get(cx).source {
            Source::Own(folder) => Arc::new(SystemClients::new(Runtime::home(cx), folder.clone())),
            Source::Demo | Source::Electron(_) => Arc::new(RunClients::default()),
        };

        Self::with(clients, cx)
    }

    pub fn with(clients: Arc<dyn Clients>, cx: &mut App) -> Entity<Self> {
        let agents = cx.new(|cx| {
            let mut agents = Self {
                clients,
                state: None,
                syncing: None,
                resync: None,
            };

            agents.sync(None, cx);
            agents
        });

        cx.set_global(Held(agents.clone()));
        agents
    }

    /// The clients are read again each time: the owner may have changed them by hand meanwhile.
    fn sync(&mut self, wanted: Option<Vec<McpEntry>>, cx: &mut Context<Self>) {
        let clients = self.clients.clone();
        let work = cx.background_spawn(async move {
            sync_clients(
                wanted.as_deref(),
                clients.as_ref() as &dyn local_mcp::ClientDeps,
            )
        });

        self.syncing = Some(cx.spawn(async move |agents, cx| {
            let clients = work.await;

            let _ = agents.update(cx, |agents, cx| {
                agents.state = Some(agents.state_of(clients, cx));
                agents.syncing = None;
                cx.notify();
            });
        }));
    }

    fn state_of(&self, clients: Vec<ClientState>, cx: &mut App) -> LocalAgentsState {
        let preferences = SettingsStore::get(cx).read(cx).preferences();

        LocalAgentsState {
            enabled: preferences.local_agents,
            unattended: preferences.local_agents_unattended,
            supported: self.clients.supported(),
            clients,
            machines: machines(Servers::get(cx).read(cx).list(), &user_ssh_config(cx)),
        }
    }

    fn wanted(&self, cx: &App) -> Vec<McpEntry> {
        let servers = Servers::get(cx).read(cx).list().to_vec();
        let names = names(&servers, &user_ssh_config(cx));

        self.clients.entries(&servers, &names)
    }

    fn enabled(cx: &mut App) -> bool {
        SettingsStore::get(cx).read(cx).preferences().local_agents
    }

    /// The socket the clients' `pupitre` entry names; none where this run declares no entry for real.
    fn serve(&self, cx: &mut App) {
        if let Some(path) = self.clients.socket_path() {
            mcp::listen(path, cx);
        }
    }

    pub fn set(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if enabled && !self.clients.supported() {
            return self.sync(None, cx);
        }

        SettingsStore::get(cx).update(cx, |store, cx| {
            store.set_preferences(|preferences| preferences.local_agents = enabled, cx);
        });

        let wanted = if enabled {
            self.serve(cx);
            self.wanted(cx)
        } else {
            mcp::close(cx);
            Vec::new()
        };

        self.sync(Some(wanted), cx);
    }

    /// At start: a switch left on listens again and declares the servers as they are now, then follows the
    /// server list, whose names the entries carry.
    pub fn resume(cx: &mut App) {
        let agents = Self::get(cx);
        let area = ServersArea::get(cx);

        if Self::enabled(cx) && agents.read(cx).clients.supported() {
            agents.update(cx, |agents, cx| {
                agents.serve(cx);

                let wanted = agents.wanted(cx);

                agents.sync(Some(wanted), cx);
            });
        }

        cx.subscribe(&area, move |_, _: &ListChanged, cx| {
            agents.update(cx, |agents, cx| {
                agents.resync = Some(cx.spawn(async move |agents, cx| {
                    cx.background_executor().timer(RESYNC_DELAY).await;

                    let _ = agents.update(cx, |agents, cx| {
                        if Self::enabled(cx) {
                            let wanted = agents.wanted(cx);

                            agents.sync(Some(wanted), cx);
                        }
                    });
                }));
            });
        })
        .detach();
    }

    pub fn set_unattended(&mut self, unattended: bool, cx: &mut Context<Self>) {
        SettingsStore::get(cx).update(cx, |store, cx| {
            store.set_preferences(
                |preferences| preferences.local_agents_unattended = unattended,
                cx,
            );
        });

        if let Some(state) = self.state.as_mut() {
            state.unattended = unattended;
        }

        cx.notify();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientLook {
    Absent,
    Problem,
    Connected,
    Left,
    Off,
}

pub fn look_of(client: &ClientState, enabled: bool) -> ClientLook {
    if !client.found {
        ClientLook::Absent
    } else if client.problem.is_some() {
        ClientLook::Problem
    } else if client.declared.is_empty() {
        ClientLook::Off
    } else if enabled {
        ClientLook::Connected
    } else {
        ClientLook::Left
    }
}

fn client_row(client: &ClientState, enabled: bool, strings: &Strings, cx: &App) -> AnyElement {
    let words = &strings.settings;
    let colors = cx.theme().colors;
    let look = look_of(client, enabled);
    let (shape, tone, label) = match look {
        ClientLook::Absent => (
            StatusShape::Struck,
            Tone::Neutral,
            words.agents_state_absent,
        ),
        ClientLook::Connected => (StatusShape::Filled, Tone::Ok, words.agents_state_connected),
        ClientLook::Left => (StatusShape::Ringed, Tone::Warn, words.agents_state_left),
        ClientLook::Off => (StatusShape::Empty, Tone::Neutral, words.agents_state_off),
        ClientLook::Problem => (StatusShape::Filled, Tone::Danger, words.agents_state_off),
    };
    let (name, kind, effect) = match client.id {
        Client::ClaudeCode => (
            words.agents_client_claude_code,
            AgentKind::Claude,
            words.agents_effect_session,
        ),
        Client::ClaudeDesktop => (
            words.agents_client_claude_desktop,
            AgentKind::Claude,
            words.agents_effect_relaunch,
        ),
        Client::Codex => (
            words.agents_client_codex,
            AgentKind::Codex,
            words.agents_effect_session,
        ),
    };
    let said = client.problem.clone().unwrap_or_else(|| label.to_owned());
    let id = format!("{:?}", client.id);

    div()
        .debug_selector(move || format!("agent-client-{id}"))
        .flex()
        .items_start()
        .gap_3()
        .px_5()
        .py(px(14.))
        .child(
            div()
                .mt(px(2.))
                .flex_none()
                .child(AgentIcon::new(kind, colors.ink_2).size(16.)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().text_control().text_color(colors.ink).child(name))
                .child(
                    div()
                        .mt(px(2.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_small()
                        .text_color(colors.ink_2)
                        .child(StatusDot::new(shape, tone).size(9.))
                        .child(div().min_w_0().child(said)),
                )
                .when(!client.declared.is_empty(), |column| {
                    column.child(
                        div()
                            .mt_1()
                            .font_data()
                            .text_small()
                            .text_color(colors.ink_3)
                            .child(client.declared.join(", ")),
                    )
                })
                .when(look == ClientLook::Connected, |column| {
                    column.child(
                        div()
                            .mt_1()
                            .text_small()
                            .text_color(colors.ink_3)
                            .child(effect),
                    )
                }),
        )
        .into_any_element()
}

fn entry_row(name: String, description: String, cx: &App) -> AnyElement {
    let colors = cx.theme().colors;
    let selector = name.clone();

    div()
        .debug_selector(move || format!("agent-entry-{selector}"))
        .px_5()
        .py(px(14.))
        .child(
            div()
                .font_data()
                .text_control()
                .text_color(colors.ink)
                .child(name),
        )
        .child(
            div()
                .mt(px(2.))
                .text_small()
                .line_height(relative(1.625))
                .text_color(colors.ink_3)
                .child(description),
        )
        .into_any_element()
}

/// Electron's `SettingsAgents`.
pub fn agents(cx: &mut App) -> AnyElement {
    let agents = LocalAgents::get(cx);
    let strings = t(cx);
    let words = &strings.settings;
    let Some(state) = agents.read(cx).state.clone() else {
        return Section::new(words.section_agents)
            .child(WaitingLine::new(
                "settings-agents-reading",
                words.agents_reading,
            ))
            .into_any_element();
    };
    let enabled = state.enabled;
    let switches = {
        let (on, unattended) = (agents.clone(), agents.clone());

        Panel::new()
            .inset(Inset::Lg)
            .flex()
            .flex_col()
            .gap_6()
            .child(
                SwitchLine::new("settings-agents", words.agents_label, enabled)
                    .detail(if state.supported {
                        words.agents_detail
                    } else {
                        words.agents_unsupported
                    })
                    .disabled(!state.supported)
                    .on_change(move |next, _, cx| {
                        on.update(cx, |agents, cx| agents.set(next, cx));
                    }),
            )
            .child(
                SwitchLine::new(
                    "settings-agents-unattended",
                    words.agents_unattended,
                    state.unattended,
                )
                .detail(words.agents_unattended_detail)
                .disabled(!enabled)
                .on_change(move |next, _, cx| {
                    unattended.update(cx, |agents, cx| agents.set_unattended(next, cx));
                }),
            )
    };
    let clients = Panel::new().list().children(
        state
            .clients
            .iter()
            .map(|client| client_row(client, enabled, strings, cx)),
    );
    let entries = enabled.then(|| {
        let app = entry_row(
            APP_MCP_NAME.to_owned(),
            words.agents_entry_app.to_owned(),
            cx,
        );
        let machines = state.machines.iter().map(|machine| {
            entry_row(
                machine.entry.clone(),
                fill(
                    words.agents_entry_machine,
                    &[("server", &machine.server_name)],
                ),
                cx,
            )
        });

        Section::new(words.agents_entries).child(Panel::new().list().child(app).children(machines))
    });

    div()
        .flex()
        .flex_col()
        .gap_8()
        .child(Section::new(words.section_agents).child(switches))
        .child(Section::new(words.agents_clients).child(clients))
        .children(entries)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::i18n::Locale;
    use crate::testing;

    #[gpui::test]
    fn turning_on_declares_the_entries_and_turning_off_takes_them_out(cx: &mut TestAppContext) {
        let agents = cx.update(|cx| {
            testing::app(Locale::En, cx);
            LocalAgents::with(Arc::new(RunClients::default()), cx)
        });

        testing::settle(&cx.executor());

        agents.read_with(cx, |agents, _| {
            let state = agents.state.as_ref().unwrap_or_else(|| panic!("unread"));

            assert!(!state.enabled);
            assert!(
                state
                    .clients
                    .iter()
                    .all(|client| client.declared.is_empty())
            );
        });

        agents.update(cx, |agents, cx| agents.set(true, cx));
        testing::settle(&cx.executor());

        agents.read_with(cx, |agents, _| {
            let state = agents.state.as_ref().unwrap_or_else(|| panic!("unread"));
            let declared = &state.clients[0].declared;

            assert!(state.enabled);
            assert!(declared.contains(&APP_MCP_NAME.to_owned()));
            assert_eq!(declared.len(), 1 + state.machines.len());
            assert!(
                state
                    .clients
                    .iter()
                    .all(|client| look_of(client, true) == ClientLook::Connected)
            );
        });

        agents.update(cx, |agents, cx| {
            agents.set_unattended(true, cx);
            agents.set(false, cx);
        });
        testing::settle(&cx.executor());

        agents.read_with(cx, |agents, _| {
            let state = agents.state.as_ref().unwrap_or_else(|| panic!("unread"));

            assert!(!state.enabled);
            assert!(state.unattended);
            assert!(
                state
                    .clients
                    .iter()
                    .all(|client| client.declared.is_empty())
            );
        });
    }

    #[test]
    fn a_client_left_with_entries_while_off_reads_as_left_behind() {
        let client = ClientState {
            id: Client::Codex,
            found: true,
            declared: vec!["pupitre".to_owned()],
            problem: None,
        };

        assert_eq!(look_of(&client, false), ClientLook::Left);
        assert_eq!(
            look_of(
                &ClientState {
                    found: false,
                    ..client.clone()
                },
                true
            ),
            ClientLook::Absent
        );
    }
}
