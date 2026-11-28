mod about;
mod account;
mod agents;
mod agents_backup;
pub(crate) mod agents_clients;
mod appearance;
mod preferences;
#[cfg(all(test, target_os = "macos"))]
mod screenshots;
pub mod ssh;
pub mod ssh_share;
pub(crate) mod store;
mod terminal;
mod terminal_choices;

use gpui::{AnyElement, App, IntoElement, ParentElement, Window};
use ui::{Tab, TabBar, TabbedPane};

use crate::i18n::{Strings, t};
use crate::stores::navigation::{Navigation, SettingsSection};
use crate::views::scaffold::Screen;
use crate::views::settings::about::about;
use crate::views::settings::agents::agents;
use crate::views::settings::appearance::appearance;
use crate::views::settings::preferences::{notifications, startup};
use crate::views::settings::ssh::ssh;
use crate::views::settings::terminal::terminal;

pub use account::gate as account_gate;
pub use agents::LocalAgents;
pub use store::SettingsStore;
pub use terminal_choices::TerminalChoices;

const SECTIONS: [SettingsSection; 10] = [
    SettingsSection::Servers,
    SettingsSection::Account,
    SettingsSection::Connections,
    SettingsSection::Appearance,
    SettingsSection::Terminal,
    SettingsSection::Ssh,
    SettingsSection::Agents,
    SettingsSection::Notifications,
    SettingsSection::Startup,
    SettingsSection::About,
];

fn title(section: SettingsSection, strings: &Strings) -> &'static str {
    let words = &strings.settings;

    match section {
        SettingsSection::Servers => words.section_servers,
        SettingsSection::Account => words.section_account,
        SettingsSection::Connections => words.section_connections,
        SettingsSection::Appearance => words.section_appearance,
        SettingsSection::Terminal => words.section_terminal,
        SettingsSection::Ssh => words.section_ssh,
        SettingsSection::Agents => words.section_agents,
        SettingsSection::Notifications => words.section_notifications,
        SettingsSection::Startup => words.section_startup,
        SettingsSection::About => words.section_about,
    }
}

fn tabs(current: SettingsSection, cx: &App) -> TabBar {
    let strings = t(cx);

    SECTIONS.into_iter().fold(
        TabBar::new("settings-sections", strings.settings.sections),
        |bar, section| {
            bar.child(
                Tab::new(
                    gpui::ElementId::Name(format!("settings-{section:?}").into()),
                    title(section, strings),
                )
                .vertical()
                .selected(section == current)
                .on_click(move |_, _, cx| {
                    Navigation::get(cx).update(cx, |navigation, cx| {
                        navigation.set_settings_section(section, cx);
                    });
                }),
            )
        },
    )
}

fn body(section: SettingsSection, window: &mut Window, cx: &mut App) -> AnyElement {
    match section {
        SettingsSection::Connections => crate::views::connections::panel(window, cx),
        SettingsSection::Appearance => appearance(cx).into_any_element(),
        SettingsSection::Terminal => terminal(window, cx).into_any_element(),
        SettingsSection::Ssh => ssh(cx),
        SettingsSection::Agents => agents(cx),
        SettingsSection::Notifications => notifications(cx).into_any_element(),
        SettingsSection::Startup => startup(cx).into_any_element(),
        SettingsSection::About => about(cx).into_any_element(),
        SettingsSection::Servers => crate::views::servers::panel(window, cx),
        SettingsSection::Account => account::panel(window, cx),
    }
}

pub fn screen(window: &mut Window, cx: &mut App) -> AnyElement {
    let strings = t(cx);
    let current = Navigation::get(cx).read(cx).settings_section();

    let pane = TabbedPane::new(tabs(current, cx)).child(body(current, window, cx));

    Screen::new("settings", strings.settings.title)
        .eyebrow(strings.settings.eyebrow)
        .child(pane)
        .into_any_element()
}
