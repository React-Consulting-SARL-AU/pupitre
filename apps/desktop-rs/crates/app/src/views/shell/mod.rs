mod frame;
#[cfg(test)]
mod gate_tests;
mod mcp_dialog;
mod palette;
mod restarting;
mod restricted;
mod server_switch;
mod shortcuts;
mod sidebar;
mod sidebar_entry;
mod sidebar_folder;
mod sidebar_menu;
mod sidebar_pages;
#[cfg(all(test, target_os = "macos"))]
mod sidebar_shots;
#[cfg(test)]
mod sidebar_tests;

use gpui::{App, KeyBinding, actions};

use crate::i18n::Strings;
use crate::stores::navigation::View;

#[cfg(test)]
pub use frame::MAIN_PANEL;
pub use frame::Shell;
pub use shortcuts::open_shortcuts;

actions!(shell, [Back, Forward, OpenPalette]);

/// Electron's `historyChord`: what the tooltip names is what the keymap binds.
pub fn chord(back: bool) -> &'static str {
    match (cfg!(target_os = "macos"), back) {
        (true, true) => "⌘[",
        (true, false) => "⌘]",
        (false, true) => "Alt+←",
        (false, false) => "Alt+→",
    }
}

/// The shell's keymap; a screen binds its own keys under its own key context.
pub fn bind_keys(cx: &mut App) {
    let (back, forward, palette) = if cfg!(target_os = "macos") {
        ("cmd-[", "cmd-]", "cmd-k")
    } else {
        ("alt-left", "alt-right", "ctrl-k")
    };

    cx.bind_keys([
        KeyBinding::new(back, Back, Some("Shell")),
        KeyBinding::new(forward, Forward, Some("Shell")),
        KeyBinding::new(palette, OpenPalette, Some("Shell")),
    ]);
}

/// A view's name, as the sidebar and the palette say it.
pub fn view_title(view: View, strings: &Strings) -> &'static str {
    let words = &strings.shell;

    match view {
        View::Dashboard => words.sidebar_dashboard,
        View::Project => words.sidebar_projects,
        View::ProjectAdd => words.sidebar_new_project,
        View::Services => words.sidebar_services,
        View::Activity => words.sidebar_activity,
        View::Files => words.sidebar_files,
        View::Backups => words.sidebar_backups,
        View::Access => words.sidebar_access,
        View::Ports => strings.ports.title,
        View::Terminals => words.sidebar_terminals,
        View::Settings => words.sidebar_settings,
        View::Help => words.sidebar_help,
    }
}
