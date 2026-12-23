//! One file per subject, as in `apps/desktop/src/renderer/src/i18n/strings`, its sentences copied from there.

mod access;
mod account;
mod activity;
mod app;
mod backups;
mod catalog;
mod common;
mod config;
mod connections;
mod dashboard;
mod delivery;
mod files;
mod fleet;
mod format;
mod forwards;
mod help;
mod import;
mod install;
mod install_steps;
mod key_approvals;
mod mcp;
mod menu;
mod onboarding;
mod ports;
mod project;
mod project_add;
mod project_config;
mod refusals;
mod roles;
mod servers;
mod services;
mod settings;
mod shell;
mod shortcuts;
mod state;
mod sudo;
mod terminals;
mod transfers;
mod ui;
mod updates;

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{App, Global};

pub use access::Access;
pub use account::Account;
pub use activity::Activity;
pub use app::AppWords;
pub use backups::Backups;
pub use catalog::Catalog;
pub use common::Common;
pub use config::Config;
pub use connections::Connections;
pub use dashboard::Dashboard;
pub use delivery::Delivery;
pub use files::Files;
pub use fleet::Fleet;
pub use format::Format;
pub use forwards::Forwards;
pub use help::Help;
pub use import::Import;
pub use install::Install;
pub use install_steps::InstallSteps;
pub use key_approvals::KeyApprovals;
pub use mcp::Mcp;
pub use menu::Menu;
pub use onboarding::Onboarding;
pub use ports::Ports;
pub use project::Project;
pub use project_add::ProjectAdd;
pub use project_config::ProjectConfig;
pub use refusals::Refusals;
pub use roles::Roles;
pub use servers::Servers;
pub use services::Services;
pub use settings::Settings;
pub use shell::Shell;
pub use shortcuts::Shortcuts;
pub use state::State;
pub use sudo::Sudo;
pub use terminals::Terminals;
pub use transfers::Transfers;
pub use ui::Ui;
pub use updates::Updates;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Locale {
    En,
    Fr,
}

impl Locale {
    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Fr => "fr",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        let lowered = text.trim().to_lowercase();

        if lowered.starts_with("fr") {
            Some(Self::Fr)
        } else if lowered.starts_with("en") {
            Some(Self::En)
        } else {
            None
        }
    }

    pub fn strings(self) -> &'static Strings {
        match self {
            Self::En => &EN,
            Self::Fr => &FR,
        }
    }

    /// French counts zero as singular; English does not.
    pub fn plural(self, plural: Plural, count: usize) -> String {
        let singular = match self {
            Self::Fr => count <= 1,
            Self::En => count == 1,
        };

        fill(
            if singular { plural.one } else { plural.other },
            &[("count", &count.to_string())],
        )
    }
}

impl Global for Locale {}

/// The language the agent is told in each `hello`, read off the UI thread by the client.
static SPOKEN: AtomicBool = AtomicBool::new(false);

pub fn set_locale(locale: Locale, cx: &mut App) {
    SPOKEN.store(locale == Locale::Fr, Ordering::Relaxed);
    cx.set_global(locale);
}

