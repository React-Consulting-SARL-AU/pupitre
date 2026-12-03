use std::io;
use std::path::{Path, PathBuf};

use data::first_launch::{ImportPlan, Offer, Platform, pending};
use data::servers::{ServersConfig, ServersStore};
use data::ssh_config::{RenderOptions, SshServer, app_ssh_paths, read_system_hosts};
use data::ssh_files::{ensure_link, write_ssh_config};
use system::AppIdentity;

use crate::fleet::{Fleet, Grant, Organization, Origin, Server};
use crate::i18n::Menu;

pub const SERVERS_FILE: &str = "servers.json";
const DEFAULT_BUNDLE_ID: &str = system::INSTALLED_BUNDLE_ID;

/// Each debug rebuild is a new binary to the keychain, which would ask its password for the installed app's items.
const DEBUG_BUNDLE_ID: &str = "dev.pupitre.app.debug";

/// A bundle id ending so (`dev.pupitre.app.trial`) names a trial run beside the installed app.
const TRIAL_SUFFIX: &str = ".trial";

/// The app's own folder, named by its bundle id so it never shares the Electron app's.
pub fn own_folder(env: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let name = env("PUPITRE_BUNDLE_ID")
        .unwrap_or_else(|| default_bundle_id(cfg!(debug_assertions)).to_owned());

    Some(app_data(&env)?.join(name))
}

fn default_bundle_id(debug: bool) -> &'static str {
    if debug {
        DEBUG_BUNDLE_ID
    } else {
        DEFAULT_BUNDLE_ID
    }
}

/// The bundle id the own folder carries: the keychain service, the lock and the socket all follow it.
pub fn bundle_id_of(folder: &Path) -> String {
    folder
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(DEFAULT_BUNDLE_ID)
        .to_owned()
}

pub fn is_trial(folder: &Path) -> bool {
    bundle_id_of(folder).ends_with(TRIAL_SUFFIX)
}

/// The run's identity for everything the system shows or registers (tray, login item, notifications, link
/// scheme), chosen at run time from the own folder rather than fixed at build time.
pub fn app_identity(folder: &Path, words: &Menu) -> AppIdentity {
    AppIdentity {
        bundle_id: bundle_id_of(folder),
        name: if is_trial(folder) {
            words.app_trial
        } else {
            words.app
        }
        .to_owned(),
    }
}

/// Where each system keeps an app's files: the Electron folders sit beside ours.
pub fn app_data(env: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        return env("HOME").map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
        });
    }

    if cfg!(target_os = "windows") {
        return env("APPDATA").map(PathBuf::from);
    }

    env("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env("HOME").map(|home| PathBuf::from(home).join(".config")))
}

/// A first launch: no import ran yet, our folder holds no servers, and an Electron folder has something to give.
pub fn import_offer(own: &Path, app_data: &Path) -> Option<ImportPlan> {
    if own.join(SERVERS_FILE).exists() {
        return None;
    }

    pending(app_data, own, Platform::current(), Offer::AtLaunch)
        .ok()?
        .into_iter()
        .next()
}

/// Asked for from the settings: the Electron folder is offered again, whether an import ran or was declined.
pub fn import_on_demand(own: &Path, app_data: &Path) -> Option<ImportPlan> {
    pending(app_data, own, Platform::current(), Offer::OnDemand)
        .ok()?
        .into_iter()
        .next()
}

/// The hosts of `~/.ssh/config`: once it includes ours, a block of the same name would answer in their place.
pub fn system_hosts(home: &Path) -> Vec<String> {
    std::fs::read_to_string(home.join(".ssh").join("config"))
        .map(|text| read_system_hosts(&text))
        .unwrap_or_default()
}

/// The servers of our own folder, and their ssh config rendered beside them so every channel can use it.
pub fn open_servers(folder: &Path, home: &Path) -> io::Result<(Fleet, ServersStore)> {
    let store = ServersStore::open(folder.join(SERVERS_FILE))?;
    let config = store.read();
    let paths = app_ssh_paths(folder, home);
    let link = ensure_link(&paths);
    let servers: Vec<SshServer> = config.servers.iter().map(|server| server.ssh()).collect();
    let reserved = system_hosts(home);
    let options = RenderOptions {
        multiplexes: false,
        control: None,
        reserved: &reserved,
        link: link.as_deref(),
    };

    write_ssh_config(&servers, &paths, &options)?;

    let fleet = fleet_of(config);

    Ok((fleet, store))
}

