use gpui::{
    Action, App, Application, InvalidKeystrokeError, KeyBinding, Menu, MenuItem, OsAction,
    SystemMenuType, actions,
};
use gpui_base::input;

use crate::deep_link::SCHEME;
use crate::menu::{AppMenu, MenuCommand, MenuEntry, MenuTitle, SystemRole};

actions!(
    menu,
    [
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
        Quit,
        Hide,
        HideOthers,
        ShowAll,
    ]
);

/// The words of the menus, in the reader's language; the app's i18n answers it.
pub trait MenuWords {
    fn title(&self, title: MenuTitle) -> String;

    fn command(&self, command: MenuCommand) -> String;

    fn system(&self, role: SystemRole) -> String;
}

fn action_of(command: MenuCommand) -> Box<dyn Action> {
    match command {
        MenuCommand::About => Box::new(About),
        MenuCommand::CheckUpdates => Box::new(CheckUpdates),
        MenuCommand::Preferences => Box::new(Preferences),
        MenuCommand::SignOut => Box::new(SignOut),
        MenuCommand::NewTerminal => Box::new(NewTerminal),
        MenuCommand::NewAgent => Box::new(NewAgent),
        MenuCommand::GoToProject => Box::new(GoToProject),
        MenuCommand::CloseWindow => Box::new(CloseWindow),
        MenuCommand::ResetZoom => Box::new(ResetZoom),
        MenuCommand::ZoomIn => Box::new(ZoomIn),
        MenuCommand::ZoomOut => Box::new(ZoomOut),
        MenuCommand::ToggleFullscreen => Box::new(ToggleFullscreen),
        MenuCommand::Minimize => Box::new(Minimize),
        MenuCommand::Zoom => Box::new(Zoom),
        MenuCommand::Shortcuts => Box::new(Shortcuts),
        MenuCommand::HelpDocs => Box::new(HelpDocs),
        MenuCommand::HelpSupport => Box::new(HelpSupport),
        MenuCommand::HelpLegal => Box::new(HelpLegal),
        MenuCommand::Quit => Box::new(Quit),
    }
}

fn system_item(role: SystemRole, name: String) -> MenuItem {
    match role {
        SystemRole::Services => MenuItem::os_submenu(name, SystemMenuType::Services),
        SystemRole::Hide => MenuItem::action(name, Hide),
        SystemRole::HideOthers => MenuItem::action(name, HideOthers),
        SystemRole::ShowAll => MenuItem::action(name, ShowAll),
        SystemRole::Undo => MenuItem::os_action(name, input::Undo, OsAction::Undo),
        SystemRole::Redo => MenuItem::os_action(name, input::Redo, OsAction::Redo),
        SystemRole::Cut => MenuItem::os_action(name, input::Cut, OsAction::Cut),
        SystemRole::Copy => MenuItem::os_action(name, input::Copy, OsAction::Copy),
        SystemRole::Paste => MenuItem::os_action(name, input::Paste, OsAction::Paste),
        SystemRole::SelectAll => MenuItem::os_action(name, input::SelectAll, OsAction::SelectAll),
    }
}

fn item_of(entry: &MenuEntry, words: &dyn MenuWords) -> MenuItem {
    match entry {
        MenuEntry::Command { command, .. } => MenuItem::Action {
            name: words.command(*command).into(),
            action: action_of(*command),
            os_action: None,
            checked: false,
            disabled: false,
        },
        MenuEntry::System(role) => system_item(*role, words.system(*role)),
        MenuEntry::Separator => MenuItem::separator(),
    }
}

pub fn gpui_menus(menus: &[AppMenu], words: &dyn MenuWords) -> Vec<Menu> {
    menus
        .iter()
        .map(|menu| Menu {
            name: words.title(menu.title).into(),
            items: menu
                .entries
                .iter()
                .map(|entry| item_of(entry, words))
                .collect(),
            disabled: false,
        })
        .collect()
}

