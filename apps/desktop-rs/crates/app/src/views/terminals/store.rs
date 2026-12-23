use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use agent_client::{AgentClient, CallError};
use contract::Project;
use contract::schema::{AgentOpenParamsKind, AgentOpenResult, CompletionsResult};
use gpui::{
    App, AppContext, ClipboardItem, Context, Entity, FocusHandle, Focusable, Global, Pixels,
    ScrollHandle, Subscription, Task, Window,
};
use gpui_base::input::{InputAccessibility, InputEvent, InputState};
use serde_json::{Value, json};
use terminal::completion::{self, Words};
use terminal::fake::FakeLauncher;
use terminal::links::loopback_redirect;
use terminal::run::{
    Refused, TabKind, TerminalCommand, TerminalDeps, TerminalRequest, completions, open_agent,
    terminal_command, work_root,
};
use terminal::search::Direction;
use terminal::session::{SshTmuxLauncher, TmuxLauncher};
use terminal::settings::{FontFamily, TerminalSettings};
use terminal::shortcuts::Shortcut;
use terminal::tab::{Status, TabEvent, TabSpec, TerminalTab};
use terminal::view::TerminalView;
use terminal::{AgentState, ConsoleKind};

use crate::i18n::{Strings, fill, t};
use crate::memory::{recall, remember};
use crate::order::{moved, neighbour};
use crate::runtime::{Runtime, Source};
use crate::stores::navigation::{Navigation, View};
use crate::stores::servers::{Servers, Switched};
use crate::stores::snapshot::Snapshot;
use crate::views::forwards::store::{Forwards, Opening};
use crate::views::scaffold::said;
use crate::views::settings::{SettingsStore, TerminalChoices};
use crate::views::terminals::console::Consoles;

const TERMINALS_KEY: &str = "terminals";
const TABS_KEY: &str = "terminalTabs";
const FRONT_KEY: &str = "terminal";
/// The terminals left on the servers not on screen, by server.
const AWAY_KEY: &str = "terminalsAway";
const SERVER_GROUP: &str = "@server";
/// "working" turns "idle" through time alone, so states are read again on a timer and shown when they move.
const STATES_EVERY: Duration = Duration::from_millis(600);
const COPIED_FOR: Duration = Duration::from_millis(1600);
const TITLE_MAX: usize = 40;
const OPENABLE: &str = "https://";
const LOGIN_LABEL: &str = "login";
const LISTEN_TIMEOUT: Duration = Duration::from_millis(8000);
const LISTEN_RETRY: Duration = Duration::from_millis(150);
const LISTEN_ATTEMPT: Duration = Duration::from_millis(300);

fn listens(port: u16) -> bool {
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));

    std::net::TcpStream::connect_timeout(&address, LISTEN_ATTEMPT).is_ok()
}

/// A tab as the sidebar and the tab strip know it; the session is what reattaches it after a relaunch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalInfo {
    pub id: String,
    pub kind: TabKind,
    pub title: String,
    /// The title the app gave, held once the reader gave another: an emptied name returns to it.
    pub automatic: Option<String>,
    pub project: Option<String>,
    pub dir: Option<String>,
    pub session: Option<String>,
    /// Left by the last run and attached only when revisited, so a relaunch opens no session nobody asked for.
    pub dormant: bool,
}

/// Where a terminal's name is being written: the same field is never drawn twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenamedIn {
    Sidebar,
    Tabs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Shell,
    Agent,
}

pub fn row_of(kind: TabKind) -> Row {
    match kind {
        TabKind::Shell => Row::Shell,
        TabKind::Agent(_) => Row::Agent,
    }
}

pub fn group_key(project: Option<&str>, row: Row) -> String {
    let base = project.unwrap_or(SERVER_GROUP);

    match row {
        Row::Shell => base.to_owned(),
        Row::Agent => format!("{base}:agents"),
    }
}

fn group_key_of(terminal: &TerminalInfo) -> String {
    group_key(terminal.project.as_deref(), row_of(terminal.kind))
}

pub fn kind_word(strings: &Strings, kind: TabKind) -> &'static str {
    let words = &strings.terminals;

    match kind {
        TabKind::Shell => words.kind_shell,
        TabKind::Agent(agent) => match agent {
            AgentOpenParamsKind::Claude => words.kind_claude,
            AgentOpenParamsKind::Codex => words.kind_codex,
            AgentOpenParamsKind::Cursor => words.kind_cursor,
            AgentOpenParamsKind::Gemini => words.kind_gemini,
            AgentOpenParamsKind::Copilot => words.kind_copilot,
            AgentOpenParamsKind::Opencode => words.kind_opencode,
            AgentOpenParamsKind::Hermes => words.kind_hermes,
        },
    }
}

fn title_of(strings: &Strings, kind: TabKind, rank: usize) -> String {
    let title = kind_word(strings, kind);

    if rank > 1 {
        fill(
            strings.terminals.kind_numbered,
            &[("rank", &rank.to_string()), ("title", title)],
        )
    } else {
        title.to_owned()
    }
}

