use std::borrow::Cow;

use gpui::{App, AssetSource, Result, SharedString};

macro_rules! embedded {
    ($($path:literal),* $(,)?) => {
        &[$(($path, include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/", $path)))),*]
    };
}

const FILES: &[(&str, &[u8])] = embedded![
    "agents/claude.svg",
    "agents/codex.svg",
    "agents/copilot.svg",
    "agents/cursor.svg",
    "agents/gemini.svg",
    "agents/opencode.svg",
    "brand/glyph.svg",
    "brand/square.svg",
    "icons/activity.svg",
    "icons/archive.svg",
    "icons/archive-restore.svg",
    "icons/arrow-down.svg",
    "icons/arrow-down-to-line.svg",
    "icons/arrow-left.svg",
    "icons/arrow-left-right.svg",
    "icons/arrow-right.svg",
    "icons/arrow-right-left.svg",
    "icons/arrow-up.svg",
    "icons/arrow-up-from-line.svg",
    "icons/book-open.svg",
    "icons/bot.svg",
    "icons/box.svg",
    "icons/boxes.svg",
    "icons/braces.svg",
    "icons/cable.svg",
    "icons/case-sensitive.svg",
    "icons/check.svg",
    "icons/chevron-down.svg",
    "icons/chevron-left.svg",
    "icons/chevron-right.svg",
    "icons/chevron-up.svg",
    "icons/chevrons-up-down.svg",
    "icons/circle-check.svg",
    "icons/circle-help.svg",
    "icons/circle-slash.svg",
    "icons/clipboard-copy.svg",
    "icons/clipboard-paste.svg",
    "icons/clock.svg",
    "icons/cloud.svg",
    "icons/cloud-cog.svg",
    "icons/copy.svg",
    "icons/cpu.svg",
    "icons/database.svg",
    "icons/database-backup.svg",
    "icons/dices.svg",
    "icons/download.svg",
    "icons/ellipsis.svg",
    "icons/eraser.svg",
    "icons/ethernet-port.svg",
    "icons/external-link.svg",
    "icons/eye.svg",
    "icons/eye-off.svg",
    "icons/file.svg",
    "icons/file-cog.svg",
    "icons/file-diff.svg",
    "icons/file-key-2.svg",
    "icons/file-plus.svg",
    "icons/file-question-mark.svg",
    "icons/file-text.svg",
    "icons/file-x.svg",
    "icons/files.svg",
    "icons/folder.svg",
    "icons/folder-code.svg",
    "icons/folder-git-2.svg",
    "icons/folder-open.svg",
    "icons/folder-plus.svg",
    "icons/git-branch.svg",
    "icons/git-branch-plus.svg",
    "icons/hard-drive.svg",
    "icons/hard-drive-download.svg",
    "icons/hard-drive-upload.svg",
    "icons/history.svg",
    "icons/info.svg",
    "icons/key-round.svg",
    "icons/laptop.svg",
    "icons/layers.svg",
    "icons/layout-dashboard.svg",
    "icons/layout-grid.svg",
    "icons/link.svg",
    "icons/link-2.svg",
    "icons/list.svg",
    "icons/lock.svg",
    "icons/lock-open.svg",
    "icons/log-in.svg",
    "icons/log-out.svg",
    "icons/mail.svg",
    "icons/memory-stick.svg",
    "icons/minus.svg",
    "icons/monitor.svg",
    "icons/octagon-alert.svg",
    "icons/octagon-x.svg",
    "icons/package.svg",
    "icons/pause.svg",
    "icons/pencil.svg",
    "icons/pencil-line.svg",
    "icons/pin.svg",
    "icons/play.svg",
    "icons/plug-zap.svg",
    "icons/plus.svg",
    "icons/power.svg",
    "icons/refresh-cw.svg",
    "icons/regex.svg",
    "icons/replace.svg",
    "icons/replace-all.svg",
    "icons/rotate-ccw.svg",
    "icons/rotate-cw.svg",
    "icons/route.svg",
    "icons/save.svg",
    "icons/scale.svg",
    "icons/scan-search.svg",
    "icons/scroll-text.svg",
    "icons/search.svg",
    "icons/search-x.svg",
    "icons/server.svg",
    "icons/settings.svg",
    "icons/settings-2.svg",
    "icons/shield-alert.svg",
    "icons/shield-check.svg",
    "icons/sparkles.svg",
    "icons/square.svg",
    "icons/square-dashed-text.svg",
    "icons/square-terminal.svg",
    "icons/trash-2.svg",
    "icons/triangle-alert.svg",
    "icons/type.svg",
    "icons/undo-2.svg",
    "icons/unplug.svg",
    "icons/upload.svg",
    "icons/users.svg",
    "icons/wand-sparkles.svg",
    "icons/whole-word.svg",
    "icons/wrench.svg",
    "icons/x.svg",
    "shapes/empty.svg",
    "shapes/filled.svg",
    "shapes/ringed.svg",
    "shapes/spinner.svg",
    "shapes/struck.svg",
];

/// Everything the app draws ships inside the binary: it renders the same offline.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let logo = path
            .strip_prefix(LOGO_FOLDER)
            .and_then(|file| file.strip_suffix(".svg"))
            .and_then(logo);

        Ok(FILES
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, bytes)| *bytes)
            .or(logo.map(|(bytes, _)| bytes))
            .map(Cow::Borrowed))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let files = FILES.iter().map(|(name, _)| SharedString::from(*name));
        let logos = LOGOS
            .iter()
            .map(|(module, _, _)| SharedString::from(logo_path(module)));

        Ok(files
            .chain(logos)
            .filter(|name| name.starts_with(path))
            .collect())
    }
}

