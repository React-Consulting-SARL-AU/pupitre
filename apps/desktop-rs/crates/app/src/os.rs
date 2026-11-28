//! What the app does with the system, through `crates/integration`; only a run on our own folder gets here,
//! never `--demo`, `--data`, `--gallery` or a test.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gpui::{App, AppContext, Application, Context, Entity, Global};
use integration::{
    AppUpdater, Boot, BootContext, PENDING_UPDATE_FILE, Session, SystemBootEffects, app_updater,
    boot,
};
use system::{
    AccountQuery, AppIdentity, BackgroundNeeds, DeepLink, Directory, MenuCommand, MenuTitle,
    MenuWords, Platform, SystemRole, install_hooks, install_menus, menu_template, parse_deep_link,
};
use updater::{BuildConfig, Installed, LaunchGuard, Reopen, UpdateState};

use crate::runtime::Runtime;
use crate::runtime::help::{HelpPage, open_help};
use crate::stores::account::AccountArea;
use crate::stores::navigation::{Navigation, SettingsSection, View};
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::forwards::store::FORWARDS_FILE;
use crate::views::settings::SettingsStore;
use crate::views::settings::store::PREFERENCES_FILE;

/// How often the timer asks whether a check is due; `CHECK_EVERY` decides whether one is.
const TICK: Duration = Duration::from_secs(600);

fn platform() -> Platform {
    if cfg!(target_os = "macos") {
        Platform::MacOs
    } else if cfg!(windows) {
        Platform::Windows
    } else {
        Platform::Linux
    }
}

/// The bundle or AppImage this process runs from: anything else is a development run that never updates.
fn installed(env: impl Fn(&str) -> Option<String>) -> (Installed, Option<PathBuf>) {
    if let Some(image) = env("APPIMAGE") {
        return (Installed::AppImage, Some(PathBuf::from(image)));
    }

    let bundle = std::env::current_exe().ok().and_then(|exe| {
        exe.ancestors()
            .find(|folder| {
                folder
                    .extension()
                    .is_some_and(|extension| extension == "app")
            })
            .map(Path::to_path_buf)
    });

    match bundle {
        Some(bundle) => (Installed::MacBundle, Some(bundle)),
        None => (Installed::Development, None),
    }
}

/// The bundle a login item launches; held only by a run on our own folder from an installed bundle.
struct LoginItemApp(String);

impl Global for LoginItemApp {}

/// The preference is the truth: the system's login item is only made to follow it, with `--background`.
pub fn follow_startup(enabled: bool, cx: &mut App) {
    let Some(app_path) = cx.try_global::<LoginItemApp>().map(|held| held.0.clone()) else {
        log::info!("launch at login {enabled}: no installed bundle, the system is left as is");
        return;
    };

    let item = system::SystemLoginItem::new(&Runtime::identity(cx), app_path);

    match system::set_startup(&item, enabled) {
        Ok(state) => log::info!("launch at login set to {}", state.enabled),
        Err(error) => log::warn!("launch at login not set: {error}"),
    }
}

/// What a `--background` start would hold, read from the files before any window: the agents switch and the
/// kept forwards. Nothing to hold opens the window, as Electron does.
pub fn needs_on_disk(folder: &Path) -> BackgroundNeeds {
    let agents_listening = data::preferences::PreferencesStore::open(folder.join(PREFERENCES_FILE))
        .map(|file| file.read().local_agents)
        .unwrap_or(false);
    let kept_forwards = data::forwards::ForwardMemory::open(folder.join(FORWARDS_FILE))
        .map(|memory| memory.kept().len())
        .unwrap_or(0);

    BackgroundNeeds {
        agents_listening,
        kept_forwards,
    }
}

