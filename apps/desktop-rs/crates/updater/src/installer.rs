use std::path::PathBuf;

use crate::guard::LaunchGuard;
use crate::run::{Installer, VerifiedUpdate};
#[cfg(unix)]
use crate::swap::stage_beside;
use crate::swap::{swap_in, unpack_beside};

/// Starts the app at its path once this process is gone; the real one is `open -n` on macOS.
pub trait Relaunch {
    fn relaunch(&self, app: &std::path::Path) -> Result<(), String>;
}

/// Swaps a `.app` from the update archive in place of the running bundle, then relaunches it.
pub struct MacInstaller<R: Relaunch> {
    pub bundle: PathBuf,
    pub guard: LaunchGuard,
    pub relauncher: R,
}

impl<R: Relaunch> Installer for MacInstaller<R> {
    fn apply(&self, update: &VerifiedUpdate) -> Result<(), String> {
        let incoming =
            unpack_beside(&update.file, &self.bundle).map_err(|error| error.to_string())?;

        swap_in(&incoming, &self.bundle, &update.version, &self.guard)
            .map_err(|error| error.to_string())?;

        self.relauncher.relaunch(&self.bundle)
    }
}

/// Renames the verified AppImage over the one `$APPIMAGE` names, then relaunches it.
#[cfg(unix)]
pub struct AppImageInstaller<R: Relaunch> {
    pub appimage: PathBuf,
    pub guard: LaunchGuard,
    pub relauncher: R,
}

#[cfg(unix)]
impl<R: Relaunch> Installer for AppImageInstaller<R> {
    fn apply(&self, update: &VerifiedUpdate) -> Result<(), String> {
        let staged =
            stage_beside(&update.file, &self.appimage).map_err(|error| error.to_string())?;

        swap_in(&staged, &self.appimage, &update.version, &self.guard)
            .map_err(|error| error.to_string())?;

        self.relauncher.relaunch(&self.appimage)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::fs;
    use std::path::Path;

    use super::*;
    use crate::guard::StartVerdict;

    #[derive(Default)]
    struct Recorded(RefCell<Vec<PathBuf>>);

    impl Relaunch for &Recorded {
        fn relaunch(&self, app: &Path) -> Result<(), String> {
            self.0.borrow_mut().push(app.to_owned());
            Ok(())
        }
    }

    fn bundle(folder: &Path, version: &str) -> PathBuf {
        let app = folder.join("Pupitre.app");

        fs::create_dir_all(app.join("Contents")).expect("bundle");
        fs::write(app.join("Contents/version"), version).expect("version");

        app
    }

    fn archive(app: &Path, into: &Path) -> PathBuf {
        let path = into.join("Pupitre-3.0.0-universal.app.tar.gz");
        let file = fs::File::create(&path).expect("archive");
        let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
            file,
            flate2::Compression::fast(),
        ));

        builder.append_dir_all("Pupitre.app", app).expect("append");
        builder.into_inner().expect("tar").finish().expect("gz");

        path
    }

    #[test]
    fn the_new_bundle_replaces_the_running_one_and_relaunches() {
        let build = tempfile::tempdir().expect("build");
        let installed = tempfile::tempdir().expect("installed");
        let file = archive(&bundle(build.path(), "3.0.0"), build.path());
        let running = bundle(installed.path(), "2.7.0");
        let relaunched = Recorded::default();
        let installer = MacInstaller {
            bundle: running.clone(),
            guard: LaunchGuard::new(installed.path().join("pending.json")),
            relauncher: &relaunched,
        };
        let update = VerifiedUpdate {
            version: "3.0.0".into(),
            file,
            format: "tar.gz".into(),
            sha256: String::new(),
        };

        installer.apply(&update).expect("apply");

        assert_eq!(
            fs::read_to_string(running.join("Contents/version"))
                .ok()
                .as_deref(),
            Some("3.0.0")
        );
        assert_eq!(relaunched.0.borrow().as_slice(), [running]);
        assert_eq!(
            installer.guard.on_start("3.0.0").ok(),
            Some(StartVerdict::Trial)
        );
    }

    #[test]
    fn a_broken_archive_changes_nothing_and_does_not_relaunch() {
        let installed = tempfile::tempdir().expect("installed");
        let running = bundle(installed.path(), "2.7.0");
        let broken = installed.path().join("broken.tar.gz");
        fs::write(&broken, b"not gzip").expect("broken");
        let relaunched = Recorded::default();
        let installer = MacInstaller {
            bundle: running.clone(),
            guard: LaunchGuard::new(installed.path().join("pending.json")),
            relauncher: &relaunched,
        };
        let update = VerifiedUpdate {
            version: "3.0.0".into(),
            file: broken,
            format: "tar.gz".into(),
            sha256: String::new(),
        };

        assert!(installer.apply(&update).is_err());
        assert_eq!(
            fs::read_to_string(running.join("Contents/version"))
                .ok()
                .as_deref(),
            Some("2.7.0")
        );
        assert!(relaunched.0.borrow().is_empty());
        assert_eq!(
            installer.guard.on_start("2.7.0").ok(),
            Some(StartVerdict::Normal)
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_appimage_is_renamed_over_the_running_one_executable() {
        use std::os::unix::fs::PermissionsExt;

        let downloads = tempfile::tempdir().expect("downloads");
        let installed = tempfile::tempdir().expect("installed");
        let verified = downloads.path().join("Pupitre-3.0.0-x64.AppImage");
        let running = installed.path().join("Pupitre.AppImage");
        fs::write(&verified, b"3.0.0").expect("verified");
        fs::write(&running, b"2.7.0").expect("running");
        let relaunched = Recorded::default();
        let installer = AppImageInstaller {
            appimage: running.clone(),
            guard: LaunchGuard::new(installed.path().join("pending.json")),
            relauncher: &relaunched,
        };
        let update = VerifiedUpdate {
            version: "3.0.0".into(),
            file: verified,
            format: "AppImage".into(),
            sha256: String::new(),
        };

        installer.apply(&update).expect("apply");

        let mode = fs::metadata(&running)
            .map(|meta| meta.permissions().mode() & 0o777)
            .ok();

        assert_eq!(fs::read(&running).ok(), Some(b"3.0.0".to_vec()));
        assert_eq!(mode, Some(0o755));
        assert_eq!(relaunched.0.borrow().as_slice(), [running]);
        assert_eq!(
            installer.guard.on_start("3.0.0").ok(),
            Some(StartVerdict::Trial)
        );
    }
}