/// `secondary` is resolved for the running system by GPUI itself.
pub fn key_bindings(menus: &[AppMenu], cx: &App) -> Result<Vec<KeyBinding>, InvalidKeystrokeError> {
    menus
        .iter()
        .flat_map(|menu| menu.entries.iter())
        .filter_map(|entry| match entry {
            MenuEntry::Command {
                command,
                keys: Some(keys),
            } => Some(KeyBinding::load(
                keys,
                action_of(*command),
                None,
                false,
                None,
                cx,
            )),
            _ => None,
        })
        .collect()
}

/// Installs the menus and shortcuts, routes every command to `handle`, and does Hide, Hide Others, Show All itself.
pub fn install_menus(
    cx: &mut App,
    menus: &[AppMenu],
    words: &dyn MenuWords,
    handle: impl Fn(MenuCommand, &mut App) + Clone + 'static,
) -> Result<(), InvalidKeystrokeError> {
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());

    macro_rules! route {
        ($($action:ident),*) => {
            $(
                let routed = handle.clone();
                cx.on_action(move |_: &$action, cx| routed(MenuCommand::$action, cx));
            )*
        };
    }

    route!(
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
        Quit
    );

    let bindings = key_bindings(menus, cx)?;

    cx.bind_keys(bindings);
    cx.set_menus(gpui_menus(menus, words));

    Ok(())
}

/// Only `pupitre://` addresses reach the app; any other scheme the OS hands over is dropped here.
pub fn app_links(urls: Vec<String>) -> Vec<String> {
    let prefix = format!("{SCHEME}://");

    urls.into_iter()
        .filter(|url| url.starts_with(&prefix))
        .collect()
}

/// To call before `Application::run`: links the OS opens with the app, and a click on the dock icon.
pub fn install_hooks(
    application: &Application,
    mut on_links: impl FnMut(Vec<String>) + 'static,
    on_reopen: impl FnMut(&mut App) + 'static,
) {
    application
        .on_open_urls(move |urls| {
            let links = app_links(urls);

            if !links.is_empty() {
                on_links(links);
            }
        })
        .on_reopen(on_reopen);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::background::Platform;
    use crate::menu::menu_template;

    struct Words;

    impl MenuWords for Words {
        fn title(&self, title: MenuTitle) -> String {
            format!("{title:?}")
        }

        fn command(&self, command: MenuCommand) -> String {
            format!("{command:?}")
        }

        fn system(&self, role: SystemRole) -> String {
            format!("{role:?}")
        }
    }

    #[test]
    fn every_menu_becomes_a_gpui_menu_with_its_words() {
        let menus = gpui_menus(&menu_template(Platform::MacOs), &Words);
        let names: Vec<String> = menus.iter().map(|menu| menu.name.to_string()).collect();

        assert_eq!(names, ["App", "File", "Edit", "View", "Window", "Help"]);
        assert!(
            matches!(&menus[2].items[3], MenuItem::Action { name, os_action: Some(OsAction::Cut), .. } if name == "Cut")
        );
        assert!(matches!(&menus[0].items[7], MenuItem::SystemMenu(_)));
    }

    #[gpui::test]
    fn every_shortcut_parses(cx: &mut gpui::TestAppContext) {
        for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
            let menus = menu_template(platform);
            let declared = menus
                .iter()
                .flat_map(|menu| menu.entries.iter())
                .filter(|entry| matches!(entry, MenuEntry::Command { keys: Some(_), .. }))
                .count();

            let bound = cx.update(|cx| key_bindings(&menus, cx).map(|bindings| bindings.len()));

            assert_eq!(bound.ok(), Some(declared), "{platform:?}");
        }
    }

    #[test]
    fn only_app_links_reach_the_app() {
        assert_eq!(
            app_links(vec![
                "pupitre://server/srv_1".into(),
                "https://example.com".into(),
                "file:///etc/passwd".into(),
            ]),
            ["pupitre://server/srv_1"]
        );
    }
}