/// Single instance, then the rollback check: `None` when this process must end now.
pub fn claim(
    folder: &Path,
    env: impl Fn(&str) -> Option<String>,
) -> Result<Option<Started>, String> {
    let (kind, app_path) = installed(env);
    let context = BootContext {
        argv: std::env::args().collect(),
        data_dir: folder.to_path_buf(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        platform: platform(),
        installed: kind,
        app_path: app_path.clone(),
        opened_at_login: false,
        build: BuildConfig::from_build_env(),
    };
    let needs = needs_on_disk(folder);

    log::info!(
        "start: agents switch {}, {} kept forwards",
        needs.agents_listening,
        needs.kept_forwards
    );

    let effects = SystemBootEffects {
        reopen: if kind == Installed::AppImage {
            Reopen::Exec
        } else {
            Reopen::MacBundle
        },
    };

    match boot(context, &needs, &effects).map_err(|error| error.to_string())? {
        Boot::Forwarded | Boot::RolledBack => Ok(None),
        Boot::Started(session) => Ok(Some(Started {
            session,
            folder: folder.to_path_buf(),
            installed: kind,
            app_path,
        })),
    }
}

pub struct Started {
    session: Box<Session>,
    folder: PathBuf,
    installed: Installed,
    app_path: Option<PathBuf>,
}

impl Started {
    /// A login start (`--background`) with something to hold: the tray only, no window.
    pub fn in_background(&self) -> bool {
        self.session.in_background
    }

    /// Read before `run`, when only the folder is known: the language is the one the process starts in.
    pub fn identity(&self) -> AppIdentity {
        crate::runtime::folder::app_identity(&self.folder, &crate::i18n::spoken().strings().menu)
    }
}

/// Links and second launches reach the app here, whatever thread they arrive on.
pub struct Arrivals {
    sender: UnboundedSender<Option<String>>,
    receiver: UnboundedReceiver<Option<String>>,
}

impl Arrivals {
    pub fn new() -> Self {
        let (sender, receiver) = unbounded();

        Self { sender, receiver }
    }
}

/// Before `run`: the URL scheme and the Dock's reopen go into the same queue as a second launch. An identity that
/// does not own `pupitre://` (a trial beside the installed app) follows no link, or it would steal the app's.
pub fn hook(application: &Application, arrivals: &Arrivals, identity: &AppIdentity) {
    let links = arrivals.sender.clone();
    let reopened = arrivals.sender.clone();
    let follows_links = identity.url_scheme().is_some();

    install_hooks(
        application,
        move |opened| {
            if !follows_links {
                log::info!("{} links left to the installed app", opened.len());
                return;
            }

            for link in opened {
                let _ = links.unbounded_send(Some(link));
            }
        },
        move |_| {
            let _ = reopened.unbounded_send(None);
        },
    );
}

/// The `pupitre://` links that arrived, kept until the shell can follow them: one may come before any window.
pub struct Links {
    waiting: Vec<String>,
}

struct HeldLinks(Entity<Links>);

impl Global for HeldLinks {}

impl Links {
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<HeldLinks>() {
            return held.0.clone();
        }

        let links = cx.new(|_| Self {
            waiting: Vec::new(),
        });

        cx.set_global(HeldLinks(links.clone()));
        links
    }

    fn arrive(&mut self, link: String, cx: &mut Context<Self>) {
        self.waiting.push(link);
        cx.defer(follow_links);
    }
}

/// The servers and projects a link may name: looked up, never trusted.
struct Known<'a>(&'a App);

impl Directory for Known<'_> {
    fn knows(&self, server_id: &str) -> bool {
        Servers::get(self.0)
            .read(self.0)
            .list()
            .iter()
            .any(|server| server.id == server_id)
    }

    fn declares(&self, server_id: &str, project: &str) -> bool {
        Snapshot::get(self.0)
            .read(self.0)
            .project(Some(server_id), project)
            .is_some()
    }
}

/// Electron's `followLink`: the server first, then its dashboard or the project; an account link reads it again.
fn follow(link: DeepLink, cx: &mut App) {
    let server = match &link {
        DeepLink::Account(query) => {
            AccountArea::get(cx).update(cx, |area, cx| area.read(cx));

            if *query != AccountQuery::DeviceApproved {
                open_settings(SettingsSection::Account, cx);
            }

            return;
        }
        DeepLink::Server { server_id } | DeepLink::Project { server_id, .. } => server_id.clone(),
    };

    Servers::get(cx).update(cx, |servers, cx| servers.activate(&server, cx));
    Navigation::get(cx).update(cx, |navigation, cx| match &link {
        DeepLink::Project { name, .. } => navigation.select(name, cx),
        DeepLink::Server { .. } | DeepLink::Account(_) => navigation.go_to(View::Dashboard, cx),
    });
}