pub fn spoken() -> Locale {
    if SPOKEN.load(Ordering::Relaxed) {
        Locale::Fr
    } else {
        Locale::En
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Plural {
    pub one: &'static str,
    pub other: &'static str,
}

/// Every subject is registered here once; a screen adds its sentences to its own file only.
pub struct Strings {
    pub access: Access,
    pub account: Account,
    pub activity: Activity,
    pub app: AppWords,
    pub backups: Backups,
    pub catalog: Catalog,
    pub common: Common,
    pub config: Config,
    pub connections: Connections,
    pub dashboard: Dashboard,
    pub delivery: Delivery,
    pub files: Files,
    pub fleet: Fleet,
    pub format: Format,
    pub forwards: Forwards,
    pub help: Help,
    pub import: Import,
    pub install: Install,
    pub install_steps: InstallSteps,
    pub key_approvals: KeyApprovals,
    pub mcp: Mcp,
    pub menu: Menu,
    pub onboarding: Onboarding,
    pub ports: Ports,
    pub project: Project,
    pub project_add: ProjectAdd,
    pub project_config: ProjectConfig,
    pub refusals: Refusals,
    pub roles: Roles,
    pub servers: Servers,
    pub services: Services,
    pub settings: Settings,
    pub shell: Shell,
    pub shortcuts: Shortcuts,
    pub state: State,
    pub sudo: Sudo,
    pub terminals: Terminals,
    pub transfers: Transfers,
    pub ui: Ui,
    pub updates: Updates,
}

static EN: Strings = Strings {
    access: access::EN,
    account: account::EN,
    activity: activity::EN,
    app: app::EN,
    backups: backups::EN,
    catalog: catalog::EN,
    common: common::EN,
    config: config::EN,
    connections: connections::EN,
    dashboard: dashboard::EN,
    delivery: delivery::EN,
    files: files::EN,
    fleet: fleet::EN,
    format: format::EN,
    forwards: forwards::EN,
    help: help::EN,
    import: import::EN,
    install: install::EN,
    install_steps: install_steps::EN,
    key_approvals: key_approvals::EN,
    mcp: mcp::EN,
    menu: menu::EN,
    onboarding: onboarding::EN,
    ports: ports::EN,
    project: project::EN,
    project_add: project_add::EN,
    project_config: project_config::EN,
    refusals: refusals::EN,
    roles: roles::EN,
    servers: servers::EN,
    services: services::EN,
    settings: settings::EN,
    shell: shell::EN,
    shortcuts: shortcuts::EN,
    state: state::EN,
    sudo: sudo::EN,
    terminals: terminals::EN,
    transfers: transfers::EN,
    ui: ui::EN,
    updates: updates::EN,
};

static FR: Strings = Strings {
    access: access::FR,
    account: account::FR,
    activity: activity::FR,
    app: app::FR,
    backups: backups::FR,
    catalog: catalog::FR,
    common: common::FR,
    config: config::FR,
    connections: connections::FR,
    dashboard: dashboard::FR,
    delivery: delivery::FR,
    files: files::FR,
    fleet: fleet::FR,
    format: format::FR,
    forwards: forwards::FR,
    help: help::FR,
    import: import::FR,
    install: install::FR,
    install_steps: install_steps::FR,
    key_approvals: key_approvals::FR,
    mcp: mcp::FR,
    menu: menu::FR,
    onboarding: onboarding::FR,
    ports: ports::FR,
    project: project::FR,
    project_add: project_add::FR,
    project_config: project_config::FR,
    refusals: refusals::FR,
    roles: roles::FR,
    servers: servers::FR,
    services: services::FR,
    settings: settings::FR,
    shell: shell::FR,
    shortcuts: shortcuts::FR,
    state: state::FR,
    sudo: sudo::FR,
    terminals: terminals::FR,
    transfers: transfers::FR,
    ui: ui::FR,
    updates: updates::FR,
};

pub fn locale(cx: &App) -> Locale {
    cx.try_global::<Locale>().copied().unwrap_or(Locale::En)
}

pub fn t(cx: &App) -> &'static Strings {
    locale(cx).strings()
}

/// `{name}` placeholders, filled from the pairs given; one left unfilled stays visible rather than vanish.
pub fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut filled = String::with_capacity(template.len());
    let mut rest = template;

    while let Some(open) = rest.find('{') {
        filled.push_str(&rest[..open]);

        let after = &rest[open + 1..];
        let named = after
            .find('}')
            .map(|close| (&after[..close], &after[close + 1..]));

        match named {
            Some((name, tail)) if name.chars().all(|c| c.is_alphanumeric() || c == '_') => {
                match values.iter().find(|(key, _)| *key == name) {
                    Some((_, value)) => filled.push_str(value),
                    None => {
                        filled.push('{');
                        filled.push_str(name);
                        filled.push('}');
                    }
                }

                rest = tail;
            }
            _ => {
                filled.push('{');
                rest = after;
            }
        }
    }

    filled.push_str(rest);
    filled
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_filled_by_name() {
        assert_eq!(
            fill(
                "Port {port} is held by {holder}",
                &[("holder", "web/api"), ("port", "3000")]
            ),
            "Port 3000 is held by web/api"
        );
    }

    #[test]
    fn french_zero_is_singular() {
        let commits = Locale::Fr.strings().project.commit;

        assert_eq!(Locale::Fr.plural(commits, 0), "0 commit");
        assert_eq!(
            Locale::En.plural(Locale::En.strings().project.commit, 0),
            "0 commits"
        );
        assert_eq!(
            Locale::En.plural(Locale::En.strings().project.commit, 1),
            "1 commit"
        );
    }

    #[test]
    fn a_locale_reads_from_a_system_tag() {
        assert_eq!(Locale::parse("fr_FR.UTF-8"), Some(Locale::Fr));
        assert_eq!(Locale::parse("en-GB"), Some(Locale::En));
        assert_eq!(Locale::parse("de_DE"), None);
    }
}
