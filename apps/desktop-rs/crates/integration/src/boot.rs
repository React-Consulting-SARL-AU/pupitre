use std::io;
use std::path::{Path, PathBuf};
use std::time::Instant;

use system::{
    BackgroundLaunch, BackgroundNeeds, InstanceLock, Platform, Primary, deep_link_argument,
    starts_in_background,
};
use updater::{
    AfterExit, BuildConfig, CHECK_EVERY, Installed, LaunchGuard, ProcessLauncher, Relaunch, Reopen,
    StartVerdict, UpdatePlan, roll_back, update_plan,
};

pub const INSTANCE_FILE: &str = "instance.sock";

pub const PENDING_UPDATE_FILE: &str = "update-pending.json";

pub struct BootContext {
    pub argv: Vec<String>,
    /// The app's own data folder: the instance lock and the pending update live there.
    pub data_dir: PathBuf,
    pub version: String,
    pub platform: Platform,
    pub installed: Installed,
    /// The bundle or AppImage this process runs from; `None` from a development folder.
    pub app_path: Option<PathBuf>,
    /// macOS says whether its login item opened the app; elsewhere `--background` says it.
    pub opened_at_login: bool,
    pub build: BuildConfig,
}

/// What a rollback does to this machine; the real one renames bundles and starts a process.
pub trait BootEffects {
    fn restore(&self, previous: &Path, current: &Path) -> io::Result<()>;

    fn relaunch(&self, app: &Path) -> Result<(), String>;
}

pub struct SystemBootEffects {
    pub reopen: Reopen,
}

impl BootEffects for SystemBootEffects {
    fn restore(&self, previous: &Path, current: &Path) -> io::Result<()> {
        roll_back(previous, current)
    }

    fn relaunch(&self, app: &Path) -> Result<(), String> {
        AfterExit {
            launcher: ProcessLauncher,
            pid: std::process::id(),
            reopen: self.reopen,
        }
        .relaunch(app)
    }
}

pub enum Boot {
    /// The running instance took the arguments: this process ends now.
    Forwarded,
    /// The new version never confirmed a start: the previous one is back and starting, this process ends now.
    RolledBack,
    Started(Box<Session>),
}

pub struct Session {
    pub instance: Primary,
    pub plan: UpdatePlan,
    /// The link this launch was given, opened once the window or the tray is up.
    pub link: Option<String>,
    pub in_background: bool,
    /// A version that failed and was undone, said once to the owner.
    pub refused_version: Option<String>,
    guard: LaunchGuard,
    trial: bool,
}

impl Session {
    /// A first window on screen is what makes a new version keep its place.
    pub fn window_shown(&mut self) -> io::Result<()> {
        if self.trial {
            self.guard.confirm()?;
            self.trial = false;
        }

        Ok(())
    }

    pub fn on_trial(&self) -> bool {
        self.trial
    }

    pub fn update_due(&self, last_check: Option<Instant>, now: Instant) -> bool {
        matches!(self.plan, UpdatePlan::On { .. })
            && last_check.is_none_or(|last| now.duration_since(last) >= CHECK_EVERY)
    }
}

