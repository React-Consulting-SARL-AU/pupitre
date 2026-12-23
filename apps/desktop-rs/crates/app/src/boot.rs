use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use agent_client::{
    AgentClient, ClientOptions, Launcher, Purpose, SshLauncher, privileged_serve_as,
};
use data::first_launch::ImportPlan;
use data::preferences::PreferencesStore;
use data::servers::{ServersConfig, ServersStore};
use gpui::{
    AnyView, App, AppContext, Bounds, Context, Entity, Focusable, IntoElement, Render,
    Subscription, TitlebarOptions, Window, WindowBounds, WindowOptions, point, px, size,
};
use serde_json::json;

use crate::args::{self, Args, Source as Flag};
use crate::background::Resting;
use crate::demo;
use crate::fleet::{Fleet, SharedServers, read_fleet, ssh_config};
use crate::i18n::{Locale, spoken};
use crate::memory::{Memory, recall, remember};
use crate::runtime::delivery;
use crate::runtime::folder::{app_data, fleet_of, import_offer, open_servers, own_folder};
use crate::runtime::secrets::Secrets;
use crate::runtime::sudo::SudoPasswords;
use crate::runtime::updates::provide_updates;
use crate::runtime::{Runtime, Source, platform_address};
use crate::stores::appearance::Appearance;
use crate::stores::channels::wire;
use crate::stores::navigation::Navigation;
use crate::stores::servers::Servers;
use crate::stores::{self, Boot};
use crate::views::backups::restore_flow::provide_restores;
use crate::views::connections;
use crate::views::import::{ImportScreen, Imported, LaterImport};
use crate::views::servers::{ListChanged, ServersArea};
use crate::views::settings::LocalAgents;
use crate::views::settings::store::PREFERENCES_FILE;
use crate::views::shell::Shell;
use platform::PlatformAddress;

/// What `main` decided before any window: where the servers come from, and whether to offer an import first.
pub struct Plan {
    source: Source,
    launcher: Arc<dyn Launcher>,
    secrets: Secrets,
    sudo: SudoPasswords,
    servers: SharedServers,
    fleet: Fleet,
    home: PathBuf,
    ssh: PathBuf,
    offer: Option<ImportPlan>,
    cleanup: Option<PathBuf>,
    system_locale: Locale,
    forced_locale: Option<Locale>,
    /// Read once here: nothing past the plan asks the environment where the platform is.
    platform: PlatformAddress,
}

pub fn plan(args: &Args, env: impl Fn(&str) -> Option<String> + Copy) -> Result<Plan, String> {
    let system_locale = args::system_locale(env);
    let home = env("HOME").map(PathBuf::from).unwrap_or_default();
    let ssh = args.ssh.clone().unwrap_or_else(|| PathBuf::from("ssh"));
    let servers: SharedServers = Arc::default();
    let source = match &args.source {
        Some(Flag::Demo) => Source::Demo,
        Some(Flag::Data(folder)) => Source::Electron(folder.clone()),
        None => Source::Own(own_folder(env).ok_or("no folder for the app's files: HOME is unset")?),
    };
    let secrets = Secrets::for_source(&source);
    let sudo = SudoPasswords::new(secrets.clone());

    let (fleet, launcher, cleanup, offer): (Fleet, Arc<dyn Launcher>, _, _) = match &source {
        Source::Demo => {
            let program = std::env::current_exe().map_err(|error| error.to_string())?;
            let state = demo::state_folder().map_err(|error| error.to_string())?;

            (
                demo::fleet(),
                Arc::new(demo::launcher(program, &state)),
                Some(state),
                None,
            )
        }
        Source::Electron(folder) => {
            let fleet = read_fleet(folder).map_err(|error| error.to_string())?;
            let config = ssh_config(folder);

            (
                fleet,
                fleet_launcher(servers.clone(), config, ssh.clone(), sudo.clone()),
                None,
                None,
            )
        }
        Source::Own(folder) => {
            std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;

            let offer = app_data(&env).and_then(|data| import_offer(folder, &data));
            let config = ssh_config(folder);

            (
                Fleet::default(),
                fleet_launcher(servers.clone(), config, ssh.clone(), sudo.clone()),
                None,
                offer,
            )
        }
    };

    Ok(Plan {
        source,
        launcher,
        secrets,
        sudo,
        servers,
        fleet,
        home,
        ssh,
        offer,
        cleanup,
        system_locale,
        forced_locale: args.locale,
        platform: platform_address(),
    })
}