pub fn fleet_of(config: &ServersConfig) -> Fleet {
    let servers = config
        .servers
        .iter()
        .map(|server| Server {
            id: server.id.clone(),
            name: server.name.clone(),
            host: server.host.clone(),
            port: u16::try_from(server.port).unwrap_or(22),
            user: server.user.clone(),
            origin: match server.origin {
                data::ssh_config::Origin::App => Origin::App,
                data::ssh_config::Origin::System => Origin::System,
            },
            slug: server.slug.clone(),
            key_path: server.key_path.as_ref().map(PathBuf::from),
            grant: server.grant.as_ref().map(|grant| Grant {
                id: grant
                    .get("id")
                    .and_then(|id| id.as_str())
                    .map(str::to_owned),
                organization: grant
                    .get("organization")
                    .and_then(|organization| organization.get("name"))
                    .and_then(|name| name.as_str())
                    .map(|name| Organization {
                        name: name.to_owned(),
                    }),
            }),
        })
        .collect();

    Fleet {
        revision: crate::fleet::SERVERS_REVISION,
        servers,
        active: config.active.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder_for(bundle_id: Option<&str>) -> PathBuf {
        own_folder(|name| match name {
            "PUPITRE_BUNDLE_ID" => bundle_id.map(str::to_owned),
            "HOME" => Some("/Users/someone".to_owned()),
            "APPDATA" | "XDG_CONFIG_HOME" => Some("/data".to_owned()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no folder"))
    }

    #[test]
    fn our_folder_is_named_by_the_bundle_id() {
        assert!(folder_for(Some(DEFAULT_BUNDLE_ID)).ends_with(DEFAULT_BUNDLE_ID));
        assert_eq!(default_bundle_id(false), DEFAULT_BUNDLE_ID);
    }

    #[test]
    fn a_debug_build_keeps_out_of_the_installed_apps_folder_and_keychain_items() {
        let debug = folder_for(None);

        assert_eq!(default_bundle_id(true), DEBUG_BUNDLE_ID);
        assert!(
            debug.ends_with(DEBUG_BUNDLE_ID),
            "the tests run a debug build: {debug:?}"
        );
        assert_ne!(
            crate::runtime::secrets::secrets_service(&debug),
            system::INSTALLED_BUNDLE_ID
        );
        assert_eq!(
            app_identity(&debug, &crate::i18n::Locale::En.strings().menu).url_scheme(),
            None,
            "a debug build never takes pupitre:// from the installed app"
        );
    }

    #[test]
    fn a_trial_bundle_id_gives_its_own_folder_keychain_service_lock_and_socket() {
        let trial = folder_for(Some("dev.pupitre.app.trial"));
        let installed = folder_for(Some(DEFAULT_BUNDLE_ID));

        assert_ne!(trial, installed);
        assert!(is_trial(&trial));
        assert!(!is_trial(&installed));
        assert_eq!(
            crate::runtime::secrets::secrets_service(&trial),
            "dev.pupitre.app.trial"
        );
        assert_eq!(
            crate::runtime::secrets::secrets_service(&installed),
            DEFAULT_BUNDLE_ID
        );

        let words = &crate::i18n::Locale::Fr.strings().menu;
        let trial_identity = app_identity(&trial, words);
        let installed_identity = app_identity(&installed, words);

        assert_eq!(trial_identity.bundle_id, "dev.pupitre.app.trial");
        assert_eq!(trial_identity.name, "Pupitre (essai)");
        assert_eq!(trial_identity.login_item_label(), "dev.pupitre.app.trial");
        assert_eq!(
            trial_identity.url_scheme(),
            None,
            "a trial never takes pupitre:// from the installed app"
        );
        assert_eq!(installed_identity.name, "Pupitre");
        assert_eq!(installed_identity.url_scheme(), Some("pupitre"));
    }

    #[test]
    fn an_electron_folder_is_offered_only_while_ours_holds_no_servers() {
        let support = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let own = support.path().join(DEFAULT_BUNDLE_ID);

        let electron = support.path().join(data::import::PRODUCTION_NAME);

        std::fs::create_dir_all(&electron).unwrap_or_else(|error| panic!("{error}"));
        std::fs::write(electron.join(SERVERS_FILE), "{\"servers\":[]}")
            .unwrap_or_else(|error| panic!("{error}"));
        std::fs::create_dir_all(&own).unwrap_or_else(|error| panic!("{error}"));

        assert!(import_offer(&own, support.path()).is_some());

        std::fs::write(own.join(SERVERS_FILE), "{\"servers\":[]}")
            .unwrap_or_else(|error| panic!("{error}"));

        assert!(import_offer(&own, support.path()).is_none());
    }

    #[test]
    fn our_servers_are_read_and_their_ssh_config_is_written() {
        let root = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let folder = root.path().join("app");
        let home = root.path().join("home");

        std::fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
        std::fs::create_dir_all(&home).unwrap_or_else(|error| panic!("{error}"));
        std::fs::write(
            folder.join(SERVERS_FILE),
            r#"{ "version": 4, "active": "cmabc", "dismissed": [], "servers": [
                { "id": "cmabc", "name": "Atelier", "host": "203.0.113.4", "port": 22, "user": "dev",
                  "origin": "app", "slug": "atelier",
                  "grant": { "id": "g", "organization": { "id": "o", "name": "Studio" } } } ] }"#,
        )
        .unwrap_or_else(|error| panic!("{error}"));

        let (fleet, _) = open_servers(&folder, &home).unwrap_or_else(|error| panic!("{error}"));

        assert_eq!(fleet.active.as_deref(), Some("cmabc"));
        assert_eq!(fleet.servers[0].organization(), Some("Studio"));
        assert!(folder.join("ssh").join("config").exists());
    }
}