/// Single instance, then the rollback check, then the update plan and the background decision.
pub fn boot(
    context: BootContext,
    needs: &BackgroundNeeds,
    effects: &dyn BootEffects,
) -> io::Result<Boot> {
    let instance = match InstanceLock::claim(context.data_dir.join(INSTANCE_FILE), &context.argv)? {
        InstanceLock::Forwarded => return Ok(Boot::Forwarded),
        InstanceLock::Primary(primary) => primary,
    };

    let guard = LaunchGuard::new(context.data_dir.join(PENDING_UPDATE_FILE));
    let mut refused_version = None;
    let mut trial = false;

    match guard.on_start(&context.version)? {
        StartVerdict::Normal => {}
        StartVerdict::Trial => trial = true,
        StartVerdict::RolledBack { refused } => refused_version = Some(refused),
        StartVerdict::RollBack { previous } => match &context.app_path {
            Some(current) => {
                drop(instance);
                effects.restore(&previous, current)?;
                effects.relaunch(current).map_err(io::Error::other)?;

                return Ok(Boot::RolledBack);
            }
            None => guard.confirm()?,
        },
    }

    let launch = BackgroundLaunch {
        platform: context.platform,
        argv: &context.argv,
        opened_at_login: context.opened_at_login,
    };

    Ok(Boot::Started(Box::new(Session {
        instance,
        plan: update_plan(context.installed, &context.build),
        link: deep_link_argument(&context.argv).map(str::to_owned),
        in_background: starts_in_background(&launch, needs),
        refused_version,
        guard,
        trial,
    })))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::Duration;

    use system::BACKGROUND_ARGUMENT;

    use super::*;

    #[derive(Default)]
    struct Recorded {
        restored: RefCell<Vec<(PathBuf, PathBuf)>>,
        relaunched: RefCell<Vec<PathBuf>>,
    }

    impl BootEffects for Recorded {
        fn restore(&self, previous: &Path, current: &Path) -> io::Result<()> {
            self.restored
                .borrow_mut()
                .push((previous.to_owned(), current.to_owned()));
            Ok(())
        }

        fn relaunch(&self, app: &Path) -> Result<(), String> {
            self.relaunched.borrow_mut().push(app.to_owned());
            Ok(())
        }
    }

    fn context(folder: &Path, version: &str, argv: &[&str]) -> BootContext {
        BootContext {
            argv: argv.iter().map(|arg| (*arg).to_owned()).collect(),
            data_dir: folder.to_owned(),
            version: version.to_owned(),
            platform: Platform::MacOs,
            installed: Installed::MacBundle,
            app_path: Some(PathBuf::from("/Applications/Pupitre.app")),
            opened_at_login: false,
            build: BuildConfig::default(),
        }
    }

    fn idle() -> BackgroundNeeds {
        BackgroundNeeds {
            agents_listening: false,
            kept_forwards: 0,
        }
    }

    fn started(boot: io::Result<Boot>) -> Box<Session> {
        match boot {
            Ok(Boot::Started(session)) => session,
            _ => panic!("the app should have started"),
        }
    }

    #[test]
    fn a_second_launch_hands_over_and_ends() {
        let folder = tempfile::tempdir().expect("tempdir");
        let effects = Recorded::default();
        let first = started(boot(
            context(folder.path(), "3.0.0", &[]),
            &idle(),
            &effects,
        ));

        let second = boot(
            context(folder.path(), "3.0.0", &["pupitre://server/srv_1"]),
            &idle(),
            &effects,
        );

        assert!(matches!(second, Ok(Boot::Forwarded)));
        assert_eq!(
            first.instance.next().ok().and_then(|arrival| arrival.link),
            Some("pupitre://server/srv_1".to_owned())
        );
    }

    #[test]
    fn a_new_version_is_on_trial_until_its_window_shows() {
        let folder = tempfile::tempdir().expect("tempdir");
        let effects = Recorded::default();
        LaunchGuard::new(folder.path().join(PENDING_UPDATE_FILE))
            .arm("3.0.0", Path::new("/Applications/.Pupitre.app.previous"))
            .expect("arm");

        let mut session = started(boot(
            context(folder.path(), "3.0.0", &[]),
            &idle(),
            &effects,
        ));

        assert!(session.on_trial());
        session.window_shown().expect("confirm");
        assert!(!session.on_trial());
        assert!(!folder.path().join(PENDING_UPDATE_FILE).exists());
    }

    #[test]
    fn a_new_version_that_never_showed_a_window_is_rolled_back() {
        let folder = tempfile::tempdir().expect("tempdir");
        let effects = Recorded::default();
        let previous = PathBuf::from("/Applications/.Pupitre.app.previous");
        LaunchGuard::new(folder.path().join(PENDING_UPDATE_FILE))
            .arm("3.0.0", &previous)
            .expect("arm");

        drop(started(boot(
            context(folder.path(), "3.0.0", &[]),
            &idle(),
            &effects,
        )));
        let second = boot(context(folder.path(), "3.0.0", &[]), &idle(), &effects);

        assert!(matches!(second, Ok(Boot::RolledBack)));
        assert_eq!(
            effects.restored.borrow().as_slice(),
            [(previous, PathBuf::from("/Applications/Pupitre.app"))]
        );
        assert_eq!(
            effects.relaunched.borrow().as_slice(),
            [PathBuf::from("/Applications/Pupitre.app")]
        );

        let restored = started(boot(
            context(folder.path(), "2.7.0", &[]),
            &idle(),
            &effects,
        ));
        assert_eq!(restored.refused_version.as_deref(), Some("3.0.0"));
    }

    #[test]
    fn a_login_launch_with_something_to_hold_stays_in_the_background() {
        let folder = tempfile::tempdir().expect("tempdir");
        let holding = BackgroundNeeds {
            agents_listening: true,
            kept_forwards: 0,
        };
        let mut login = context(folder.path(), "3.0.0", &[BACKGROUND_ARGUMENT]);
        login.platform = Platform::Windows;

        let session = started(boot(login, &holding, &Recorded::default()));

        assert!(session.in_background);
    }

    #[test]
    fn the_launch_link_is_kept_for_the_window() {
        let folder = tempfile::tempdir().expect("tempdir");
        let session = started(boot(
            context(
                folder.path(),
                "3.0.0",
                &["--x", "pupitre://project/srv_1/shop"],
            ),
            &idle(),
            &Recorded::default(),
        ));

        assert_eq!(
            session.link.as_deref(),
            Some("pupitre://project/srv_1/shop")
        );
    }

    #[test]
    fn an_unconfigured_build_never_looks_for_updates() {
        let folder = tempfile::tempdir().expect("tempdir");
        let session = started(boot(
            context(folder.path(), "3.0.0", &[]),
            &idle(),
            &Recorded::default(),
        ));

        assert!(matches!(session.plan, UpdatePlan::Off(_)));
        assert!(!session.update_due(None, Instant::now()));
    }

    #[test]
    fn updates_are_due_at_start_then_every_four_hours() {
        let folder = tempfile::tempdir().expect("tempdir");
        let mut configured = context(folder.path(), "3.0.0", &[]);
        configured.build = BuildConfig {
            downloads_url: Some("https://downloads.test"),
            channel: None,
            public_key: Some("hs05klwUQPR+pNnh7lVme+DKN5SUNC3+OGKrEBTOr48="),
        };

        let session = started(boot(configured, &idle(), &Recorded::default()));
        let now = Instant::now();

        assert!(session.update_due(None, now));
        assert!(!session.update_due(Some(now), now + Duration::from_secs(60)));
        assert!(session.update_due(Some(now), now + CHECK_EVERY));
    }

    #[test]
    fn a_development_run_clears_a_rollback_it_cannot_perform() {
        let folder = tempfile::tempdir().expect("tempdir");
        let effects = Recorded::default();
        let guard = LaunchGuard::new(folder.path().join(PENDING_UPDATE_FILE));
        guard.arm("3.0.0", Path::new("/old")).expect("arm");
        guard.on_start("3.0.0").expect("trial");

        let mut development = context(folder.path(), "3.0.0", &[]);
        development.app_path = None;

        drop(started(boot(development, &idle(), &effects)));

        assert!(effects.restored.borrow().is_empty());
        assert!(!folder.path().join(PENDING_UPDATE_FILE).exists());
    }
}