impl Plan {
    /// Our own folder with the secrets and the platform a harness hands in: no keychain, no address from the
    /// environment, no import offered.
    #[cfg(test)]
    pub(crate) fn for_harness(
        folder: PathBuf,
        home: PathBuf,
        ssh: PathBuf,
        secrets: Secrets,
        platform: PlatformAddress,
    ) -> Self {
        let servers: SharedServers = Arc::default();
        let sudo = SudoPasswords::new(secrets.clone());
        let launcher = fleet_launcher(
            servers.clone(),
            ssh_config(&folder),
            ssh.clone(),
            sudo.clone(),
        );

        Self {
            source: Source::Own(folder),
            launcher,
            secrets,
            sudo,
            servers,
            fleet: Fleet::default(),
            home,
            ssh,
            offer: None,
            cleanup: None,
            system_locale: Locale::En,
            forced_locale: Some(Locale::En),
            platform,
        }
    }

    pub fn own_folder(&self) -> Option<&std::path::Path> {
        match &self.source {
            Source::Own(folder) => Some(folder),
            Source::Demo | Source::Electron(_) => None,
        }
    }
}

/// The Dock's icon or a second launch with no window left: the shell comes back on the stores it left.
pub fn reopen(cx: &mut App) {
    if Navigation::try_get(cx).is_none() {
        return;
    }

    open_window(cx, |window, cx| {
        Appearance::watch(window, cx);

        let shell = cx.new(Shell::new);

        window.focus(&shell.read(cx).focus_handle(cx), cx);
        shell
    });
}

fn user_of(servers: &SharedServers, id: &str) -> Option<String> {
    servers
        .read()
        .ok()?
        .iter()
        .find(|server| server.id == id)
        .map(|server| server.user.clone())
}

/// Looks the server up at each connection: one added, or moved to `dev` by the hardening, is reachable at once.
/// The privileged channel runs `pupitred serve --privileged` under sudo, the password on its first line;
/// a server under the passwordless rule swallows that line, so it is always written, empty when none is held.
pub(crate) fn fleet_launcher(
    servers: SharedServers,
    config: PathBuf,
    ssh: PathBuf,
    sudo: SudoPasswords,
) -> Arc<dyn Launcher> {
    let users = servers.clone();
    let launcher = SshLauncher::new(ssh, move |id, purpose| {
        let server = servers
            .read()
            .ok()?
            .iter()
            .find(|server| server.id == id)
            .cloned()?;
        let mut target = server.target(&config);

        if purpose == Purpose::Privileged {
            target.remote = privileged_serve_as(&server.user);
        }

        Some(target)
    })
    .with_preamble(move |id, purpose| {
        let user = user_of(&users, id)?;

        (purpose == Purpose::Privileged && user != "root")
            .then(|| sudo.password_for(id).unwrap_or_default())
    });

    Arc::new(launcher)
}

/// The zoom the reader left, read before the first window so it opens at that size.
fn remembered_zoom(source: &Source) -> f32 {
    let folder = match source {
        Source::Own(folder) | Source::Electron(folder) => folder,
        Source::Demo => return 1.,
    };

    PreferencesStore::open(folder.join(PREFERENCES_FILE))
        .map(|file| file.read().zoom)
        .unwrap_or(1.)
}

/// `windowless`: a login start with something to hold wires everything and stays in the tray; a pending import
/// still opens the window, since only the owner can answer it.
pub fn start(plan: Plan, windowless: bool, cx: &mut App) {
    let memory = match &plan.source {
        Source::Own(folder) => Memory::open(folder),
        Source::Demo | Source::Electron(_) => Memory::for_the_run(),
    };

    cx.set_global(memory);
    Appearance::init(plan.system_locale, plan.forced_locale, cx);
    ui::scale::set(remembered_zoom(&plan.source), cx);

    let cleanup = plan.cleanup.clone();

    cx.on_app_quit(move |cx| {
        if cx.has_global::<Runtime>() {
            crate::runtime::mcp::shutdown(cx);
            Runtime::get(cx).client.close_all();
        }

        platform::close_all();

        if let Some(folder) = cleanup.clone() {
            let _ = std::fs::remove_dir_all(folder);
        }

        async {}
    })
    .detach();

    if windowless && plan.offer.is_none() {
        log::info!("start: in the background, no window");
        wire_runtime(&plan, cx);
        return;
    }

    open_window(cx, move |window, cx| {
        cx.new(|cx| Main::new(plan, window, cx))
    });
}

enum Stage {
    Import(Entity<ImportScreen>),
    Shell(Entity<Shell>),
}

/// The window's content: the import on a first launch, then the shell for good.
pub struct Main {
    stage: Stage,
    plan: Option<Plan>,
    _subscriptions: Vec<Subscription>,
}

