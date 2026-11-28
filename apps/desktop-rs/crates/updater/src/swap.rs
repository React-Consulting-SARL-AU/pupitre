use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use flate2::read::GzDecoder;

use crate::guard::LaunchGuard;

fn sibling(current: &Path, tag: &str) -> io::Result<PathBuf> {
    let name = current
        .file_name()
        .ok_or_else(|| io::Error::other("the running app has no file name"))?
        .to_string_lossy();
    let parent = current
        .parent()
        .ok_or_else(|| io::Error::other("the running app has no folder"))?;

    Ok(parent.join(format!(".{name}.{tag}")))
}

fn clear(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Unpacks beside the running app, on the same volume, so the swap is two renames; `tar` refuses `..` entries.
pub fn unpack_beside(archive: &Path, current: &Path) -> io::Result<PathBuf> {
    let staging = sibling(current, "incoming")?;
    let name = current
        .file_name()
        .ok_or_else(|| io::Error::other("the running app has no file name"))?;

    clear(&staging)?;
    fs::create_dir_all(&staging)?;
    tar::Archive::new(GzDecoder::new(fs::File::open(archive)?)).unpack(&staging)?;

    let unpacked = staging.join(name);

    if !unpacked.exists() {
        clear(&staging)?;
        return Err(io::Error::other(
            "the archive does not hold the app under its own name",
        ));
    }

    Ok(unpacked)
}

/// A single-file app (an AppImage) is copied beside the running one, executable, ready to be renamed over it.
#[cfg(unix)]
pub fn stage_beside(file: &Path, current: &Path) -> io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;

    let staged = sibling(current, "incoming")?;

    clear(&staged)?;
    fs::copy(file, &staged)?;
    fs::set_permissions(&staged, fs::Permissions::from_mode(0o755))?;

    Ok(staged)
}

/// The previous version stays beside the new one until the guard confirms a healthy start.
pub fn swap_in(
    incoming: &Path,
    current: &Path,
    version: &str,
    guard: &LaunchGuard,
) -> io::Result<PathBuf> {
    let previous = sibling(current, "previous")?;

    clear(&previous)?;
    fs::rename(current, &previous)?;

    if let Err(error) = fs::rename(incoming, current) {
        fs::rename(&previous, current)?;
        return Err(error);
    }

    guard.arm(version, &previous)?;
    clear(&sibling(current, "incoming")?)?;

    Ok(previous)
}

/// Puts the previous version back; the refused one is kept aside for a bug report, then replaced next time.
pub fn roll_back(previous: &Path, current: &Path) -> io::Result<()> {
    let refused = sibling(current, "refused")?;

    clear(&refused)?;
    fs::rename(current, &refused)?;
    fs::rename(previous, current)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard::StartVerdict;

    fn app(folder: &Path, version: &str) -> PathBuf {
        let bundle = folder.join("Pupitre.app");

        fs::create_dir_all(bundle.join("Contents")).expect("bundle");
        fs::write(bundle.join("Contents/version"), version).expect("version");

        bundle
    }

    fn version_of(bundle: &Path) -> String {
        fs::read_to_string(bundle.join("Contents/version")).unwrap_or_default()
    }

    fn archive_of(bundle: &Path, into: &Path) -> PathBuf {
        let path = into.join("update.tar.gz");
        let gz = flate2::write::GzEncoder::new(
            fs::File::create(&path).expect("archive"),
            flate2::Compression::fast(),
        );
        let mut builder = tar::Builder::new(gz);

        builder
            .append_dir_all("Pupitre.app", bundle)
            .expect("append");
        builder.into_inner().expect("tar").finish().expect("gz");

        path
    }

    #[test]
    fn an_update_swaps_in_and_a_failed_start_rolls_back() {
        let build = tempfile::tempdir().expect("build");
        let installed = tempfile::tempdir().expect("installed");
        let archive = archive_of(&app(build.path(), "3.0.0"), build.path());
        let current = app(installed.path(), "2.7.0");
        let guard = LaunchGuard::new(installed.path().join("pending.json"));

        let incoming = unpack_beside(&archive, &current).expect("unpack");
        let previous = swap_in(&incoming, &current, "3.0.0", &guard).expect("swap");

        assert_eq!(version_of(&current), "3.0.0");
        assert_eq!(version_of(&previous), "2.7.0");
        assert_eq!(guard.on_start("3.0.0").ok(), Some(StartVerdict::Trial));
        assert_eq!(
            guard.on_start("3.0.0").ok(),
            Some(StartVerdict::RollBack {
                previous: previous.clone()
            })
        );

        roll_back(&previous, &current).expect("roll back");

        assert_eq!(version_of(&current), "2.7.0");
        assert_eq!(
            guard.on_start("2.7.0").ok(),
            Some(StartVerdict::RolledBack {
                refused: "3.0.0".into()
            })
        );
    }

    #[test]
    fn an_archive_without_the_app_is_refused() {
        let build = tempfile::tempdir().expect("build");
        let installed = tempfile::tempdir().expect("installed");
        let other = build.path().join("Other.app");
        fs::create_dir_all(&other).expect("other");

        let path = build.path().join("update.tar.gz");
        let gz = flate2::write::GzEncoder::new(
            fs::File::create(&path).expect("archive"),
            flate2::Compression::fast(),
        );
        let mut builder = tar::Builder::new(gz);
        builder.append_dir_all("Other.app", &other).expect("append");
        builder.into_inner().expect("tar").finish().expect("gz");

        let current = app(installed.path(), "2.7.0");

        assert!(unpack_beside(&path, &current).is_err());
        assert_eq!(version_of(&current), "2.7.0");
    }

    #[test]
    fn a_failed_swap_leaves_the_running_version_in_place() {
        let installed = tempfile::tempdir().expect("installed");
        let current = app(installed.path(), "2.7.0");
        let guard = LaunchGuard::new(installed.path().join("pending.json"));

        assert!(
            swap_in(
                &installed.path().join("missing.app"),
                &current,
                "3.0.0",
                &guard
            )
            .is_err()
        );
        assert_eq!(version_of(&current), "2.7.0");
        assert_eq!(guard.on_start("2.7.0").ok(), Some(StartVerdict::Normal));
    }
}