mod generated {
    include!(concat!(env!("OUT_DIR"), "/logos.rs"));
}

use generated::LOGOS;

const LOGO_FOLDER: &str = "logos/";

pub(crate) fn logo_path(module: &str) -> String {
    format!("{LOGO_FOLDER}{module}.svg")
}

/// A catalogue module's logo from the design package, and whether it is drawn in ink rather than its colours.
pub(crate) fn logo(module: &str) -> Option<(&'static [u8], bool)> {
    LOGOS
        .iter()
        .find(|(id, _, _)| *id == module)
        .map(|(_, bytes, monochrome)| (*bytes, *monochrome))
}

const JETBRAINS_MONO: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/jetbrains-mono.ttf"));
const BRICOLAGE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/bricolage-grotesque-700.ttf"));

pub(crate) fn register_fonts(cx: &mut App) {
    let fonts = vec![Cow::Borrowed(JETBRAINS_MONO), Cow::Borrowed(BRICOLAGE)];

    if let Err(error) = cx.text_system().add_fonts(fonts) {
        log::error!("the embedded fonts did not load: {error:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_embedded_file_is_found_by_its_path() {
        for (name, bytes) in FILES {
            assert!(!bytes.is_empty(), "{name} is empty");
            assert!(
                matches!(Assets.load(name), Ok(Some(_))),
                "{name} not served"
            );
        }
    }

    #[test]
    fn every_icon_name_is_served_and_every_icon_file_has_a_name() {
        let named: Vec<&str> = crate::icon::IconName::ALL
            .iter()
            .map(|icon| icon.path())
            .collect();

        for path in &named {
            assert!(
                matches!(Assets.load(path), Ok(Some(_))),
                "{path} not served"
            );
        }
        for (path, _) in FILES.iter().filter(|(path, _)| path.starts_with("icons/")) {
            assert!(
                named.contains(path),
                "{path} is embedded but no IconName draws it"
            );
        }
    }

    #[test]
    fn every_design_logo_is_served_under_its_module() {
        assert!(LOGOS.len() > 20, "the design package's logos are read");

        for (module, bytes, _) in LOGOS {
            assert!(bytes.starts_with(b"<svg"), "{module} is not an svg");
            assert!(matches!(Assets.load(&logo_path(module)), Ok(Some(_))));
        }

        assert_eq!(logo("db.mysql").map(|(_, mono)| mono), Some(false));
        assert_eq!(logo("ai.cursor").map(|(_, mono)| mono), Some(true));
        assert!(logo("no.such.module").is_none());
    }
}