/// Called when a link arrives and once the shell is wired: before that, the links wait.
pub fn follow_links(cx: &mut App) {
    if Navigation::try_get(cx).is_none() || !cx.has_global::<HeldLinks>() {
        return;
    }

    let waiting = Links::get(cx).update(cx, |links, _| std::mem::take(&mut links.waiting));

    for raw in waiting {
        match parse_deep_link(&raw, &Known(cx)) {
            Some(link) => follow(link, cx),
            None => log::warn!("a link names nothing this app knows"),
        }
    }
}

/// The app's own update, read by the settings: its state, and the gestures that check and install.
pub struct Updates {
    state: UpdateState,
    updater: Option<Arc<Mutex<AppUpdater>>>,
    last_check: Option<Instant>,
}

struct HeldUpdates(Entity<Updates>);

impl Global for HeldUpdates {}

fn stamp() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

impl Updates {
    pub fn get(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<HeldUpdates>().map(|held| held.0.clone())
    }

    pub fn state(&self) -> &UpdateState {
        &self.state
    }

    pub fn check(&mut self, cx: &mut Context<Self>) {
        let Some(updater) = self.updater.clone() else {
            return;
        };

        self.last_check = Some(Instant::now());

        let work = cx.background_executor().spawn(async move {
            let mut held = updater
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());

            if let Err(refusal) = held.check(&stamp) {
                log::warn!("update check: {refusal}");
            }

            held.state().clone()
        });

        cx.spawn(async move |this, cx| {
            let state = work.await;

            let _ = this.update(cx, |updates, cx| {
                updates.state = state;
                cx.notify();
            });
        })
        .detach();
    }

    /// Swaps the verified version in and relaunches: the app ends here when it works.
    pub fn install(&mut self, cx: &mut Context<Self>) {
        let Some(updater) = self.updater.clone() else {
            return;
        };

        let work = cx.background_executor().spawn(async move {
            let mut held = updater
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());

            held.install(&stamp).map(|()| held.state().clone())
        });

        cx.spawn(async move |this, cx| match work.await {
            Ok(_) => cx.update(|cx| cx.quit()),
            Err(refusal) => {
                log::warn!("update install: {refusal}");
                let _ = this.update(cx, |_, cx| cx.notify());
            }
        })
        .detach();
    }
}

struct Words;

impl MenuWords for Words {
    fn title(&self, title: MenuTitle) -> String {
        let words = &crate::i18n::spoken().strings().menu;

        match title {
            MenuTitle::App => words.app,
            MenuTitle::File => words.file,
            MenuTitle::Edit => words.edit,
            MenuTitle::View => words.view,
            MenuTitle::Window => words.window,
            MenuTitle::Help => words.help,
        }
        .to_owned()
    }

    fn command(&self, command: MenuCommand) -> String {
        let words = &crate::i18n::spoken().strings().menu;

        match command {
            MenuCommand::About => words.about,
            MenuCommand::CheckUpdates => words.check_updates,
            MenuCommand::Preferences => words.preferences,
            MenuCommand::SignOut => words.sign_out,
            MenuCommand::NewTerminal => words.new_terminal,
            MenuCommand::NewAgent => words.new_agent,
            MenuCommand::GoToProject => words.go_to_project,
            MenuCommand::CloseWindow => words.close_window,
            MenuCommand::ResetZoom => words.reset_zoom,
            MenuCommand::ZoomIn => words.zoom_in,
            MenuCommand::ZoomOut => words.zoom_out,
            MenuCommand::ToggleFullscreen => words.toggle_fullscreen,
            MenuCommand::Minimize => words.minimize,
            MenuCommand::Zoom => words.zoom,
            MenuCommand::Shortcuts => words.shortcuts,
            MenuCommand::HelpDocs => words.help_docs,
            MenuCommand::HelpSupport => words.help_support,
            MenuCommand::HelpLegal => words.help_legal,
            MenuCommand::Quit => words.quit,
        }
        .to_owned()
    }

