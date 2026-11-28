use std::collections::HashMap;
use std::path::{Path, PathBuf};

use data::ssh_config::{Origin as SshOrigin, SshServer, read_system_hosts, ssh_names};
use gpui::{
    AnyElement, App, AppContext, Context, Entity, Global, InteractiveElement, IntoElement,
    ParentElement, Styled, Subscription, div,
};
use ui::scale::u;
use ui::tokens::RADIUS_SM;
use ui::{ActiveTheme, Fact, FactList, Inset, Panel, Section, SwitchLine, TypeExt};

use crate::fleet::{Origin, Server};
use crate::i18n::{fill, t};
use crate::runtime::folder::own_folder;
use crate::runtime::{Runtime, Source, home_env};
use crate::stores::servers::Servers;
use crate::views::settings::ssh_share::{include_line, share_at, shared_at};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshLine {
    pub id: String,
    pub name: String,
    pub ssh: String,
    pub user: String,
    pub host: String,
    pub port: u16,
}

/// Where the switch writes: the person's own `~/.ssh/config` from our folder only, the run's memory otherwise.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Written,
    Run,
}

/// Electron's `sshShareState`: the include line, whether it is laid, and the name each app server answers to.
pub struct SshSettings {
    app_config: String,
    user_config: PathBuf,
    place: Place,
    shared: bool,
    pub servers: Vec<SshLine>,
    _servers: Subscription,
}

struct Held(Entity<SshSettings>);

impl Global for Held {}

/// The reader's own `~/.ssh/config`, under the home the run was given.
pub fn user_ssh_config(cx: &App) -> PathBuf {
    Runtime::home(cx).join(".ssh").join("config")
}

fn ssh_server(server: &Server) -> SshServer {
    SshServer {
        id: server.id.clone(),
        host: server.host.clone(),
        port: u32::from(server.port),
        user: server.user.clone(),
        origin: match server.origin {
            Origin::App => SshOrigin::App,
            Origin::System => SshOrigin::System,
        },
        slug: server.slug.clone(),
        key_path: None,
        host_fingerprint: None,
    }
}

/// A chosen name a host of the person's own config already claims falls back to the alias, as in the app's file.
pub fn names(servers: &[Server], user_config: &Path) -> HashMap<String, String> {
    let reserved = read_system_hosts(&std::fs::read_to_string(user_config).unwrap_or_default());
    let ssh: Vec<SshServer> = servers.iter().map(ssh_server).collect();

    ssh_names(&ssh, &reserved)
}

pub fn lines(servers: &[Server], user_config: &Path) -> Vec<SshLine> {
    let names = names(servers, user_config);

    servers
        .iter()
        .filter(|server| server.origin == Origin::App)
        .map(|server| SshLine {
            id: server.id.clone(),
            name: server.name.clone(),
            ssh: names
                .get(&server.id)
                .cloned()
                .unwrap_or_else(|| server.ssh_name()),
            user: server.user.clone(),
            host: server.host.clone(),
            port: server.port,
        })
        .collect()
}

impl SshSettings {
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let user_config = user_ssh_config(cx);
        let home = Runtime::home(cx);
        let (folder, place) = match &Runtime::get(cx).source {
            Source::Own(folder) => (Some(folder.clone()), Place::Written),
            Source::Electron(folder) => (Some(folder.clone()), Place::Run),
            Source::Demo => (own_folder(home_env(home)), Place::Run),
        };
        let app_config = folder
            .unwrap_or_default()
            .join("ssh")
            .join("config")
            .display()
            .to_string();

        Self::with(app_config, user_config, place, cx)
    }

    fn with(app_config: String, user_config: PathBuf, place: Place, cx: &mut App) -> Entity<Self> {
        let servers = Servers::get(cx);
        let shared = place == Place::Written && shared_at(&user_config, &app_config);
        let settings = cx.new(|cx| Self {
            servers: lines(servers.read(cx).list(), &user_config),
            _servers: cx.observe(&servers, |settings: &mut Self, servers, cx| {
                settings.servers = lines(servers.read(cx).list(), &settings.user_config);
                cx.notify();
            }),
            app_config,
            user_config,
            place,
            shared,
        });

        cx.set_global(Held(settings.clone()));
        settings
    }

    pub fn line(&self) -> String {
        include_line(&self.app_config)
    }

    pub fn shared(&self) -> bool {
        self.shared
    }

    /// Only on the person's gesture: the app never lays the line by itself.
    pub fn set(&mut self, shared: bool, cx: &mut Context<Self>) {
        self.shared = match self.place {
            Place::Written => {
                share_at(&self.user_config, &self.app_config, shared).unwrap_or_else(|error| {
                    log::warn!("the ssh include was not written: {error}");
                    self.shared
                })
            }
            Place::Run => shared,
        };

        cx.notify();
    }
}