impl Main {
    fn new(mut plan: Plan, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Appearance::watch(window, cx);

        let bounds = cx.observe_window_bounds(window, |_, window, cx| remember_bounds(window, cx));

        if let (Some(offer), Source::Own(folder)) = (plan.offer.take(), plan.source.clone()) {
            let screen = cx.new(|_| ImportScreen::new(offer, folder));
            let imported = cx.subscribe_in(&screen, window, |main, _, _: &Imported, window, cx| {
                main.enter_shell(window, cx);
            });

            return Self {
                stage: Stage::Import(screen),
                plan: Some(plan),
                _subscriptions: vec![bounds, imported],
            };
        }

        let root = shell(plan, window, cx);

        Self {
            stage: Stage::Shell(root),
            plan: None,
            _subscriptions: vec![bounds],
        }
    }

    /// The import may have brought a theme and a language: they are read again before the shell opens.
    fn enter_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(plan) = self.plan.take() {
            Appearance::init(plan.system_locale, plan.forced_locale, cx);
            Appearance::watch(window, cx);
            self.stage = Stage::Shell(shell(plan, window, cx));
            cx.notify();
        }
    }
}

impl Render for Main {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(later) = cx.try_global::<LaterImport>() {
            return AnyView::from(later.0.clone());
        }

        match &self.stage {
            Stage::Import(screen) => AnyView::from(screen.clone()),
            Stage::Shell(root) => AnyView::from(root.clone()),
        }
    }
}

/// The runtime and the stores, then the shell: in our own folder, the servers are read only now.
fn shell(plan: Plan, window: &mut Window, cx: &mut App) -> Entity<Shell> {
    wire_runtime(&plan, cx);

    let shell = cx.new(Shell::new);

    window.focus(&shell.read(cx).focus_handle(cx), cx);
    shell
}

/// Everything the app wires before its first window: the runtime, the stores and the services laid at boot.
/// A harness runs this very function, so it never drifts from the app.
pub(crate) fn wire_runtime(plan: &Plan, cx: &mut App) {
    let (fleet, store) = match &plan.source {
        Source::Own(folder) => own_servers(folder, plan),
        Source::Demo | Source::Electron(_) => (plan.fleet.clone(), None),
    };

    if let Ok(mut held) = plan.servers.write() {
        held.clone_from(&fleet.servers);
    }

    let (on_channel, channels) = wire();
    let held = plan.sudo.clone();
    let resting = Resting::default();
    let rests = resting.0.clone();
    let options = ClientOptions {
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        locale: Arc::new(|| spoken().code().to_owned()),
        on_channel,
        sudo_held: Arc::new(move |server| held.state(server).held),
        rests: Arc::new(move || rests.load(Ordering::SeqCst)),
        ..ClientOptions::default()
    };

    cx.set_global(resting);
    cx.set_global(plan.secrets.clone());
    cx.set_global(plan.sudo.clone());

    cx.set_global(Runtime {
        client: Arc::new(AgentClient::new(plan.launcher.clone(), options)),
        source: plan.source.clone(),
        ssh: plan.ssh.clone(),
        servers: plan.servers.clone(),
        platform: plan.platform.clone(),
        home: plan.home.clone(),
    });

    stores::init(
        Boot {
            fleet,
            store,
            channels,
        },
        cx,
    );

    follow_the_servers_area(cx);
    connections::provide(cx);
    provide_restores(cx);

    if plan.source != Source::Demo {
        delivery::install(cx);
        provide_updates(cx);
    }

    if matches!(plan.source, Source::Own(_)) {
        LocalAgents::resume(cx);
    }

    crate::os::follow_links(cx);
}

/// The servers area writes `servers.json`; the shell's list and every connection follow what it wrote.
fn follow_the_servers_area(cx: &mut App) {
    let area = ServersArea::get(cx);

    cx.subscribe(&area, |area, _: &ListChanged, cx| {
        let held = area.read(cx);
        let config = ServersConfig {
            active: held.active().map(str::to_owned),
            dismissed: Vec::new(),
            servers: held.servers().to_vec(),
        };
        let fleet = fleet_of(&config);

        Servers::get(cx).update(cx, |servers, cx| servers.replace(fleet, cx));
    })
    .detach();
}

fn remember_bounds(window: &Window, cx: &mut App) {
    if let WindowBounds::Windowed(bounds) = window.window_bounds() {
        remember(
            cx,
            [(
                WINDOW_KEY,
                json!({
                    "x": f32::from(bounds.origin.x),
                    "y": f32::from(bounds.origin.y),
                    "width": f32::from(bounds.size.width),
                    "height": f32::from(bounds.size.height),
                }),
            )],
        );
    }
}

fn own_servers(folder: &std::path::Path, plan: &Plan) -> (Fleet, Option<ServersStore>) {
    match open_servers(folder, &plan.home) {
        Ok((fleet, store)) => (fleet, Some(store)),
        Err(error) => {
            log::error!("{}: {error}", folder.display());
            (Fleet::default(), None)
        }
    }
}

const WINDOW_KEY: &str = "window";

