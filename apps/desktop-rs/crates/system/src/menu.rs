use crate::background::Platform;

/// The app's own commands, each handled once by the app whatever started it (menu, shortcut, tray).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuCommand {
    About,
    CheckUpdates,
    Preferences,
    SignOut,
    NewTerminal,
    NewAgent,
    GoToProject,
    CloseWindow,
    ResetZoom,
    ZoomIn,
    ZoomOut,
    ToggleFullscreen,
    Minimize,
    Zoom,
    Shortcuts,
    HelpDocs,
    HelpSupport,
    HelpLegal,
    /// Decides whether quitting sends the app to the background: a plain quit would always end it.
    Quit,
}

/// What macOS or the focused field does by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemRole {
    Services,
    Hide,
    HideOthers,
    ShowAll,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuTitle {
    App,
    File,
    Edit,
    View,
    Window,
    Help,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    Command {
        command: MenuCommand,
        /// In GPUI's keystroke syntax; `secondary` is ⌘ on macOS and Ctrl elsewhere.
        keys: Option<&'static str>,
    },
    System(SystemRole),
    Separator,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppMenu {
    pub title: MenuTitle,
    pub entries: Vec<MenuEntry>,
}

const fn command(command: MenuCommand, keys: Option<&'static str>) -> MenuEntry {
    MenuEntry::Command { command, keys }
}

const PREFERENCES: MenuEntry = command(MenuCommand::Preferences, Some("secondary-,"));
const CHECK_UPDATES: MenuEntry = command(MenuCommand::CheckUpdates, None);
const SIGN_OUT: MenuEntry = command(MenuCommand::SignOut, None);
const QUIT: MenuEntry = command(MenuCommand::Quit, Some("secondary-q"));

/// The port of `menuTemplate` in `apps/desktop/src/main/menu.ts`.
pub fn menu_template(platform: Platform) -> Vec<AppMenu> {
    let mac = platform == Platform::MacOs;
    let mut menus = Vec::new();

    if mac {
        menus.push(AppMenu {
            title: MenuTitle::App,
            entries: vec![
                command(MenuCommand::About, None),
                CHECK_UPDATES,
                MenuEntry::Separator,
                PREFERENCES,
                MenuEntry::Separator,
                SIGN_OUT,
                MenuEntry::Separator,
                MenuEntry::System(SystemRole::Services),
                MenuEntry::Separator,
                MenuEntry::System(SystemRole::Hide),
                MenuEntry::System(SystemRole::HideOthers),
                MenuEntry::System(SystemRole::ShowAll),
                MenuEntry::Separator,
                QUIT,
            ],
        });
    }

    let mut file = vec![
        command(MenuCommand::NewTerminal, Some("secondary-t")),
        command(MenuCommand::NewAgent, Some("secondary-shift-t")),
        command(MenuCommand::GoToProject, Some("secondary-k")),
        MenuEntry::Separator,
    ];

    if mac {
        file.push(command(MenuCommand::CloseWindow, Some("secondary-w")));
    } else {
        file.extend([
            PREFERENCES,
            CHECK_UPDATES,
            SIGN_OUT,
            MenuEntry::Separator,
            QUIT,
        ]);
    }

    menus.push(AppMenu {
        title: MenuTitle::File,
        entries: file,
    });

    menus.push(AppMenu {
        title: MenuTitle::Edit,
        entries: vec![
            MenuEntry::System(SystemRole::Undo),
            MenuEntry::System(SystemRole::Redo),
            MenuEntry::Separator,
            MenuEntry::System(SystemRole::Cut),
            MenuEntry::System(SystemRole::Copy),
            MenuEntry::System(SystemRole::Paste),
            MenuEntry::System(SystemRole::SelectAll),
        ],
    });

    menus.push(AppMenu {
        title: MenuTitle::View,
        entries: vec![
            command(MenuCommand::ResetZoom, Some("secondary-0")),
            command(MenuCommand::ZoomIn, Some("secondary-=")),
            command(MenuCommand::ZoomOut, Some("secondary--")),
            MenuEntry::Separator,
            command(
                MenuCommand::ToggleFullscreen,
                Some(if mac { "ctrl-cmd-f" } else { "f11" }),
            ),
        ],
    });

    let window = if mac {
        vec![
            command(MenuCommand::Minimize, Some("cmd-m")),
            command(MenuCommand::Zoom, None),
        ]
    } else {
        vec![
            command(MenuCommand::Minimize, None),
            command(MenuCommand::CloseWindow, Some("ctrl-w")),
        ]
    };

    menus.push(AppMenu {
        title: MenuTitle::Window,
        entries: window,
    });

    menus.push(AppMenu {
        title: MenuTitle::Help,
        entries: vec![
            command(MenuCommand::Shortcuts, Some("secondary-/")),
            MenuEntry::Separator,
            command(MenuCommand::HelpDocs, None),
            command(MenuCommand::HelpSupport, None),
            command(MenuCommand::HelpLegal, None),
        ],
    });

    menus
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(menus: &[AppMenu]) -> Vec<MenuTitle> {
        menus.iter().map(|menu| menu.title).collect()
    }

    fn commands(menu: &AppMenu) -> Vec<MenuCommand> {
        menu.entries
            .iter()
            .filter_map(|entry| match entry {
                MenuEntry::Command { command, .. } => Some(*command),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn macos_has_an_app_menu_and_others_do_not() {
        use MenuTitle::*;

        assert_eq!(
            titles(&menu_template(Platform::MacOs)),
            [App, File, Edit, View, Window, Help]
        );
        assert_eq!(
            titles(&menu_template(Platform::Windows)),
            [File, Edit, View, Window, Help]
        );
    }

    #[test]
    fn preferences_updates_and_quit_move_to_file_outside_macos() {
        let linux = menu_template(Platform::Linux);
        let mac = menu_template(Platform::MacOs);

        assert_eq!(
            commands(&linux[0]),
            [
                MenuCommand::NewTerminal,
                MenuCommand::NewAgent,
                MenuCommand::GoToProject,
                MenuCommand::Preferences,
                MenuCommand::CheckUpdates,
                MenuCommand::SignOut,
                MenuCommand::Quit,
            ]
        );
        assert_eq!(commands(&mac[1]).last(), Some(&MenuCommand::CloseWindow));
        assert!(commands(&mac[0]).contains(&MenuCommand::Quit));
    }

    #[test]
    fn shortcuts_match_the_electron_app() {
        let keys: Vec<(MenuCommand, &str)> = menu_template(Platform::MacOs)
            .iter()
            .flat_map(|menu| menu.entries.iter())
            .filter_map(|entry| match entry {
                MenuEntry::Command {
                    command,
                    keys: Some(keys),
                } => Some((*command, *keys)),
                _ => None,
            })
            .collect();

        for expected in [
            (MenuCommand::Preferences, "secondary-,"),
            (MenuCommand::Quit, "secondary-q"),
            (MenuCommand::NewTerminal, "secondary-t"),
            (MenuCommand::NewAgent, "secondary-shift-t"),
            (MenuCommand::GoToProject, "secondary-k"),
            (MenuCommand::Shortcuts, "secondary-/"),
        ] {
            assert!(keys.contains(&expected), "{expected:?}");
        }
    }

    #[test]
    fn the_edit_menu_keeps_copy_and_paste_working_in_fields_and_terminals() {
        let edit = &menu_template(Platform::Linux)[1];

        assert!(edit.entries.contains(&MenuEntry::System(SystemRole::Copy)));
        assert!(edit.entries.contains(&MenuEntry::System(SystemRole::Paste)));
    }
}