/// Electron's `SettingsSsh`.
pub fn ssh(cx: &mut App) -> AnyElement {
    let settings = SshSettings::get(cx);
    let words = &t(cx).settings;
    let colors = cx.theme().colors;
    let held = settings.read(cx);
    let (shared, line, servers) = (held.shared(), held.line(), held.servers.clone());
    let file = held.user_config.display().to_string();
    let switch = {
        let settings = settings.clone();

        SwitchLine::new("settings-ssh", words.ssh_label, shared)
            .detail(fill(words.ssh_line, &[("file", &file)]))
            .on_change(move |next, _, cx| {
                settings.update(cx, |settings, cx| settings.set(next, cx));
            })
    };
    let names = if servers.is_empty() {
        div()
            .text_color(colors.ink_2)
            .child(words.ssh_none)
            .into_any_element()
    } else {
        Panel::new()
            .inset(Inset::Lg)
            .child(FactList::new().children(servers.into_iter().map(|server| {
                let ssh = server.ssh.clone();

                div()
                    .debug_selector(move || format!("ssh-name-{ssh}"))
                    .child(Fact::new(server.name, format!("ssh {}", server.ssh)))
            })))
            .into_any_element()
    };

    div()
        .flex()
        .flex_col()
        .gap_8()
        .child(
            Section::new(words.section_ssh).child(
                Panel::new().inset(Inset::Lg).child(switch).child(
                    div()
                        .debug_selector(|| "ssh-include".to_owned())
                        .mt_4()
                        .rounded(u(RADIUS_SM))
                        .bg(colors.sunken)
                        .px_3()
                        .py_2()
                        .font_data()
                        .text_small()
                        .text_color(colors.ink_2)
                        .child(line),
                ),
            ),
        )
        .child(Section::new(words.ssh_servers).child(names))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::i18n::Locale;
    use crate::testing;

    #[gpui::test]
    fn the_switch_lays_the_line_in_the_given_config_and_takes_it_back(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let user_config = home.path().join(".ssh").join("config");
        let app_config = "/data/Pupitre App/ssh/config".to_owned();

        std::fs::create_dir_all(home.path().join(".ssh")).unwrap_or_else(|error| panic!("{error}"));
        std::fs::write(&user_config, "Host atelier\n  HostName 203.0.113.9\n")
            .unwrap_or_else(|error| panic!("{error}"));

        let settings = cx.update(|cx| {
            testing::app(Locale::En, cx);
            SshSettings::with(app_config.clone(), user_config.clone(), Place::Written, cx)
        });

        settings.update(cx, |settings, cx| {
            assert!(!settings.shared());

            settings.set(true, cx);
            assert!(settings.shared());
            assert_eq!(settings.line(), "Include \"/data/Pupitre App/ssh/config\"");

            settings.set(false, cx);
            assert!(!settings.shared());
        });

        let left = std::fs::read_to_string(&user_config).unwrap_or_else(|error| panic!("{error}"));

        assert_eq!(left, "Host atelier\n  HostName 203.0.113.9\n");
    }

    #[test]
    fn a_name_the_persons_own_config_holds_falls_back_to_the_alias() {
        let home = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let user_config = home.path().join("config");
        let server = |id: &str, slug: &str| Server {
            id: id.to_owned(),
            name: id.to_uppercase(),
            host: "203.0.113.4".to_owned(),
            port: 22,
            user: "dev".to_owned(),
            origin: Origin::App,
            slug: Some(slug.to_owned()),
            key_path: None,
            grant: None,
        };

        std::fs::write(&user_config, "Host atelier\n").unwrap_or_else(|error| panic!("{error}"));

        let named = lines(
            &[server("a1", "atelier"), server("b2", "labo")],
            &user_config,
        );

        assert_eq!(named[0].ssh, "pupitre-a1");
        assert_eq!(named[1].ssh, "labo");
    }
}