/// Where the window was left last time, if that still fits a screen; otherwise centred.
fn remembered_bounds(cx: &App) -> Bounds<gpui::Pixels> {
    let held = recall(cx, WINDOW_KEY);
    let read = |key: &str| {
        held.as_ref()
            .and_then(|window| window.get(key))
            .and_then(serde_json::Value::as_f64)
            .map(|value| value as f32)
    };

    match (read("x"), read("y"), read("width"), read("height")) {
        (Some(x), Some(y), Some(width), Some(height)) if width >= 940. && height >= 560. => {
            Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
        }
        _ => Bounds::centered(None, size(px(1280.), px(840.)), cx),
    }
}

/// "Pupitre", or "Pupitre (essai)" for a trial identity, so it is never taken for the installed app beside it.
pub fn app_title(cx: &App) -> &'static str {
    let words = &crate::i18n::t(cx).menu;
    let trial = cx.has_global::<Runtime>() && Runtime::is_trial(cx);

    if trial { words.app_trial } else { words.app }
}

pub fn open_window<V: Render + 'static>(
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(remembered_bounds(cx))),
        titlebar: Some(TitlebarOptions {
            title: Some(app_title(cx).into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(16.), px(14.))),
        }),
        window_min_size: Some(size(px(940.), px(560.))),
        app_owns_titlebar_drag: true,
        ..WindowOptions::default()
    };

    let opened = cx.open_window(options, |window, cx| {
        ui::scale::adopt(window, cx);

        let view = build(window, cx);

        cx.new(|cx| gpui_base::Root::new(view, window, cx))
    });

    if let Err(error) = opened {
        log::error!("the window did not open: {error:#}");
    }
}

#[cfg(test)]
mod tests {
    use contract::compat::{Compatibility, compatibility};
    use gpui::TestAppContext;
    use platform::{Origins, is_local};

    use super::*;

    #[gpui::test]
    fn a_harness_plan_names_no_host_beyond_this_computer(cx: &mut TestAppContext) {
        let root = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let folder = root.path().join("app");
        let local = "http://127.0.0.1:9";
        let platform = PlatformAddress {
            packaged: false,
            origins: Origins {
                app: local.to_owned(),
                dev_tunnel: local.to_owned(),
                dev_console: local.to_owned(),
            },
            asked: Some(local.to_owned()),
            asked_for_agent: Some(local.to_owned()),
        };

        std::fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));

        let plan = Plan::for_harness(
            folder,
            root.path().join("home"),
            PathBuf::from("ssh"),
            Secrets::for_tests(),
            platform,
        );

        cx.update(|cx| {
            crate::testing::app(Locale::En, cx);
            wire_runtime(&plan, cx);

            let address = &Runtime::get(cx).platform;
            let named = [
                address.platform_url(),
                address.agent_platform_url(),
                address.origins.app.clone(),
                address.origins.dev_tunnel.clone(),
                address.origins.dev_console.clone(),
            ];

            for url in named {
                assert!(is_local(&url), "{url} leaves this computer");
            }
        });
    }

    #[gpui::test]
    fn a_harness_plan_touches_no_path_outside_its_folder_and_its_home(cx: &mut TestAppContext) {
        let root = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let (folder, home) = (root.path().join("app"), root.path().join("home"));

        std::fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
        std::fs::create_dir_all(&home).unwrap_or_else(|error| panic!("{error}"));

        let plan = Plan::for_harness(
            folder.clone(),
            home.clone(),
            PathBuf::from("ssh"),
            Secrets::for_tests(),
            platform_address(),
        );

        cx.update(|cx| {
            crate::testing::app(Locale::En, cx);
            wire_runtime(&plan, cx);
            crate::views::settings::ssh::SshSettings::get(cx);
            ServersArea::get(cx);
            crate::views::project::share::ssh_share(cx);

            assert_eq!(Runtime::home(cx), home);
            assert_eq!(Runtime::data_folder(cx), Some(folder.clone()));
            assert!(crate::views::settings::ssh::user_ssh_config(cx).starts_with(&home));
            assert!(crate::views::import::later_import(cx).is_none());
        });
        crate::testing::settle(&cx.executor());

        let made: Vec<_> = std::fs::read_dir(root.path())
            .unwrap_or_else(|error| panic!("{error}"))
            .flatten()
            .map(|entry| entry.path())
            .collect();

        assert!(
            made.iter().all(|path| *path == folder || *path == home),
            "{made:?}"
        );
    }

    #[test]
    fn the_version_hello_says_is_accepted_by_the_agents_of_its_generation() {
        for agent in ["2.7.0", "3.0.0"] {
            assert_eq!(
                compatibility(env!("CARGO_PKG_VERSION"), agent),
                Compatibility::Ok,
                "against agent {agent}"
            );
        }
    }
}