    fn system(&self, role: SystemRole) -> String {
        let words = &crate::i18n::spoken().strings().menu;

        match role {
            SystemRole::Services => words.services,
            SystemRole::Hide => words.hide,
            SystemRole::HideOthers => words.hide_others,
            SystemRole::ShowAll => words.show_all,
            SystemRole::Undo => words.undo,
            SystemRole::Redo => words.redo,
            SystemRole::Cut => words.cut,
            SystemRole::Copy => words.copy,
            SystemRole::Paste => words.paste,
            SystemRole::SelectAll => words.select_all,
        }
        .to_owned()
    }
}

fn settle_on(view: View, cx: &mut App) {
    if let Some(navigation) = Navigation::try_get(cx) {
        navigation.update(cx, |navigation, cx| navigation.go_to(view, cx));
    }
}

/// One handler for every menu command: what has no screen yet in this port does nothing.
fn on_command(command: MenuCommand, cx: &mut App) {
    crate::runtime::crash::note_gesture(format!("menu {command:?}"));

    if reaches_servers(command) && !AccountArea::open(cx) {
        log::info!("menu {command:?}: behind the account gate, nothing opens");
        return;
    }

    match command {
        MenuCommand::Quit => cx.quit(),
        MenuCommand::Preferences => open_settings(SettingsSection::Appearance, cx),
        MenuCommand::About => open_settings(SettingsSection::About, cx),
        MenuCommand::SignOut => open_settings(SettingsSection::Account, cx),
        MenuCommand::CheckUpdates => {
            if let Some(updates) = Updates::get(cx) {
                updates.update(cx, |updates, cx| updates.check(cx));
            }
        }
        MenuCommand::NewTerminal => settle_on(View::Terminals, cx),
        MenuCommand::Minimize | MenuCommand::Zoom | MenuCommand::ToggleFullscreen => {
            if let Some(window) = cx.active_window() {
                let _ = window.update(cx, |_, window, _| match command {
                    MenuCommand::Minimize => window.minimize_window(),
                    MenuCommand::Zoom => window.zoom_window(),
                    _ => window.toggle_fullscreen(),
                });
            }
        }
        MenuCommand::CloseWindow => {
            if let Some(window) = cx.active_window() {
                let _ = window.update(cx, |_, window, _| window.remove_window());
            }
        }
        MenuCommand::GoToProject => {
            if let Some(window) = cx.active_window() {
                let _ = window.update(cx, |_, window, cx| {
                    window.dispatch_action(Box::new(crate::views::shell::OpenPalette), cx);
                });
            }
        }
        MenuCommand::NewAgent => {
            if Navigation::try_get(cx).is_some() {
                crate::views::terminals::open_first_agent(cx);
            }
        }
        MenuCommand::HelpSupport => crate::runtime::contact_support(cx),
        MenuCommand::HelpDocs => open_help(HelpPage::Docs, cx),
        MenuCommand::HelpLegal => open_help(HelpPage::Legal, cx),
        MenuCommand::Shortcuts => crate::views::shell::open_shortcuts(cx),
        MenuCommand::ResetZoom => zoom(1., cx),
        MenuCommand::ZoomIn => zoom(ui::scale::step(1, cx), cx),
        MenuCommand::ZoomOut => zoom(ui::scale::step(-1, cx), cx),
    }
}

/// The commands that reach a server or the fleet: behind the gate they land on the gate.
fn reaches_servers(command: MenuCommand) -> bool {
    matches!(
        command,
        MenuCommand::NewTerminal | MenuCommand::NewAgent | MenuCommand::GoToProject
    )
}

/// View › Zoom: every window follows, and the zoom is kept for the next launch.
pub fn zoom(next: f32, cx: &mut App) {
    ui::scale::set(next, cx);

    let kept = ui::scale::get(cx);

    if cx.has_global::<Runtime>() {
        SettingsStore::get(cx).update(cx, |store, cx| {
            store.set_preferences(|preferences| preferences.zoom = kept, cx);
        });
    }
}

fn open_settings(section: SettingsSection, cx: &mut App) {
    if let Some(navigation) = Navigation::try_get(cx) {
        navigation.update(cx, |navigation, cx| navigation.open_settings(section, cx));
    }
}

/// How long a windowless start of a new version must hold before it counts as working.
const SETTLE: Duration = Duration::from_secs(30);

fn confirmed(done: std::io::Result<()>) {
    match done {
        Ok(()) => log::info!("update: the new version is confirmed"),
        Err(error) => log::error!("update: the new version was not confirmed: {error}"),
    }
}