fn text(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// Unreadable entries are dropped, never repaired: a bad line on disk costs a tab, never the launch.
fn restored(entry: &Value) -> Option<TerminalInfo> {
    Some(TerminalInfo {
        id: text(entry.get("id"))?,
        kind: TabKind::parse(entry.get("kind")?.as_str()?)?,
        title: text(entry.get("title"))?,
        automatic: text(entry.get("automatic")),
        project: text(entry.get("project")),
        dir: text(entry.get("dir")),
        session: text(entry.get("session")),
        dormant: true,
    })
}

fn remembered(terminal: &TerminalInfo) -> Value {
    json!({
        "id": terminal.id,
        "kind": terminal.kind.as_str(),
        "title": terminal.title,
        "automatic": terminal.automatic,
        "project": terminal.project,
        "dir": terminal.dir,
        "session": terminal.session,
    })
}

/// The tabs of one server and the one in front of each group, as `memory.json` holds them.
#[derive(Default)]
struct Kept {
    list: Vec<TerminalInfo>,
    active_tabs: BTreeMap<String, String>,
    active_terminal: Option<String>,
}

impl Kept {
    fn read(list: Option<&Value>, fronts: Option<&Value>, front: Option<&Value>) -> Self {
        let list: Vec<TerminalInfo> = list
            .and_then(Value::as_array)
            .map(|entries| entries.iter().filter_map(restored).collect())
            .unwrap_or_default();
        let groups: HashMap<&str, String> = list
            .iter()
            .map(|terminal| (terminal.id.as_str(), group_key_of(terminal)))
            .collect();
        let active_tabs = fronts
            .and_then(Value::as_object)
            .map(|fronts| {
                fronts
                    .iter()
                    .filter_map(|(key, id)| {
                        let id = id.as_str()?;

                        (groups.get(id) == Some(key)).then(|| (key.clone(), id.to_owned()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let active_terminal = text(front).filter(|front| groups.contains_key(front.as_str()));

        Self {
            list,
            active_tabs,
            active_terminal,
        }
    }
}

/// Another app version may have written the disk, so anything invalid falls back to the default.
fn settings_of(raw: Option<Value>) -> TerminalSettings {
    let defaults = TerminalSettings::default();
    let raw = raw.unwrap_or(Value::Null);
    let font_size = raw
        .get("fontSize")
        .and_then(Value::as_u64)
        .filter(|size| (9..=24).contains(size))
        .map_or(defaults.font_size, |size| size as f32);
    let scrollback = raw
        .get("scrollback")
        .and_then(Value::as_u64)
        .filter(|lines| (1000..=100_000).contains(lines))
        .map_or(defaults.scrollback, |lines| lines as usize);
    let cursor_blink = raw
        .get("cursorBlink")
        .and_then(Value::as_bool)
        .unwrap_or(defaults.cursor_blink);
    let font_family = raw
        .get("fontFamily")
        .and_then(Value::as_str)
        .and_then(FontFamily::parse)
        .unwrap_or(defaults.font_family);

    TerminalSettings {
        font_size,
        font_family,
        scrollback,
        cursor_blink,
    }
}

/// What `run` needs of the app, read once when a tab opens.
struct Deps {
    servers: Vec<String>,
    projects: Vec<Project>,
    client: Arc<AgentClient>,
}

impl TerminalDeps for Deps {
    fn knows(&self, server: &str) -> bool {
        self.servers.iter().any(|known| known == server)
    }

    fn declares(&self, _: &str, project: &str) -> bool {
        self.projects.iter().any(|held| held.name == project)
    }

    fn folder(&self, server: &str, project: &str) -> Option<String> {
        self.path(server, project)
    }

    fn path(&self, _: &str, project: &str) -> Option<String> {
        self.projects
            .iter()
            .find(|held| held.name == project)
            .map(|held| held.path.clone())
    }

    async fn root(&self, server: &str) -> Option<String> {
        let catalog = completions(&self.client, server, "").await.ok()?;

        work_root(&catalog.root)
    }

    async fn agent_open(
        &self,
        server: &str,
        kind: AgentOpenParamsKind,
        project: &str,
    ) -> Result<AgentOpenResult, CallError> {
        open_agent(&self.client, server, kind, project).await
    }
}

struct Searching {
    id: String,
    view: Entity<TerminalView>,
    input: Option<Entity<InputState>>,
}

/// A tab strip's scroll, and the tab it last brought into view at which width.
struct Strip {
    scroll: ScrollHandle,
    revealed: Option<String>,
    width: Pixels,
}

/// The terminals of the server being driven: the tabs, the one in front per group, and the sessions behind them.
pub struct Terminals {
    /// The server these terminals are on.
    server: Option<String>,
    list: Vec<TerminalInfo>,
    active_tabs: BTreeMap<String, String>,
    active_terminal: Option<String>,
    live: HashMap<String, Entity<TerminalTab>>,
    states: HashMap<String, AgentState>,
    closing: Option<String>,
    search: Option<Searching>,
    search_events: Option<Subscription>,
    copied: Option<String>,
    copied_reset: Option<Task<()>>,
    logins_opened: HashSet<String>,
    arrived: HashSet<String>,
    renaming: Option<(String, RenamedIn, Entity<InputState>)>,
    rename_events: Option<Subscription>,
    login_forwards: HashMap<String, Vec<String>>,
    catalog: HashMap<String, CompletionsResult>,
    catalog_asked: HashSet<String>,
    histories: HashMap<String, Vec<String>>,
    strips: HashMap<String, Strip>,
    chip_focus: HashMap<String, FocusHandle>,
    settings: TerminalSettings,
    next_id: u64,
    watcher: Option<Task<()>>,
    opening: HashMap<String, Task<()>>,
    /// Held by tab id until the tab starts, so it runs that command and nothing else.
    reserved: HashMap<String, TerminalCommand>,
    tab_events: HashMap<String, Subscription>,
    /// The tabs that were attached when the server restarted, to attach again once it is back.
    paused: Vec<String>,
    _switched: Subscription,
    _chosen: Subscription,
}

struct Held(Entity<Terminals>);

impl Global for Held {}

impl Terminals {
    /// Made on first use, from what the last run left in memory.
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let store = cx.new(Self::recalled);

        cx.set_global(Held(store.clone()));
        store
    }

    pub(super) fn recalled(cx: &mut Context<Self>) -> Self {
        let Kept {
            list,
            active_tabs,
            active_terminal,
        } = Kept::read(
            recall(cx, TERMINALS_KEY).as_ref(),
            recall(cx, TABS_KEY).as_ref(),
            recall(cx, FRONT_KEY).as_ref(),
        );
        let switched = cx.subscribe(&Servers::get(cx), |store, _, _: &Switched, cx| {
            store.reset(cx)
        });
        let choices = SettingsStore::get(cx);
        let settings = settings_of(Some(choices.read(cx).terminal().value()));
        let chosen = cx.observe(&choices, |store, choices, cx| {
            let choices = choices.read(cx).terminal();

            store.follow_choices(choices, cx);
        });

        Self {
            server: Servers::get(cx).read(cx).active().map(str::to_owned),
            list,
            active_tabs,
            active_terminal,
            live: HashMap::new(),
            states: HashMap::new(),
            closing: None,
            search: None,
            search_events: None,
            copied: None,
            copied_reset: None,
            logins_opened: HashSet::new(),
            arrived: HashSet::new(),
            renaming: None,
            rename_events: None,
            login_forwards: HashMap::new(),
            catalog: HashMap::new(),
            catalog_asked: HashSet::new(),
            histories: HashMap::new(),
            strips: HashMap::new(),
            chip_focus: HashMap::new(),
            settings,
            next_id: 0,
            watcher: None,
            opening: HashMap::new(),
            reserved: HashMap::new(),
            tab_events: HashMap::new(),
            paused: Vec::new(),
            _switched: switched,
            _chosen: chosen,
        }
    }

    /// The sessions stopped on a question, each with how a notification names it ("Claude · shop").
    pub fn waiting(&self, strings: &Strings) -> Vec<(String, String)> {
        self.list
            .iter()
            .filter(|terminal| self.states.get(&terminal.id) == Some(&AgentState::Attention))
            .map(|terminal| {
                let named = [
                    Some(kind_word(strings, terminal.kind)),
                    terminal.project.as_deref(),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");

                (terminal.id.clone(), named)
            })
            .collect()
    }

    /// Sessions as the watcher last read them, for a test to stand in for it.
    #[cfg(test)]
    pub fn set_states(&mut self, states: HashMap<String, AgentState>, cx: &mut Context<Self>) {
        self.states = states;
        cx.notify();
    }

    /// Tabs as a last run would have left them, dormant, for a screen to count.
    #[cfg(test)]
    pub fn hold(&mut self, list: Vec<TerminalInfo>, cx: &mut Context<Self>) {
        self.list = list;
        cx.notify();
    }

    pub fn group(&self, project: Option<&str>, row: Row) -> Vec<&TerminalInfo> {
        self.list
            .iter()
            .filter(|terminal| {
                terminal.project.as_deref() == project && row_of(terminal.kind) == row
            })
            .collect()
    }

    pub fn active_in(&self, project: Option<&str>, row: Row) -> Option<&str> {
        self.active_tabs
            .get(&group_key(project, row))
            .map(String::as_str)
    }

    pub fn tab(&self, id: &str) -> Option<&Entity<TerminalTab>> {
        self.live.get(id)
    }

    /// The strip's scroll; the tab in front is scrolled into view when it changes or the window is resized,
    /// so the reader's own scrolling holds otherwise.
    pub fn strip(
        &mut self,
        project: Option<&str>,
        row: Row,
        active: Option<&str>,
        width: Pixels,
    ) -> ScrollHandle {
        let index = active.and_then(|active| {
            self.group(project, row)
                .iter()
                .position(|terminal| terminal.id == active)
        });
        let strip = self
            .strips
            .entry(group_key(project, row))
            .or_insert_with(|| Strip {
                scroll: ScrollHandle::new(),
                revealed: None,
                width: Pixels::ZERO,
            });

        if strip.revealed.as_deref() != active || strip.width != width {
            strip.revealed = active.map(str::to_owned);
            strip.width = width;

            if let Some(index) = index {
                strip.scroll.scroll_to_item(index);
            }
        }

        strip.scroll.clone()
    }

    pub fn state(&self, id: &str) -> Option<AgentState> {
        self.states.get(id).copied()
    }

    /// The most pressing state of a group, since a tab has room for one dot.
    pub fn dominant(&self, project: Option<&str>, row: Row) -> Option<AgentState> {
        let rank = |state: &AgentState| match state {
            AgentState::Finished => 0,
            AgentState::Asleep => 1,
            AgentState::Idle => 2,
            AgentState::Working => 3,
            AgentState::Attention => 4,
        };

        self.group(project, row)
            .iter()
            .filter_map(|terminal| self.state(&terminal.id))
            .max_by_key(rank)
    }

    pub fn closing(&self) -> Option<&TerminalInfo> {
        let id = self.closing.as_deref()?;

        self.list.iter().find(|terminal| terminal.id == id)
    }

    pub fn search_open(&self, id: &str) -> bool {
        self.search.as_ref().is_some_and(|search| search.id == id)
    }

    /// One search bar at a time, over a tab or a process console alike; a shortcut opens it without a window at hand.
    pub fn toggle_search(&mut self, id: &str, view: Entity<TerminalView>, cx: &mut Context<Self>) {
        if self.search_open(id) {
            self.drop_search(cx);

            return;
        }

        self.drop_search(cx);
        self.search = Some(Searching {
            id: id.to_owned(),
            view,
            input: None,
        });
        cx.notify();
    }

    /// The bar's field, made on its first drawing and focused there.
    pub fn search_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<InputState>> {
        let search = self.search.as_ref()?;

        if let Some(input) = &search.input {
            return Some(input.clone());
        }

        let placeholder = t(cx).terminals.search_placeholder;
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let searched = search.view.clone();

        self.search_events = Some(
            cx.subscribe(&input, move |_, input, event: &InputEvent, cx| {
                let view = searched.clone();

                match event {
                    InputEvent::Change => {
                        let query = input.read(cx).value();

                        view.update(cx, |view, cx| view.set_search(&query, cx));
                    }
                    InputEvent::PressEnter { shift, .. } => {
                        let direction = if *shift {
                            Direction::Previous
                        } else {
                            Direction::Next
                        };

                        view.update(cx, |view, cx| view.search_step(direction, cx));
                    }
                    InputEvent::Focus | InputEvent::Blur => {}
                }
            }),
        );
        input.update(cx, |input, cx| input.focus(window, cx));

        if let Some(search) = self.search.as_mut() {
            search.input = Some(input.clone());
        }

        Some(input)
    }

    fn drop_search(&mut self, cx: &mut Context<Self>) -> Option<Entity<TerminalView>> {
        self.search_events = None;

        let search = self.search.take()?;

        search.view.update(cx, |view, cx| view.clear_search(cx));
        cx.notify();

        Some(search.view)
    }

    /// The matches go with the bar, and the keys go back to the terminal.
    pub fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.drop_search(cx) {
            window.focus(&view.focus_handle(cx), cx);
        }
    }

    pub fn copied(&self, id: &str) -> bool {
        self.copied.as_deref() == Some(id)
    }

    /// The whole output, scrollback included; the button says it for a moment.
    pub fn copy_all(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(tab) = self.live.get(id) else {
            return;
        };
        let text = tab.read(cx).view().read(cx).screen().text();

        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.copied = Some(id.to_owned());
        cx.notify();

        let copied = id.to_owned();

        self.copied_reset = Some(cx.spawn(async move |store, cx| {
            cx.background_executor().timer(COPIED_FOR).await;
            store
                .update(cx, |store, cx| {
                    if store.copied.as_deref() == Some(copied.as_str()) {
                        store.copied = None;
                        cx.notify();
                    }
                })
                .ok();
        }));
    }

    pub fn clear_screen(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(tab) = self.live.get(id) {
            tab.update(cx, |tab, cx| tab.clear(cx));
        }
    }

    pub fn dismiss_login(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(tab) = self.live.get(id) {
            tab.update(cx, |tab, cx| tab.dismiss_login(cx));
        }
    }

    fn pending_login(&self, id: &str, cx: &App) -> Option<String> {
        self.live
            .get(id)
            .and_then(|tab| tab.read(cx).pending_login().map(|login| login.url.clone()))
    }

    /// The address the session printed, which is never one the bar was handed.
    pub fn open_login(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(url) = self.pending_login(id, cx) else {
            return;
        };

        self.open_from_terminal(id, url, cx);
        self.logins_opened.insert(id.to_owned());
        cx.notify();
    }

    /// Providers refuse embedded browsers: the address opens in the reader's own, a loopback redirect port
    /// forwarded first so the sign-in comes back to the CLI on the server. A click on one row of a printed
    /// address opens the whole of it.
    fn open_from_terminal(&mut self, id: &str, clicked: String, cx: &mut Context<Self>) {
        let url = self
            .pending_login(id, cx)
            .filter(|printed| printed.starts_with(&clicked))
            .unwrap_or(clicked);
        let server = Servers::get(cx).read(cx).active().map(str::to_owned);

        if !url.starts_with(OPENABLE) {
            return;
        }

        let (Some(port), Some(server)) = (loopback_redirect(&url), server) else {
            cx.open_url(&url);

            return;
        };
        let opening = Opening {
            local_port: Some(port),
            prefer_remote: false,
            keep: false,
        };
        let opened = Forwards::get(cx).update(cx, |forwards, cx| {
            forwards.open(&server, i64::from(port), Some(LOGIN_LABEL), opening, cx)
        });

        if let Ok(forward) = opened {
            self.login_forwards
                .entry(id.to_owned())
                .or_default()
                .push(forward.id);
        }

        cx.spawn(async move |_, cx| {
            let deadline = Instant::now() + LISTEN_TIMEOUT;

            while Instant::now() < deadline {
                let listening = cx
                    .background_executor()
                    .spawn(async move { listens(port) })
                    .await;

                if listening {
                    break;
                }

                cx.background_executor().timer(LISTEN_RETRY).await;
            }

            cx.update(|cx| cx.open_url(&url));
        })
        .detach();
    }

    /// A sign-in's forward lives as long as its tab.
    fn release_forwards(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(held) = self.login_forwards.remove(id) else {
            return;
        };

        Forwards::get(cx).update(cx, |forwards, cx| {
            for forward in held {
                forwards.close(&forward, cx);
            }
        });
    }

    pub fn login_opened(&self, id: &str) -> bool {
        self.logins_opened.contains(id)
    }

    fn fresh_id(&mut self) -> String {
        self.next_id += 1;

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis())
            .unwrap_or_default();

        format!("t{now:x}{:x}", self.next_id)
    }

    /// A terminal with no project lives on the Terminals screen; one of a project, in its page.
    pub fn open(
        &mut self,
        project: Option<String>,
        kind: TabKind,
        dir: Option<String>,
        cx: &mut Context<Self>,
    ) -> String {
        let id = self.fresh_id();
        let rank = self
            .group(project.as_deref(), row_of(kind))
            .iter()
            .filter(|terminal| terminal.kind == kind)
            .count()
            + 1;
        let title = title_of(t(cx), kind, rank);

        self.begin_tab(
            TerminalInfo {
                id: id.clone(),
                kind,
                title,
                automatic: None,
                project,
                dir,
                session: None,
                dormant: false,
            },
            cx,
        );

        id
    }

    /// A server terminal on a command the app was handed (a database's own client), run as is under its session.
    pub fn open_reserved(
        &mut self,
        title: String,
        command: TerminalCommand,
        cx: &mut Context<Self>,
    ) -> String {
        let id = self.fresh_id();
        let session = Some(command.session.clone());

        self.reserved.insert(id.clone(), command);
        self.begin_tab(
            TerminalInfo {
                id: id.clone(),
                kind: TabKind::Shell,
                title,
                automatic: None,
                project: None,
                dir: None,
                session,
                dormant: false,
            },
            cx,
        );

        id
    }

    fn begin_tab(&mut self, info: TerminalInfo, cx: &mut Context<Self>) {
        let id = info.id.clone();

        if info.project.is_none() {
            self.active_terminal = Some(id.clone());
            Navigation::get(cx).update(cx, |navigation, cx| navigation.go_to(View::Terminals, cx));
        }

        self.active_tabs.insert(group_key_of(&info), id.clone());
        self.list.push(info);
        self.persist(cx);
        self.start(&id, cx);
        self.focus_tab(&id, cx);
        cx.notify();
    }

    /// A project's terminals open on a shell the first time they are shown; one the reader closed stays closed.
    pub fn open_on_arrival(&mut self, project: &str, cx: &mut Context<Self>) {
        if !self.arrived.insert(project.to_owned()) {
            return;
        }

        if self.group(Some(project), Row::Shell).is_empty() {
            self.open(Some(project.to_owned()), TabKind::Shell, None, cx);
        }
    }

    /// Activating is what wakes a dormant tab left by the last run.
    pub fn activate(&mut self, id: &str, cx: &mut Context<Self>) {
        self.bring_forward(id, cx);
        self.focus_tab(id, cx);
    }

    /// The strip's arrow keys: the neighbour comes in front and the keyboard stays on the strip.
    pub fn step_chip(&mut self, id: &str, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(terminal) = self.list.iter().find(|terminal| terminal.id == id) else {
            return;
        };
        let group: Vec<String> = self
            .group(terminal.project.as_deref(), row_of(terminal.kind))
            .iter()
            .map(|terminal| terminal.id.clone())
            .collect();
        let Some(at) = group.iter().position(|other| other == id) else {
            return;
        };
        let target = match key {
            "right" => (at + 1) % group.len(),
            "left" => (at + group.len() - 1) % group.len(),
            "home" => 0,
            "end" => group.len() - 1,
            _ => return,
        };
        let target = group[target].clone();

        self.bring_forward(&target, cx);
        self.withdraw_focus_requests(cx);
        window.focus(&self.chip_focus(&target, cx), cx);
    }

    /// One focus handle per chip, so the strip is reached with Tab and walked with the arrows.
    pub fn chip_focus(&mut self, id: &str, cx: &mut Context<Self>) -> FocusHandle {
        self.chip_focus
            .entry(id.to_owned())
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }

    fn bring_forward(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(target) = self.list.iter_mut().find(|terminal| terminal.id == id) else {
            return;
        };

        target.dormant = false;

        let key = group_key_of(target);
        let project = target.project.clone();

        self.active_tabs.insert(key, id.to_owned());

        match project {
            None => {
                self.active_terminal = Some(id.to_owned());
                Navigation::get(cx)
                    .update(cx, |navigation, cx| navigation.go_to(View::Terminals, cx));
            }
            Some(project) => {
                Navigation::get(cx).update(cx, |navigation, cx| {
                    if navigation.selection() != Some(project.as_str()) {
                        navigation.select(&project, cx);
                    }
                });
            }
        }

        if !self.live.contains_key(id) {
            self.start(id, cx);
        }

        self.persist(cx);
        cx.notify();
    }

    /// The Electron app's `closeStopsWork`: an agent's session holds its conversation even at rest; a shell only while it prints.
    fn close_stops_work(&self, terminal: &TerminalInfo, cx: &App) -> bool {
        let ended = self
            .live
            .get(&terminal.id)
            .is_some_and(|tab| matches!(tab.read(cx).status(), Status::Ended { .. }));
        let state = self.states.get(&terminal.id).copied();

        if terminal.session.is_none() || ended || state == Some(AgentState::Finished) {
            return false;
        }

        terminal.kind != TabKind::Shell || state == Some(AgentState::Working)
    }

    pub fn ask_close(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(leaving) = self.list.iter().find(|terminal| terminal.id == id) else {
            return;
        };

        if self.close_stops_work(leaving, cx) {
            self.closing = Some(id.to_owned());
            cx.notify();

            return;
        }

        self.close(id, false, cx);
    }

    pub fn keep(&mut self, cx: &mut Context<Self>) {
        self.closing = None;
        cx.notify();
    }

    /// Closing a tab ends its session on the server; `ended` is a session that already ended by itself.
    pub fn close(&mut self, id: &str, ended: bool, cx: &mut Context<Self>) {
        let Some(at) = self.list.iter().position(|terminal| terminal.id == id) else {
            return;
        };
        let leaving = self.list.remove(at);

        self.opening.remove(id);
        self.states.remove(id);
        self.tab_events.remove(id);
        self.chip_focus.remove(id);

        if let Some(tab) = self.live.remove(id) {
            tab.update(cx, |tab, cx| tab.close(!ended, cx));
        }

        let key = group_key_of(&leaving);

        if self.active_tabs.get(&key).map(String::as_str) == Some(id) {
            match self
                .group(leaving.project.as_deref(), row_of(leaving.kind))
                .last()
                .map(|neighbour| neighbour.id.clone())
            {
                Some(neighbour) => {
                    self.active_tabs.insert(key, neighbour);
                }
                None => {
                    self.active_tabs.remove(&key);
                }
            }
        }

        if self.active_terminal.as_deref() == Some(id) {
            self.active_terminal = self
                .list
                .iter()
                .rfind(|terminal| terminal.project.is_none())
                .map(|terminal| terminal.id.clone());
        }

        if self.closing.as_deref() == Some(id) {
            self.closing = None;
        }

        if self.search_open(id) {
            self.search = None;
            self.search_events = None;
        }

        self.logins_opened.remove(id);
        self.release_forwards(id, cx);
        self.persist(cx);
        cx.notify();
    }

    fn siblings(&self, id: &str) -> Vec<String> {
        let Some(terminal) = self.list.iter().find(|terminal| terminal.id == id) else {
            return Vec::new();
        };

        self.group(terminal.project.as_deref(), row_of(terminal.kind))
            .iter()
            .map(|terminal| terminal.id.clone())
            .collect()
    }

    /// Next to another tab of its own group; the sidebar and the tab strip read the same order.
    pub fn move_beside(&mut self, id: &str, beside: &str, after: bool, cx: &mut Context<Self>) {
        if !self.siblings(id).iter().any(|sibling| sibling == beside) {
            return;
        }

        let ids: Vec<String> = self
            .list
            .iter()
            .map(|terminal| terminal.id.clone())
            .collect();
        let order = moved(&ids, &id.to_owned(), &beside.to_owned(), after);

        self.list
            .sort_by_key(|terminal| order.iter().position(|held| *held == terminal.id));
        self.persist(cx);
        cx.notify();
    }

    pub fn can_step(&self, id: &str, by: isize) -> bool {
        neighbour(&self.siblings(id), &id.to_owned(), by).is_some()
    }

    pub fn step(&mut self, id: &str, by: isize, cx: &mut Context<Self>) {
        if let Some(beside) = neighbour(&self.siblings(id), &id.to_owned(), by).cloned() {
            self.move_beside(id, &beside, by > 0, cx);
        }
    }

    pub fn renaming(&self, id: &str, place: RenamedIn) -> Option<&Entity<InputState>> {
        self.renaming
            .as_ref()
            .filter(|(renamed, held, _)| renamed == id && *held == place)
            .map(|(_, _, input)| input)
    }

    /// The tab's name turns into a field: Enter or leaving it keeps the name, Escape gives up.
    pub fn start_rename(
        &mut self,
        id: &str,
        place: RenamedIn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(title) = self
            .list
            .iter()
            .find(|terminal| terminal.id == id)
            .map(|terminal| terminal.title.clone())
        else {
            return;
        };
        let label = fill(t(cx).terminals.rename_label, &[("title", &title)]);
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx);

            input.set_value(title, window, cx);
            input.set_accessibility(InputAccessibility::new(None).with_label(Some(label.into())));
            input
        });
        let renamed = id.to_owned();

        self.rename_events = Some(cx.subscribe(
            &input,
            move |store, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    let title = input.read(cx).value();

                    store.rename(&renamed, &title, cx);
                }
            },
        ));
        self.withdraw_focus_requests(cx);
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.renaming = Some((id.to_owned(), place, input));
        cx.notify();
    }

    pub fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        self.renaming = None;
        self.rename_events = None;
        cx.notify();
    }

    pub fn rename(&mut self, id: &str, title: &str, cx: &mut Context<Self>) {
        let clean: String = title.trim().chars().take(TITLE_MAX).collect();

        self.cancel_rename(cx);

        if let Some(terminal) = self.list.iter_mut().find(|terminal| terminal.id == id) {
            let automatic = terminal
                .automatic
                .take()
                .unwrap_or_else(|| terminal.title.clone());

            if clean.is_empty() || clean == automatic {
                terminal.title = automatic;
            } else {
                terminal.title = clean;
                terminal.automatic = Some(automatic);
            }
        }

        self.persist(cx);

        self.focus_front_beside(id, cx);
    }

    /// The keys go back to the terminal on screen, whichever tab of the group was named.
    fn focus_front_beside(&self, id: &str, cx: &mut Context<Self>) {
        let Some(terminal) = self.list.iter().find(|terminal| terminal.id == id) else {
            return;
        };
        let hidden =
            terminal.project.is_none() && Navigation::get(cx).read(cx).view() != View::Terminals;
        let front = self.active_tabs.get(&group_key_of(terminal)).cloned();

        if !hidden {
            self.focus_tab(front.as_deref().unwrap_or(id), cx);
        }
    }

    /// Reopens an ended or failed tab on the same session name.
    pub fn reopen(&mut self, id: &str, cx: &mut Context<Self>) {
        self.start(id, cx);
    }

    /// The account gate closing: every tab lets go of its pipe and turns dormant. The sessions keep running on
    /// the server, the tabs stay listed, and a tab attaches again when revisited past the gate.
    pub fn detach_all(&mut self, cx: &mut Context<Self>) {
        for (_, tab) in self.live.drain() {
            tab.update(cx, |tab, cx| tab.close(false, cx));
        }

        for terminal in &mut self.list {
            terminal.dormant = true;
        }

        self.states.clear();
        self.opening.clear();
        self.tab_events.clear();
        self.watcher = None;
        cx.notify();
    }

    /// The server restarts on our request: the tabs let go of it instead of ending on a lost link.
    pub fn pause(&mut self, cx: &mut Context<Self>) {
        let attached: Vec<String> = self.live.keys().cloned().collect();

        self.detach_all(cx);
        self.paused = attached;
    }

    /// The sessions went with the restart: each tab opens again under its own name.
    pub fn unpause(&mut self, cx: &mut Context<Self>) {
        for id in std::mem::take(&mut self.paused) {
            let Some(terminal) = self.list.iter_mut().find(|terminal| terminal.id == id) else {
                continue;
            };

            terminal.dormant = false;
            self.start(&id, cx);
        }

        cx.notify();
    }

    /// Another server: let go of the pipes, never end the sessions left on the machine. Its tabs, their order and
    /// their names wait in memory for the reader to come back.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        for (_, tab) in self.live.drain() {
            tab.update(cx, |tab, cx| tab.close(false, cx));
        }

        self.paused.clear();

        let kept = self.trade_servers(cx);

        self.list = kept.list;
        self.active_tabs = kept.active_tabs;
        self.active_terminal = kept.active_terminal;
        self.cancel_rename(cx);
        self.states.clear();
        self.opening.clear();
        self.reserved.clear();
        self.tab_events.clear();
        self.closing = None;
        self.search = None;
        self.search_events = None;
        self.logins_opened.clear();
        self.arrived.clear();
        self.strips.clear();
        self.chip_focus.clear();

        let forwarded: Vec<String> = self.login_forwards.keys().cloned().collect();

        for id in forwarded {
            self.release_forwards(&id, cx);
        }

        self.watcher = None;
        self.persist(cx);
        cx.notify();
    }

    /// Puts the tabs of the server left away and takes the new one's back.
    fn trade_servers(&mut self, cx: &mut App) -> Kept {
        let next = Servers::get(cx).read(cx).active().map(str::to_owned);
        let mut away = match recall(cx, AWAY_KEY) {
            Some(Value::Object(away)) => away,
            _ => serde_json::Map::new(),
        };

        if let Some(left) = std::mem::replace(&mut self.server, next.clone())
            && !self.list.is_empty()
        {
            let [terminals, fronts, front] = self.written();

            away.insert(
                left,
                json!({ TERMINALS_KEY: terminals, TABS_KEY: fronts, FRONT_KEY: front }),
            );
        }

        let back = next.and_then(|server| away.remove(&server));

        remember(cx, [(AWAY_KEY, Value::Object(away))]);

        back.map_or_else(Kept::default, |back| {
            Kept::read(
                back.get(TERMINALS_KEY),
                back.get(TABS_KEY),
                back.get(FRONT_KEY),
            )
        })
    }

    fn written(&self) -> [Value; 3] {
        let terminals: Vec<Value> = self.list.iter().map(remembered).collect();
        let fronts: serde_json::Map<String, Value> = self
            .active_tabs
            .iter()
            .map(|(key, id)| (key.clone(), Value::from(id.as_str())))
            .collect();
        let front = self
            .active_terminal
            .as_deref()
            .map_or(Value::Null, Value::from);

        [Value::Array(terminals), Value::Object(fronts), front]
    }

    fn persist(&self, cx: &mut App) {
        let [terminals, fronts, front] = self.written();

        remember(
            cx,
            [
                (TERMINALS_KEY, terminals),
                (TABS_KEY, fronts),
                (FRONT_KEY, front),
            ],
        );
    }

    pub(super) fn settings(&self) -> TerminalSettings {
        self.settings
    }

    /// Demo servers answer from a scripted tmux in the app; real ones through `ssh -T`.
    pub(super) fn launcher(cx: &App) -> Arc<dyn TmuxLauncher> {
        let servers: Vec<String> = Servers::get(cx)
            .read(cx)
            .list()
            .iter()
            .map(|server| server.id.clone())
            .collect();
        let runtime = Runtime::get(cx);

        match &runtime.source {
            Source::Demo => Arc::new(FakeLauncher::new(servers.iter().map(String::as_str))),
            Source::Electron(_) | Source::Own(_) => {
                let targets: HashMap<String, Vec<String>> = servers
                    .into_iter()
                    .filter_map(|id| {
                        let target = Runtime::ssh_target(cx, &id)?;

                        Some((id, target.args))
                    })
                    .collect();

                Arc::new(SshTmuxLauncher::new(runtime.ssh.clone(), move |id| {
                    targets.get(id).cloned()
                }))
            }
        }
    }

    fn start(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(info) = self.list.iter().find(|terminal| terminal.id == id).cloned() else {
            return;
        };
        let Some(server) = Servers::get(cx).read(cx).active().map(str::to_owned) else {
            return;
        };
        let tab = match self.live.get(id) {
            Some(tab) => tab.clone(),
            None => {
                let spec = TabSpec {
                    id: info.id.clone(),
                    server: server.clone(),
                    kind: match info.kind {
                        TabKind::Shell => ConsoleKind::Shell,
                        TabKind::Agent(_) => ConsoleKind::Agent,
                    },
                    project: info.project.clone(),
                };
                let launcher = Self::launcher(cx);
                let settings = self.settings;
                let tab = cx.new(|cx| TerminalTab::new(spec, launcher, settings, cx));
                let events = cx.subscribe(&tab, Self::tab_event);

                self.tab_events.insert(id.to_owned(), events);
                self.live.insert(id.to_owned(), tab.clone());

                if info.kind == TabKind::Shell {
                    self.complete_in(&tab, &server, cx);
                }

                tab
            }
        };

        tab.update(cx, |tab, cx| tab.begin(cx));
        let deps = Deps {
            servers: Servers::get(cx)
                .read(cx)
                .list()
                .iter()
                .map(|server| server.id.clone())
                .collect(),
            projects: Snapshot::get(cx).read(cx).projects(Some(&server)).to_vec(),
            client: Runtime::client(cx),
        };
        let id = id.to_owned();
        let reserved = self.reserved.remove(&id);
        let task = cx.spawn(async move |store, cx| {
            let decided = match reserved {
                Some(command) => Ok(command),
                None => {
                    let request = TerminalRequest {
                        id: &info.id,
                        server: &server,
                        kind: info.kind,
                        project: info.project.as_deref(),
                        session: info.session.as_deref(),
                        dir: info.dir.as_deref(),
                    };

                    terminal_command(request, &deps).await
                }
            };

            store
                .update(cx, |store, cx| {
                    store.opening.remove(&info.id);

                    let refused = decided.and_then(|command| {
                        store.note_session(&info.id, &command.session, cx);
                        tab.update(cx, |tab, cx| {
                            tab.attach(command.tmux, Some(command.session), cx)
                        })
                        .map_err(|refusal| Refused::Agent(CallError::Refused(refusal)))
                    });

                    if let Err(refused) = refused {
                        let (message, fix) = refused_words(&refused, t(cx));

                        tab.update(cx, |tab, cx| tab.fail(message, fix, cx));
                    }

                    store.watch(cx);
                })
                .ok();
        });

        self.opening.insert(id, task);
    }

    fn note_session(&mut self, id: &str, session: &str, cx: &mut Context<Self>) {
        if let Some(terminal) = self.list.iter_mut().find(|terminal| terminal.id == id) {
            terminal.session = Some(session.to_owned());
        }

        self.persist(cx);
    }

    fn shell_views(&self, cx: &App) -> Vec<Entity<TerminalView>> {
        self.list
            .iter()
            .filter(|terminal| terminal.kind == TabKind::Shell)
            .filter_map(|terminal| self.live.get(&terminal.id))
            .map(|tab| tab.read(cx).view().clone())
            .collect()
    }

    /// A shell tab completes from the agent's grammar, the server's projects and what was typed before.
    fn complete_in(&mut self, tab: &Entity<TerminalTab>, server: &str, cx: &mut Context<Self>) {
        let words = &t(cx).terminals;
        let completion_words = Words {
            agent_command: words.completion_agent_command.to_owned(),
            project: words.completion_project.to_owned(),
            process: words.completion_process.to_owned(),
        };
        let hints = [
            words.complete_hint.to_owned(),
            words.choose_hint.to_owned(),
            words.close_hint.to_owned(),
        ];
        let view = tab.read(cx).view().clone();

        view.update(cx, |view, _| {
            view.enable_completion(completion_words, hints)
        });
        self.share_sources(server, cx);
        self.load_catalog(server, cx);
    }

    fn share_sources(&self, server: &str, cx: &mut Context<Self>) {
        let catalog = self.catalog.get(server).cloned();
        let declared = Snapshot::get(cx).read(cx).projects(Some(server)).to_vec();
        let projects: Vec<String> = if declared.is_empty() {
            catalog
                .as_ref()
                .map(|catalog| catalog.projects.clone())
                .unwrap_or_default()
        } else {
            declared
                .iter()
                .map(|project| project.name.clone())
                .collect()
        };
        let processes: HashMap<String, Vec<String>> = declared
            .iter()
            .map(|project| {
                let ids = project
                    .processes
                    .iter()
                    .map(|process| process.id.clone())
                    .collect();

                (project.name.clone(), ids)
            })
            .collect();
        let history = self.histories.get(server).cloned().unwrap_or_default();

        for view in self.shell_views(cx) {
            let (catalog, projects, processes, history) = (
                catalog.clone(),
                projects.clone(),
                processes.clone(),
                history.clone(),
            );

            view.update(cx, |view, cx| {
                view.set_completion_sources(catalog, projects, processes, cx);
                view.set_history(history, cx);
            });
        }
    }

    fn load_catalog(&mut self, server: &str, cx: &mut Context<Self>) {
        if self.catalog.contains_key(server) || !self.catalog_asked.insert(server.to_owned()) {
            return;
        }

        let client = Runtime::client(cx);
        let server = server.to_owned();

        cx.spawn(async move |store, cx| {
            let answer = completions(&client, &server, "").await;

            store
                .update(cx, |store, cx| {
                    store.catalog_asked.remove(&server);

                    if let Ok(catalog) = answer {
                        store.catalog.insert(server.clone(), catalog);
                        store.share_sources(&server, cx);
                    }
                })
                .ok();
        })
        .detach();
    }

    fn list_paths(&mut self, tab: &Entity<TerminalTab>, asked: String, cx: &mut Context<Self>) {
        let client = Runtime::client(cx);
        let server = tab.read(cx).spec().server.clone();
        let view = tab.read(cx).view().downgrade();

        cx.spawn(async move |_, cx| {
            let paths = completions(&client, &server, &asked)
                .await
                .map(|listed| listed.paths)
                .unwrap_or_default();

            view.update(cx, |view, cx| view.set_paths(&asked, paths, cx))
                .ok();
        })
        .detach();
    }

    /// Memory only: a typed line can carry a token, so history never touches disk.
    fn remember_command(&mut self, line: &str, cx: &mut Context<Self>) {
        let Some(server) = Servers::get(cx).read(cx).active().map(str::to_owned) else {
            return;
        };
        let held = self.histories.get(&server).cloned().unwrap_or_default();

        if let Some(history) = completion::remembered(&held, line) {
            self.histories.insert(server.clone(), history);
            self.share_sources(&server, cx);
        }
    }

    /// The Electron app's terminal shortcuts, answered for the group the tab belongs to.
    pub(super) fn shortcut(&mut self, id: &str, shortcut: Shortcut, cx: &mut Context<Self>) {
        let Some(info) = self.list.iter().find(|terminal| terminal.id == id).cloned() else {
            return;
        };
        let group: Vec<String> = self
            .group(info.project.as_deref(), row_of(info.kind))
            .iter()
            .map(|terminal| terminal.id.clone())
            .collect();
        let at = group.iter().position(|held| held == id).unwrap_or(0);
        let sibling = |step: usize| group[(at + step) % group.len()].clone();

        match shortcut {
            Shortcut::New => {
                self.open(info.project.clone(), info.kind, None, cx);
            }
            Shortcut::Close => self.ask_close(id, cx),
            Shortcut::Next => self.activate(&sibling(1), cx),
            Shortcut::Previous => self.activate(&sibling(group.len() - 1), cx),
            Shortcut::Tab(index) => {
                if let Some(target) = group.get(index).cloned() {
                    self.activate(&target, cx);
                }
            }
            Shortcut::Search => {
                if let Some(view) = self.live.get(id).map(|tab| tab.read(cx).view().clone()) {
                    self.toggle_search(id, view, cx);
                }
            }
            Shortcut::Clear => self.clear_screen(id, cx),
            Shortcut::ZoomIn => self.zoom(Some(1.), cx),
            Shortcut::ZoomOut => self.zoom(Some(-1.), cx),
            Shortcut::ZoomReset => self.zoom(None, cx),
            Shortcut::Copy | Shortcut::Paste => {}
        }
    }

    /// One size for every session, written down as a preference beside the others the settings keep.
    pub fn zoom(&mut self, step: Option<f32>, cx: &mut Context<Self>) {
        let font_size = self.settings.zoomed(step).font_size as u32;

        SettingsStore::get(cx).update(cx, |settings, cx| {
            let choices = settings.terminal();

            settings.set_terminal(
                TerminalChoices {
                    font_size,
                    ..choices
                },
                cx,
            );
        });
    }

    /// Settings › Terminal and the zoom chords both write the choices; every session follows them at once.
    fn follow_choices(&mut self, choices: TerminalChoices, cx: &mut Context<Self>) {
        let settings = settings_of(Some(choices.value()));

        if settings == self.settings {
            return;
        }

        self.settings = settings;

        for tab in self.live.values() {
            tab.update(cx, |tab, cx| tab.set_settings(settings, cx));
        }

        Consoles::get(cx).update(cx, |consoles, cx| consoles.apply_settings(settings, cx));
        cx.notify();
    }

    /// Only the last tab asked for takes the keys: an earlier request would fire when its tab is first shown.
    fn focus_tab(&self, id: &str, cx: &mut Context<Self>) {
        self.withdraw_focus_requests(cx);

        if let Some(view) = self.live.get(id).map(|tab| tab.read(cx).view().clone()) {
            view.update(cx, |view, cx| view.request_focus(cx));
        }
    }

    fn withdraw_focus_requests(&self, cx: &mut Context<Self>) {
        let views: Vec<Entity<TerminalView>> = self
            .live
            .values()
            .map(|tab| tab.read(cx).view().clone())
            .collect();

        for view in views {
            view.update(cx, |view, _| view.withdraw_focus_request());
        }
    }

    fn tab_event(&mut self, tab: Entity<TerminalTab>, event: &TabEvent, cx: &mut Context<Self>) {
        match event {
            TabEvent::OpenLink(url) => {
                let id = tab.read(cx).spec().id.clone();

                self.open_from_terminal(&id, url.clone(), cx);
            }
            TabEvent::Paths(asked) => self.list_paths(&tab, asked.clone(), cx),
            TabEvent::Command(line) => self.remember_command(line, cx),
            TabEvent::Shortcut(shortcut) => {
                let id = tab.read(cx).spec().id.clone();

                self.shortcut(&id, *shortcut, cx);
            }
            TabEvent::Status(Status::Ended { clean: true }) => {
                let id = tab.read(cx).spec().id.clone();
                let agent = self
                    .list
                    .iter()
                    .any(|terminal| terminal.id == id && row_of(terminal.kind) == Row::Agent);

                if agent {
                    self.close(&id, true, cx);
                }
            }
            _ => cx.notify(),
        }
    }

    fn watch(&mut self, cx: &mut Context<Self>) {
        if self.watcher.is_some() {
            return;
        }

        self.watcher = Some(cx.spawn(async move |store, cx| {
            loop {
                cx.background_executor().timer(STATES_EVERY).await;

                let going = store.update(cx, |store, cx| {
                    let now = Instant::now();
                    let states: HashMap<String, AgentState> = store
                        .live
                        .iter()
                        .map(|(id, tab)| (id.clone(), tab.read(cx).state(now)))
                        .collect();

                    if states != store.states {
                        store.states = states;
                        cx.notify();
                    }

                    !store.live.is_empty()
                });

                if !matches!(going, Ok(true)) {
                    break;
                }
            }

            store.update(cx, |store, _| store.watcher = None).ok();
        }));
    }
}

/// The Electron app's phrases for a tab that could not open, the agent's own words kept untouched.
pub fn refused_words(refused: &Refused, strings: &Strings) -> (String, Option<String>) {
    let words = &strings.refusals;
    let said_by = |message: &str, fix: &str| (message.to_owned(), Some(fix.to_owned()));

    match refused {
        Refused::ServerUnknown => said_by(words.server_unknown, words.server_unknown_fix),
        Refused::Session(session) => said_by(
            &fill(words.terminal_session, &[("session", session)]),
            words.terminal_session_fix,
        ),
        Refused::ProjectUnknown(name) => said_by(
            &fill(words.project_unknown, &[("name", name)]),
            words.project_unknown_fix,
        ),
        Refused::Folder(dir) => said_by(
            &fill(words.terminal_folder, &[("dir", dir)]),
            words.terminal_folder_fix,
        ),
        Refused::AgentProject => said_by(words.agent_project, words.agent_project_fix),
        Refused::Shape(cmd) => said_by(
            &fill(words.agent_shape, &[("cmd", cmd)]),
            words.agent_shape_fix,
        ),
        Refused::Agent(error) => {
            let (message, fix) = said(strings, error);

            (message.to_string(), fix.map(|fix| fix.to_string()))
        }
    }
}
