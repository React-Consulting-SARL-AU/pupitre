use std::path::{Path, PathBuf};

use updater::{
    AfterExit, Downloader, Installed, Installer, LaunchGuard, MacInstaller, ProcessLauncher,
    Reopen, Target, UpdatePlan, Updater, UpdaterConfig, UreqHttp, WindowsInstaller,
};

use crate::boot::PENDING_UPDATE_FILE;

pub const STAGING_FOLDER: &str = "updates";

pub type AppUpdater = Updater<Downloader<UreqHttp>, Box<dyn Installer + Send>>;

/// The system and chip names the release feed uses (`DESKTOP_SYSTEMS`, `DESKTOP_ARCHITECTURES`).
pub fn this_target() -> Target {
    let os = if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };

    Target {
        os: os.to_owned(),
        arch: arch.to_owned(),
    }
}

fn installer_for(
    installed: Installed,
    app: &Path,
    data_dir: &Path,
) -> Option<Box<dyn Installer + Send>> {
    let pid = std::process::id();
    let guard = || LaunchGuard::new(data_dir.join(PENDING_UPDATE_FILE));

    match installed {
        Installed::MacBundle => Some(Box::new(MacInstaller {
            bundle: app.to_owned(),
            guard: guard(),
            relauncher: AfterExit {
                launcher: ProcessLauncher,
                pid,
                reopen: Reopen::MacBundle,
            },
        })),
        #[cfg(unix)]
        Installed::AppImage => Some(Box::new(updater::AppImageInstaller {
            appimage: app.to_owned(),
            guard: guard(),
            relauncher: AfterExit {
                launcher: ProcessLauncher,
                pid,
                reopen: Reopen::Exec,
            },
        })),
        Installed::WindowsInstaller => Some(Box::new(WindowsInstaller {
            launcher: ProcessLauncher,
            pid,
            app: app.to_owned(),
        })),
        _ => None,
    }
}

/// `None` when this build does not update itself: a development run, a `.deb`, or no feed or key built in.
pub fn app_updater(
    plan: &UpdatePlan,
    installed: Installed,
    app_path: Option<&Path>,
    data_dir: &Path,
    current: &str,
) -> Option<AppUpdater> {
    let UpdatePlan::On {
        channel,
        downloads_url,
        key,
    } = plan
    else {
        return None;
    };
    let installer = installer_for(installed, app_path?, data_dir)?;
    let staging: PathBuf = data_dir.join(STAGING_FOLDER);

    std::fs::create_dir_all(&staging).ok()?;

    let config = UpdaterConfig {
        downloads_url: (*downloads_url).to_owned(),
        channel: (*channel).to_owned(),
        key: key.as_ref().clone(),
        current: current.to_owned(),
        target: this_target(),
        staging,
    };

    Some(Updater::new(
        config,
        Downloader::new(UreqHttp::new()),
        installer,
    ))
}

#[cfg(test)]
mod tests {
    use updater::{BuildConfig, update_plan};

    use super::*;

    fn plan(installed: Installed) -> UpdatePlan {
        update_plan(
            installed,
            &BuildConfig {
                downloads_url: Some("https://downloads.test"),
                channel: Some("beta"),
                public_key: Some("hs05klwUQPR+pNnh7lVme+DKN5SUNC3+OGKrEBTOr48="),
            },
        )
    }

    #[test]
    fn an_installed_build_gets_an_updater_with_its_staging_folder() {
        let folder = tempfile::tempdir().expect("tempdir");
        let app = Path::new("/Applications/Pupitre.app");

        let updater = app_updater(
            &plan(Installed::MacBundle),
            Installed::MacBundle,
            Some(app),
            folder.path(),
            "3.0.0",
        );

        assert!(updater.is_some());
        assert!(folder.path().join(STAGING_FOLDER).is_dir());
    }

    #[test]
    fn development_runs_and_debs_get_none() {
        let folder = tempfile::tempdir().expect("tempdir");
        let app = Path::new("/usr/bin/pupitre");

        assert!(
            app_updater(
                &plan(Installed::Deb),
                Installed::Deb,
                Some(app),
                folder.path(),
                "3.0.0"
            )
            .is_none()
        );
        assert!(
            app_updater(
                &plan(Installed::MacBundle),
                Installed::MacBundle,
                None,
                folder.path(),
                "3.0.0"
            )
            .is_none()
        );
        assert!(
            app_updater(
                &plan(Installed::Development),
                Installed::Development,
                Some(app),
                folder.path(),
                "3.0.0"
            )
            .is_none()
        );
    }

    #[test]
    fn this_target_names_the_feed_system() {
        let target = this_target();

        assert!(["macos", "windows", "linux"].contains(&target.os.as_str()));
        assert!(["arm64", "x64"].contains(&target.arch.as_str()));
    }
}