/// A new version keeps its place only on evidence: a window on screen, or, started in the background, the
/// runtime still holding the agents or a kept forward after `SETTLE`. A crash before that leaves it unconfirmed,
/// and the next start rolls back.
pub(crate) fn confirm_when_proven(
    confirm: impl FnOnce() -> std::io::Result<()> + 'static,
    cx: &mut App,
) {
    if !cx.windows().is_empty() {
        confirmed(confirm());
        return;
    }

    log::info!("update: a background start of a new version, confirmed once it has held");

    cx.spawn(async move |cx| {
        cx.background_executor().timer(SETTLE).await;

        if cx.update(|cx| crate::background::needs(cx).any()) {
            confirmed(confirm());
        } else {
            log::warn!(
                "update: the background start holds nothing, the new version stays on trial"
            );
        }
    })
    .detach();
}

/// In `run`: the menus, the queue of arrivals, the update timer; a new version confirmed once proven.
pub fn start(started: Started, arrivals: Arrivals, reopen: fn(&mut App), cx: &mut App) {
    let Started {
        mut session,
        folder,
        installed,
        app_path,
    } = started;

    if let Some(path) = app_path.as_ref() {
        cx.set_global(LoginItemApp(path.display().to_string()));
    }

    if let Err(error) = install_menus(cx, &menu_template(platform()), &Words, on_command) {
        log::error!("the menus were not installed: {error}");
    }

    let updater = app_updater(
        &session.plan,
        installed,
        app_path.as_deref(),
        &folder,
        env!("CARGO_PKG_VERSION"),
    );
    let updates = cx.new(|_| Updates {
        state: UpdateState::initial(updater.is_some()),
        updater: updater.map(|updater| Arc::new(Mutex::new(updater))),
        last_check: None,
    });

    cx.set_global(HeldUpdates(updates.clone()));

    let sender = arrivals.sender.clone();
    let link = session.link.take();

    if session.on_trial() {
        let guard = LaunchGuard::new(folder.join(PENDING_UPDATE_FILE));

        confirm_when_proven(move || guard.confirm(), cx);
    }

    let session: Arc<Session> = Arc::from(session);
    let listening = session.clone();

    std::thread::spawn(move || {
        while let Ok(arrival) = listening.instance.next() {
            if sender.unbounded_send(arrival.link).is_err() {
                return;
            }
        }
    });

    let mut queue = arrivals.receiver;

    if let Some(link) = link {
        Links::get(cx).update(cx, |links, cx| links.arrive(link, cx));
    }

    cx.spawn(async move |cx| {
        while let Some(arrival) = queue.next().await {
            cx.update(|cx| {
                if cx.windows().is_empty() {
                    reopen(cx);
                }

                cx.activate(true);

                if let Some(link) = arrival {
                    Links::get(cx).update(cx, |links, cx| links.arrive(link, cx));
                }
            });
        }
    })
    .detach();

    cx.spawn(async move |cx| {
        loop {
            let due =
                cx.update(|cx| session.update_due(updates.read(cx).last_check, Instant::now()));

            if due {
                cx.update(|cx| updates.update(cx, |updates, cx| updates.check(cx)));
            }

            cx.background_executor().timer(TICK).await;
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use data::forwards::{ForwardMemory, KeptForward};
    use data::preferences::PreferencesStore;
    use gpui::TestAppContext;
    use updater::StartVerdict;

    use super::*;
    use crate::background::AgentsListening;
    use crate::i18n::Locale;
    use crate::testing;

    #[gpui::test]
    fn behind_the_gate_the_menu_opens_no_terminal_agent_nor_palette(cx: &mut TestAppContext) {
        cx.update(|cx| testing::app(Locale::En, cx));
        testing::settle(&cx.executor());

        let launched = cx.update(|cx| {
            AccountArea::get(cx).update(cx, |area, cx| area.hold_gate(false, cx));
            testing::count_channels(cx)
        });

        cx.update(|cx| {
            for command in [
                MenuCommand::NewTerminal,
                MenuCommand::NewAgent,
                MenuCommand::GoToProject,
            ] {
                on_command(command, cx);
            }
        });
        testing::settle(&cx.executor());

        cx.update(|cx| {
            assert_ne!(Navigation::get(cx).read(cx).view(), View::Terminals);
            assert!(
                crate::views::terminals::Terminals::get(cx)
                    .read(cx)
                    .group(None, crate::views::terminals::Row::Shell)
                    .is_empty()
            );
        });
        assert_eq!(launched.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    #[gpui::test]
    fn zoom_in_out_and_actual_size_step_the_interface_and_are_kept(cx: &mut TestAppContext) {
        cx.update(|cx| {
            testing::app(Locale::En, cx);
            on_command(MenuCommand::ZoomIn, cx);
        });

        let kept = |cx: &mut TestAppContext| {
            cx.update(|cx| SettingsStore::get(cx).read(cx).preferences().zoom)
        };

        assert_eq!(cx.update(|cx| ui::scale::get(cx)), ui::scale::STEPS[7]);
        assert_eq!(kept(cx), ui::scale::STEPS[7]);

        cx.update(|cx| {
            on_command(MenuCommand::ZoomOut, cx);
            on_command(MenuCommand::ZoomOut, cx);
        });

        assert_eq!(kept(cx), ui::scale::STEPS[5]);

        cx.update(|cx| on_command(MenuCommand::ResetZoom, cx));

        assert_eq!(cx.update(|cx| ui::scale::get(cx)), 1.);
        assert_eq!(kept(cx), 1.);
    }

    /// A guard armed as the installer leaves it, then started once: the new version is on trial.
    fn on_trial(folder: &Path) -> LaunchGuard {
        let guard = LaunchGuard::new(folder.join(PENDING_UPDATE_FILE));

        guard
            .arm("9.9.9", &folder.join("previous.app"))
            .unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(guard.on_start("9.9.9").ok(), Some(StartVerdict::Trial));
        guard
    }

    #[gpui::test]
    fn a_background_start_confirms_the_new_version_once_it_has_held(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let guard = on_trial(folder.path());

        cx.update(|cx| {
            testing::app(Locale::En, cx);
            cx.set_global(AgentsListening(true));
            confirm_when_proven(move || guard.confirm(), cx);
        });
        testing::settle(&cx.executor());

        let next = LaunchGuard::new(folder.path().join(PENDING_UPDATE_FILE));

        assert!(
            folder.path().join(PENDING_UPDATE_FILE).exists(),
            "nothing is confirmed before the settle time"
        );

        cx.executor().advance_clock(SETTLE);
        testing::settle(&cx.executor());

        assert_eq!(next.on_start("9.9.9").ok(), Some(StartVerdict::Normal));
    }

    #[gpui::test]
    fn a_crash_before_the_settle_time_leaves_the_update_to_roll_back(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let guard = on_trial(folder.path());

        cx.update(|cx| {
            testing::app(Locale::En, cx);
            cx.set_global(AgentsListening(true));
            confirm_when_proven(move || guard.confirm(), cx);
        });
        cx.executor().advance_clock(SETTLE / 2);
        testing::settle(&cx.executor());

        let next = LaunchGuard::new(folder.path().join(PENDING_UPDATE_FILE));

        assert_eq!(
            next.on_start("9.9.9").ok(),
            Some(StartVerdict::RollBack {
                previous: folder.path().join("previous.app")
            })
        );
    }

    #[test]
    fn a_login_start_holds_what_the_files_say_the_agents_switch_and_the_kept_forwards() {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));

        let empty = needs_on_disk(folder.path());

        assert!(!empty.agents_listening);
        assert_eq!(empty.kept_forwards, 0);

        PreferencesStore::open(folder.path().join(PREFERENCES_FILE))
            .and_then(|mut file| file.set(|preferences| preferences.local_agents = true))
            .unwrap_or_else(|error| panic!("{error}"));
        ForwardMemory::open(folder.path().join(FORWARDS_FILE))
            .and_then(|mut memory| {
                memory.keep(KeptForward {
                    server_id: "atelier".to_owned(),
                    remote_port: 5432,
                    local_port: 5432,
                    label: "postgres".to_owned(),
                })
            })
            .unwrap_or_else(|error| panic!("{error}"));

        let held = needs_on_disk(folder.path());

        assert!(held.agents_listening);
        assert_eq!(held.kept_forwards, 1);
    }
}
