use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext, Context, Entity, Global, InteractiveElement, IntoElement,
    ParentElement, Styled, Task, div, prelude::FluentBuilder, relative,
};
use local_mcp::{
    APP_MCP_NAME, Client, ClientState, LocalAgentsState, MachineEntry, McpEntry, held_entries,
    machine_mcp_name, sync_client, sync_clients,
};
use ui::scale::u;
use ui::{
    ActiveTheme, AgentIcon, AgentKind, Button, ButtonSize, ButtonVariant, IconName, Inset, Label,
    Panel, Section, StatusDot, StatusShape, SwitchLine, Tone, TypeExt, WaitingLine,
};

use crate::fleet::Server;
use crate::i18n::{Strings, fill, t};
use crate::runtime::{Runtime, Source, mcp};
use crate::stores::account::AccountArea;
use crate::stores::servers::Servers;
use crate::views::servers::{ListChanged, ServersArea};
use crate::views::settings::agents_backup::{
    ClientChange, HeldEntries, backup_path, keep_backup, preview, read_backup,
};
use crate::views::settings::agents_clients::{
    Clients, RunClients, SOCKET_PATH_LIMIT, SystemClients, Unsupported,
};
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
    /// The own folder of a trial identity, whose switch asks before writing and keeps what it replaces.
    trial: Option<PathBuf>,
    /// What the switch would change, shown until the reader applies or cancels it.
    pub asking: Option<Asking>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Asking {
    held: HeldEntries,
    pub changes: Vec<ClientChange>,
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
        let trial = Runtime::is_trial(cx)
            .then(|| Runtime::own_folder(cx))
            .flatten();
        let agents = cx.new(|cx| {
            let mut agents = Self {
                clients,
                state: None,
                syncing: None,
                resync: None,
                trial,
                asking: None,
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

    /// The socket the clients' `pupitre` entry names; none where this run declares no entry for real, and never
    /// behind the account gate: the switch is reachable there, the machines' tools are not.
    fn serve(&self, cx: &mut App) {
        if !AccountArea::open(cx) {
            return;
        }

        if let Some(path) = self.clients.socket_path() {
            mcp::listen(path, cx);
        }
    }

    /// The switch: a trial identity first shows what turning it on would change, and writes only once applied.
    pub fn switch(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if enabled && self.trial.is_some() && self.clients.supported() {
            return self.ask(cx);
        }

        self.set(enabled, cx);
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        let wanted = self.wanted(cx);
        let clients = self.clients.clone();
        let work = cx.background_spawn(async move {
            let deps = clients.as_ref() as &dyn local_mcp::ClientDeps;
            let held = held_entries(deps);
            let changes = preview(&held, &wanted, clients.as_ref());

            Asking { held, changes }
        });

        self.syncing = Some(cx.spawn(async move |agents, cx| {
            let asking = work.await;

            let _ = agents.update(cx, |agents, cx| {
                agents.asking = Some(asking);
                agents.syncing = None;
                cx.notify();
            });
        }));
    }

    /// The entries held now are kept in the trial folder before anything is written.
    pub fn apply(&mut self, cx: &mut Context<Self>) {
        let Some(asking) = self.asking.take() else {
            return;
        };

        if let Some(own) = &self.trial
            && let Err(error) = keep_backup(
                own,
                &asking.held,
                self.clients
                    .claude_desktop_config()
                    .as_deref()
                    .map(Path::new),
            )
        {
            log::warn!("the MCP entries were not kept, nothing is written: {error}");
            self.asking = Some(asking);
            cx.notify();
            return;
        }

        self.set(true, cx);
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.asking = None;
        cx.notify();
    }

    /// Whether the entries held before the trial's first write can be put back.
    pub fn restorable(&self) -> bool {
        self.trial
            .as_deref()
            .is_some_and(|own| backup_path(own).exists())
    }

    /// Each client gets back exactly the `pupitre*` entries it held before; the record goes once they are.
    pub fn restore(&mut self, cx: &mut Context<Self>) {
        let Some(own) = self.trial.clone() else {
            return;
        };
        let Some(before) = read_backup(&own) else {
            return;
        };
        let clients = self.clients.clone();
        let work = cx.background_spawn(async move {
            let deps = clients.as_ref() as &dyn local_mcp::ClientDeps;
            let restored = before
                .iter()
                .map(|(client, entries)| sync_client(*client, entries, deps))
                .all(|state| state.problem.is_none());

            (restored, sync_clients(None, deps))
        });

        self.syncing = Some(cx.spawn(async move |agents, cx| {
            let (restored, clients) = work.await;

            if restored && let Err(error) = std::fs::remove_file(backup_path(&own)) {
                log::warn!("the kept MCP entries stay on disk: {error}");
            }

            let _ = agents.update(cx, |agents, cx| {
                agents.state = Some(agents.state_of(clients, cx));
                agents.syncing = None;
                cx.notify();
            });
        }));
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
    /// The socket serves the machines' tools only past the account gate: it opens with the gate and closes with it.
    fn follow_gate(agents: &Entity<Self>, cx: &mut App) {
        if !AccountArea::open(cx) {
            mcp::close(cx);
            return;
        }

        let listening = cx
            .try_global::<crate::background::AgentsListening>()
            .is_some_and(|held| held.0);

        if listening || !Self::enabled(cx) || !agents.read(cx).clients.supported() {
            return;
        }

        agents.update(cx, |agents, cx| {
            agents.serve(cx);

            // A trial identity writes the shared entries only on the reader's gesture, never at start.
            if agents.trial.is_none() {
                let wanted = agents.wanted(cx);

                agents.sync(Some(wanted), cx);
            }
        });
    }

    pub fn resume(cx: &mut App) {
        let agents = Self::get(cx);
        let area = ServersArea::get(cx);
        let account = AccountArea::get(cx);

        Self::follow_gate(&agents, cx);
        cx.observe(&account, {
            let agents = agents.clone();

            move |_, cx| Self::follow_gate(&agents, cx)
        })
        .detach();

        cx.subscribe(&area, move |_, _: &ListChanged, cx| {
            if agents.read(cx).trial.is_some() {
                return;
            }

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
        .py(u(14.))
        .child(
            div()
                .mt(u(2.))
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
                        .mt(u(2.))
                        .flex()
                        .items_center()
                        .gap(u(6.))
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
        .py(u(14.))
        .child(
            div()
                .font_data()
                .text_control()
                .text_color(colors.ink)
                .child(name),
        )
        .child(
            div()
                .mt(u(2.))
                .text_small()
                .line_height(relative(1.625))
                .text_color(colors.ink_3)
                .child(description),
        )
        .into_any_element()
}

fn client_name(client: Client, strings: &Strings) -> &'static str {
    let words = &strings.settings;

    match client {
        Client::ClaudeCode => words.agents_client_claude_code,
        Client::ClaudeDesktop => words.agents_client_claude_desktop,
        Client::Codex => words.agents_client_codex,
    }
}

/// A trial identity's switch, before it writes: each file, the entries it replaces, adds and removes.
fn asking_panel(asking: &Asking, agents: &Entity<LocalAgents>, cx: &App) -> AnyElement {
    let strings = t(cx);
    let words = &strings.settings;
    let colors = cx.theme().colors;
    let (applier, canceller) = (agents.clone(), agents.clone());
    let kept = agents
        .read(cx)
        .trial
        .as_deref()
        .map(|own| backup_path(own).display().to_string())
        .unwrap_or_default();

    let changes = asking.changes.iter().map(|change| {
        let lines = [
            (words.agents_preview_replace, &change.replaced),
            (words.agents_preview_add, &change.added),
            (words.agents_preview_remove, &change.removed),
        ]
        .into_iter()
        .filter(|(_, names)| !names.is_empty())
        .map(|(said, names)| fill(said, &[("names", &names.join(", "))]));

        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_control()
                    .text_color(colors.ink)
                    .child(client_name(change.client, strings)),
            )
            .child(
                div()
                    .font_data()
                    .text_small()
                    .text_color(colors.ink_3)
                    .child(change.file.clone()),
            )
            .children(lines.map(|line| div().text_small().text_color(colors.ink_2).child(line)))
    });

    div()
        .debug_selector(|| "agents-asking".into())
        .flex()
        .flex_col()
        .gap_4()
        .border_t_1()
        .border_color(colors.line)
        .pt_4()
        .child(Label::new(words.agents_preview_title))
        .children(changes)
        .children(asking.changes.is_empty().then(|| {
            div()
                .text_small()
                .text_color(colors.ink_3)
                .child(words.agents_preview_none)
        }))
        .child(
            div()
                .text_small()
                .text_color(colors.ink_3)
                .child(fill(words.agents_preview_kept, &[("file", &kept)])),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(
                    Button::new("settings-agents-apply", words.agents_apply)
                        .variant(ButtonVariant::Inverse)
                        .size(ButtonSize::Sm)
                        .on_click(move |_, _, cx| {
                            applier.update(cx, |agents, cx| agents.apply(cx))
                        }),
                )
                .child(
                    Button::new("settings-agents-cancel", strings.common.cancel)
                        .variant(ButtonVariant::Discreet)
                        .size(ButtonSize::Sm)
                        .on_click(move |_, _, cx| {
                            canceller.update(cx, |agents, cx| agents.cancel(cx));
                        }),
                ),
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
    let detail = match agents.read(cx).clients.unsupported() {
        None => words.agents_detail.to_owned(),
        Some(Unsupported::Netcat) => words.agents_unsupported.to_owned(),
        Some(Unsupported::System) => words.agents_unsupported_system.to_owned(),
        Some(Unsupported::SocketPath(path)) => fill(
            words.agents_unsupported_socket,
            &[("path", &path), ("limit", &SOCKET_PATH_LIMIT.to_string())],
        ),
    };
    let switches = {
        let (on, unattended) = (agents.clone(), agents.clone());

        Panel::new()
            .inset(Inset::Lg)
            .flex()
            .flex_col()
            .gap_6()
            .child(
                SwitchLine::new("settings-agents", words.agents_label, enabled)
                    .detail(detail)
                    .disabled(!state.supported)
                    .on_change(move |next, _, cx| {
                        on.update(cx, |agents, cx| agents.switch(next, cx));
                    }),
            )
            .children(
                agents
                    .read(cx)
                    .asking
                    .clone()
                    .map(|asking| asking_panel(&asking, &agents, cx)),
            )
            .children((!enabled && agents.read(cx).restorable()).then(|| {
                let restorer = agents.clone();

                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .child(
                        Button::new("settings-agents-restore", words.agents_restore)
                            .icon(IconName::RotateCcw)
                            .size(ButtonSize::Sm)
                            .on_click(move |_, _, cx| {
                                restorer.update(cx, |agents, cx| agents.restore(cx));
                            }),
                    )
                    .child(
                        div()
                            .text_small()
                            .text_color(cx.theme().colors.ink_3)
                            .child(words.agents_restore_detail),
                    )
            }))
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
    fn behind_the_gate_the_socket_does_not_serve(cx: &mut TestAppContext) {
        let agents = cx.update(|cx| {
            testing::app(Locale::En, cx);
            LocalAgents::with(Arc::new(RunClients::default()), cx)
        });

        testing::settle(&cx.executor());
        cx.update(|cx| {
            AccountArea::get(cx).update(cx, |area, cx| area.hold_gate(false, cx));
        });
        agents.update(cx, |agents, cx| agents.serve(cx));

        assert!(!cx.update(|cx| {
            cx.try_global::<crate::background::AgentsListening>()
                .is_some_and(|held| held.0)
        }));
    }

    #[cfg(unix)]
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

    #[cfg(unix)]
    #[gpui::test]
    fn a_trial_asks_before_writing_keeps_what_it_replaces_and_puts_it_back(
        cx: &mut TestAppContext,
    ) {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let clients = Arc::new(RunClients::default());
        let electron = McpEntry {
            name: APP_MCP_NAME.to_owned(),
            command: "/usr/bin/nc".to_owned(),
            args: vec!["-U".to_owned(), "/electron/mcp.sock".to_owned()],
        };

        sync_clients(
            Some(std::slice::from_ref(&electron)),
            clients.as_ref() as &dyn local_mcp::ClientDeps,
        );

        let agents = cx.update(|cx| {
            testing::app(Locale::En, cx);
            LocalAgents::with(clients.clone(), cx)
        });

        agents.update(cx, |agents, _| {
            agents.trial = Some(folder.path().to_path_buf())
        });
        testing::settle(&cx.executor());
        agents.update(cx, |agents, cx| agents.switch(true, cx));
        testing::settle(&cx.executor());

        agents.read_with(cx, |agents, _| {
            let asking = agents
                .asking
                .as_ref()
                .unwrap_or_else(|| panic!("no preview"));
            let state = agents.state.as_ref().unwrap_or_else(|| panic!("unread"));

            assert!(!state.enabled, "nothing is written before Apply");
            assert!(
                asking
                    .changes
                    .iter()
                    .any(|change| change.replaced == vec![APP_MCP_NAME.to_owned()])
            );
        });

        agents.update(cx, |agents, cx| agents.apply(cx));
        testing::settle(&cx.executor());

        assert!(backup_path(folder.path()).exists());
        agents.read_with(cx, |agents, _| {
            assert!(agents.state.as_ref().is_some_and(|state| state.enabled));
        });

        agents.update(cx, |agents, cx| agents.switch(false, cx));
        testing::settle(&cx.executor());
        assert!(agents.read_with(cx, |agents, _| agents.restorable()));

        agents.update(cx, |agents, cx| agents.restore(cx));
        testing::settle(&cx.executor());

        assert!(!backup_path(folder.path()).exists());

        let held = held_entries(clients.as_ref() as &dyn local_mcp::ClientDeps);

        assert!(
            held.iter()
                .filter_map(|(_, entries)| entries.as_ref())
                .all(|entries| entries == std::slice::from_ref(&electron))
        );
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
