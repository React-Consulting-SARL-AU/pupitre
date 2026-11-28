use std::path::{Path, PathBuf};

use data::keys::{KeyPair, copy_id_command, generate_key, import_key, remove_key};
use data::servers::Server;
use data::ssh_config::{Origin, is_ssh_host, is_ssh_user, ssh_slug};

use super::phrase::Phrase;

const NAME_LIMIT: usize = 60;
const PORT_MAX: u32 = 65_535;

/// Electron's `KeyChoice`: how the app gets a key that opens the new server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyChoice {
    Generate,
    Import { file: PathBuf },
    System { host: String },
}

/// What the add form sends; the password is never part of it, it goes straight to the key install.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub name: String,
    pub slug: String,
    pub host: String,
    pub port: u32,
    pub user: String,
    pub key: KeyChoice,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Creation {
    pub server: Server,
    pub servers: Vec<Server>,
    pub public_key: Option<String>,
    pub copy_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub host: Option<String>,
    pub port: Option<u32>,
    pub user: Option<String>,
    /// Blank, the SSH name is drawn from the server's name again.
    pub slug: Option<String>,
}

impl Changes {
    /// The SSH name is other clients' word for the server: the app's own sessions ride the identifier and stand.
    pub fn moves_connection(&self) -> bool {
        self.host.is_some() || self.port.is_some() || self.user.is_some()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Changed {
    pub servers: Vec<Server>,
    pub server: Server,
    pub host_key_dropped: bool,
}

fn refuse(condition: bool, phrase: impl FnOnce() -> Phrase) -> Result<(), Phrase> {
    if condition { Ok(()) } else { Err(phrase()) }
}

fn is_port(port: u32) -> bool {
    (1..=PORT_MAX).contains(&port)
}

fn alias(server: &Server) -> String {
    match server.origin {
        Origin::System => server.host.clone(),
        Origin::App => format!("pupitre-{}", server.id),
    }
}

pub fn ssh_name_free(
    slug: &str,
    servers: &[Server],
    reserved: &[String],
    own: Option<&str>,
) -> bool {
    if reserved.iter().any(|taken| taken == slug) {
        return false;
    }

    servers.iter().all(|server| {
        alias(server) != slug
            && (Some(server.id.as_str()) == own || server.slug.as_deref() != Some(slug))
    })
}

/// A taken name is refused when typed, but silently skipped when drawn from the display name.
fn ssh_name_of(
    typed: &str,
    name: &str,
    servers: &[Server],
    reserved: &[String],
    own: Option<&str>,
) -> Result<Option<String>, Phrase> {
    let wanted = typed.trim();

    if !wanted.is_empty() {
        let slug = ssh_slug(wanted).ok_or_else(|| Phrase::SetupSshName {
            name: wanted.to_owned(),
        })?;

        refuse(ssh_name_free(&slug, servers, reserved, own), || {
            Phrase::SetupSshNameTaken { name: slug.clone() }
        })?;

        return Ok(Some(slug));
    }

    Ok(ssh_slug(name).filter(|drawn| ssh_name_free(drawn, servers, reserved, own)))
}

fn base36(mut value: u128) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

    let mut out = Vec::new();

    loop {
        out.push(DIGITS[(value % 36) as usize]);
        value /= 36;

        if value == 0 {
            break;
        }
    }

    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

pub fn fresh_id(servers: &[Server], now_ms: u128) -> String {
    let stem = format!("srv-{}", base36(now_ms));
    let mut id = stem.clone();
    let mut attempt = 1;

    while servers.iter().any(|server| server.id == id) {
        id = format!("{stem}-{attempt}");
        attempt += 1;
    }

    id
}

fn key_for(choice: &KeyChoice, id: &str, keys_dir: &Path) -> Result<KeyPair, Phrase> {
    let made = match choice {
        KeyChoice::Import { file } => import_key(keys_dir, id, file),
        KeyChoice::Generate | KeyChoice::System { .. } => generate_key(keys_dir, id),
    };

    made.map_err(Phrase::from)
}

pub fn add_server(
    draft: &Draft,
    servers: &[Server],
    keys_dir: &Path,
    reserved: &[String],
    now_ms: u128,
) -> Result<Creation, Phrase> {
    let host = match &draft.key {
        KeyChoice::System { host } => host,
        _ => &draft.host,
    }
    .trim()
    .to_owned();
    let user = draft.user.trim().to_owned();
    let typed_name: String = draft.name.trim().chars().take(NAME_LIMIT).collect();
    let name = if typed_name.is_empty() {
        host.clone()
    } else {
        typed_name
    };

    refuse(is_ssh_host(&host), || Phrase::SetupHost {
        host: host.clone(),
    })?;
    refuse(is_port(draft.port), || Phrase::SetupPort {
        port: draft.port,
    })?;

    let id = fresh_id(servers, now_ms);

    // A host of the user's own SSH config: the app writes nothing for it, no block, key or known_hosts entry.
    if matches!(draft.key, KeyChoice::System { .. }) {
        let server = Server {
            id,
            name,
            host,
            port: draft.port,
            user,
            origin: Origin::System,
            slug: None,
            key_path: None,
            host_fingerprint: None,
            grant: None,
        };

        return Ok(Creation {
            servers: [servers, std::slice::from_ref(&server)].concat(),
            server,
            public_key: None,
            copy_id: None,
        });
    }

    refuse(is_ssh_user(&user), || Phrase::SetupUser {
        user: user.clone(),
    })?;

    let slug = ssh_name_of(&draft.slug, &name, servers, reserved, None)?;
    let pair = key_for(&draft.key, &id, keys_dir)?;
    let copy_id = copy_id_command(&user, &host, draft.port, &pair.paths.public_key_path);
    let server = Server {
        id,
        name,
        host,
        port: draft.port,
        user,
        origin: Origin::App,
        slug,
        key_path: Some(pair.paths.key_path.display().to_string()),
        host_fingerprint: None,
        grant: None,
    };

    Ok(Creation {
        servers: [servers, std::slice::from_ref(&server)].concat(),
        server,
        public_key: Some(pair.public_key),
        copy_id: Some(copy_id),
    })
}

/// The pinned key goes with the address: it belonged to the machine that answered there.
pub fn change_server(
    servers: &[Server],
    id: &str,
    changes: &Changes,
    reserved: &[String],
) -> Result<Changed, Phrase> {
    let held = servers
        .iter()
        .find(|server| server.id == id)
        .ok_or(Phrase::ServerUnknown)?;

    refuse(held.origin == Origin::App, || Phrase::SetupSystem)?;

    let host = changes
        .host
        .as_deref()
        .unwrap_or(&held.host)
        .trim()
        .to_owned();
    let port = changes.port.unwrap_or(held.port);
    let user = changes
        .user
        .as_deref()
        .unwrap_or(&held.user)
        .trim()
        .to_owned();

    refuse(is_ssh_host(&host), || Phrase::SetupHost {
        host: host.clone(),
    })?;
    refuse(is_port(port), || Phrase::SetupPort { port })?;
    refuse(is_ssh_user(&user), || Phrase::SetupUser {
        user: user.clone(),
    })?;

    let slug = match &changes.slug {
        None => held.slug.clone(),
        Some(typed) => ssh_name_of(typed, &held.name, servers, reserved, Some(id))?,
    };
    let moved = host != held.host || port != held.port;
    let server = Server {
        host,
        port,
        user,
        slug,
        host_fingerprint: if moved {
            None
        } else {
            held.host_fingerprint.clone()
        },
        ..held.clone()
    };

    Ok(Changed {
        host_key_dropped: moved && held.host_fingerprint.is_some(),
        servers: servers
            .iter()
            .map(|one| {
                if one.id == id {
                    server.clone()
                } else {
                    one.clone()
                }
            })
            .collect(),
        server,
    })
}

pub fn rename_server(servers: &[Server], id: &str, name: &str) -> Vec<Server> {
    let name: String = name.trim().chars().take(NAME_LIMIT).collect();

    servers
        .iter()
        .map(|server| {
            if server.id == id && !name.is_empty() {
                Server {
                    name: name.clone(),
                    ..server.clone()
                }
            } else {
                server.clone()
            }
        })
        .collect()
}

/// The key the app made leaves with its server: no other copy of it exists.
pub fn remove_server(servers: &[Server], id: &str, keys_dir: &Path) -> Vec<Server> {
    let going = servers.iter().find(|server| server.id == id);

    if going.is_some_and(|server| server.origin == Origin::App)
        && let Err(error) = remove_key(keys_dir, id)
    {
        log::warn!("the key of {id} was not removed: {error}");
    }

    servers
        .iter()
        .filter(|server| server.id != id)
        .cloned()
        .collect()
}

/// A pin nobody reaches any more must go, or a machine rebuilt there is refused with no one to trust it.
pub fn shares_address(servers: &[Server], host: &str, port: u32, except: Option<&str>) -> bool {
    servers.iter().any(|server| {
        Some(server.id.as_str()) != except
            && server.origin == Origin::App
            && server.host == host
            && server.port == port
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, host: &str, slug: Option<&str>) -> Server {
        Server {
            id: id.into(),
            name: id.into(),
            host: host.into(),
            port: 22,
            user: "root".into(),
            origin: Origin::App,
            slug: slug.map(Into::into),
            key_path: None,
            host_fingerprint: Some("SHA256:pin".into()),
            grant: None,
        }
    }

    fn system(host: &str) -> Server {
        Server {
            origin: Origin::System,
            user: String::new(),
            host_fingerprint: None,
            ..app("sys", host, None)
        }
    }

    fn draft(key: KeyChoice) -> Draft {
        Draft {
            name: "Atelier".into(),
            slug: String::new(),
            host: "203.0.113.10".into(),
            port: 22,
            user: "root".into(),
            key,
        }
    }

    fn folder() -> tempfile::TempDir {
        tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn a_generated_key_stays_in_the_app_folder_with_its_copy_id_line() {
        let keys = folder();

        let created = add_server(&draft(KeyChoice::Generate), &[], keys.path(), &[], 1)
            .unwrap_or_else(|phrase| panic!("{phrase:?}"));

        assert_eq!(created.server.origin, Origin::App);
        assert!(
            created
                .server
                .key_path
                .as_deref()
                .is_some_and(|path| path.starts_with(&keys.path().display().to_string()))
        );
        assert!(
            created
                .public_key
                .as_deref()
                .is_some_and(|key| key.starts_with("ssh-ed25519 "))
        );
        assert!(created.copy_id.as_deref().is_some_and(
            |line| line.starts_with("ssh-copy-id -i ") && line.ends_with("root@203.0.113.10")
        ));
    }

    #[test]
    fn a_system_host_opens_no_key_and_no_name() {
        let keys = folder();

        let created = add_server(
            &draft(KeyChoice::System {
                host: "oldbox".into(),
            }),
            &[],
            keys.path(),
            &[],
            1,
        )
        .unwrap_or_else(|phrase| panic!("{phrase:?}"));

        assert_eq!(created.server.origin, Origin::System);
        assert_eq!(created.server.host, "oldbox");
        assert_eq!((created.public_key, created.server.slug), (None, None));
        assert_eq!(
            std::fs::read_dir(keys.path()).map(Iterator::count).ok(),
            Some(0)
        );
    }

    #[test]
    fn the_ssh_name_is_the_typed_word_formatted_for_a_host_line() {
        let keys = folder();
        let typed = Draft {
            slug: "Mon Atelier".into(),
            ..draft(KeyChoice::Generate)
        };

        let created = add_server(&typed, &[], keys.path(), &[], 1)
            .unwrap_or_else(|phrase| panic!("{phrase:?}"));

        assert_eq!(created.server.slug.as_deref(), Some("mon-atelier"));
    }

    #[test]
    fn the_ssh_name_comes_from_the_name_and_is_missing_when_that_word_is_taken() {
        let keys = folder();
        let taken = [app("srv-a", "198.51.100.1", Some("atelier"))];

        let created = add_server(&draft(KeyChoice::Generate), &taken, keys.path(), &[], 1)
            .unwrap_or_else(|phrase| panic!("{phrase:?}"));
        let fresh = add_server(&draft(KeyChoice::Generate), &[], keys.path(), &[], 2)
            .unwrap_or_else(|phrase| panic!("{phrase:?}"));

        assert_eq!(created.server.slug, None);
        assert_eq!(fresh.server.slug.as_deref(), Some("atelier"));
    }

    #[test]
    fn a_typed_word_that_does_not_hold_or_is_taken_is_refused() {
        let keys = folder();
        let named = |slug: &str| Draft {
            slug: slug.into(),
            ..draft(KeyChoice::Generate)
        };

        assert_eq!(
            add_server(&named("pupitre-x"), &[], keys.path(), &[], 1).err(),
            Some(Phrase::SetupSshName {
                name: "pupitre-x".into()
            })
        );
        assert_eq!(
            add_server(&named("vps"), &[], keys.path(), &["vps".into()], 1).err(),
            Some(Phrase::SetupSshNameTaken { name: "vps".into() })
        );
    }

    #[test]
    fn the_form_is_told_what_is_wrong_with_the_address_the_port_and_the_user() {
        let keys = folder();
        let with = |host: &str, port: u32, user: &str| Draft {
            host: host.into(),
            port,
            user: user.into(),
            ..draft(KeyChoice::Generate)
        };

        assert_eq!(
            add_server(&with("bad host", 22, "root"), &[], keys.path(), &[], 1).err(),
            Some(Phrase::SetupHost {
                host: "bad host".into()
            })
        );
        assert_eq!(
            add_server(&with("203.0.113.10", 0, "root"), &[], keys.path(), &[], 1).err(),
            Some(Phrase::SetupPort { port: 0 })
        );
        assert_eq!(
            add_server(
                &with("203.0.113.10", 22, "-oProxy"),
                &[],
                keys.path(),
                &[],
                1
            )
            .err(),
            Some(Phrase::SetupUser {
                user: "-oProxy".into()
            })
        );
    }

    #[test]
    fn an_ipv6_address_is_accepted() {
        let keys = folder();
        let six = Draft {
            host: "2001:db8::10".into(),
            ..draft(KeyChoice::Generate)
        };

        assert!(add_server(&six, &[], keys.path(), &[], 1).is_ok());
    }

    #[test]
    fn identifiers_never_collide() {
        let first = fresh_id(&[], 36);
        let second = fresh_id(&[app(&first, "h", None)], 36);

        assert_eq!(first, "srv-10");
        assert_eq!(second, "srv-10-1");
    }

    #[test]
    fn editing_keeps_the_pin_while_the_address_stays() {
        let servers = [app("srv-a", "198.51.100.1", None)];
        let changes = Changes {
            user: Some("dev".into()),
            ..Changes::default()
        };

        let changed = change_server(&servers, "srv-a", &changes, &[])
            .unwrap_or_else(|phrase| panic!("{phrase:?}"));

        assert_eq!(
            changed.server.host_fingerprint.as_deref(),
            Some("SHA256:pin")
        );
        assert!(!changed.host_key_dropped);
    }

    #[test]
    fn editing_the_host_forgets_the_pin_and_says_so() {
        let servers = [app("srv-a", "198.51.100.1", None)];
        let changes = Changes {
            host: Some("198.51.100.2".into()),
            ..Changes::default()
        };

        let changed = change_server(&servers, "srv-a", &changes, &[])
            .unwrap_or_else(|phrase| panic!("{phrase:?}"));

        assert_eq!(changed.server.host_fingerprint, None);
        assert!(changed.host_key_dropped);
    }

    #[test]
    fn editing_refuses_a_system_host_and_values_that_are_not_ones() {
        let servers = [app("srv-a", "198.51.100.1", None), system("oldbox")];

        assert_eq!(
            change_server(&servers, "sys", &Changes::default(), &[]).err(),
            Some(Phrase::SetupSystem)
        );
        assert_eq!(
            change_server(
                &servers,
                "srv-a",
                &Changes {
                    port: Some(70_000),
                    ..Changes::default()
                },
                &[]
            )
            .err(),
            Some(Phrase::SetupPort { port: 70_000 })
        );
        assert_eq!(
            change_server(&servers, "gone", &Changes::default(), &[]).err(),
            Some(Phrase::ServerUnknown)
        );
    }

    #[test]
    fn a_cleared_ssh_name_falls_back_to_the_server_name_and_its_own_word_is_free() {
        let servers = [
            Server {
                name: "Atelier".into(),
                ..app("srv-a", "198.51.100.1", Some("forge"))
            },
            app("srv-b", "198.51.100.2", Some("vps")),
        ];
        let slug = |typed: &str| Changes {
            slug: Some(typed.into()),
            ..Changes::default()
        };

        let cleared = change_server(&servers, "srv-a", &slug(""), &[])
            .unwrap_or_else(|phrase| panic!("{phrase:?}"));
        let own = change_server(&servers, "srv-a", &slug("forge"), &[])
            .unwrap_or_else(|phrase| panic!("{phrase:?}"));

        assert_eq!(cleared.server.slug.as_deref(), Some("atelier"));
        assert_eq!(own.server.slug.as_deref(), Some("forge"));
        assert_eq!(
            change_server(&servers, "srv-a", &slug("vps"), &[]).err(),
            Some(Phrase::SetupSshNameTaken { name: "vps".into() })
        );
    }

    #[test]
    fn removing_takes_the_key_out_of_the_app_folder() {
        let keys = folder();
        let created = add_server(&draft(KeyChoice::Generate), &[], keys.path(), &[], 1)
            .unwrap_or_else(|phrase| panic!("{phrase:?}"));
        let key = PathBuf::from(created.server.key_path.clone().unwrap_or_default());

        let left = remove_server(&created.servers, &created.server.id, keys.path());

        assert!(left.is_empty());
        assert!(!key.exists());
    }

    #[test]
    fn a_pin_address_is_shared_only_by_another_app_server() {
        let servers = [
            app("srv-a", "198.51.100.1", None),
            app("srv-b", "198.51.100.1", None),
            system("198.51.100.9"),
        ];

        assert!(shares_address(&servers, "198.51.100.1", 22, Some("srv-a")));
        assert!(!shares_address(
            &servers[..1],
            "198.51.100.1",
            22,
            Some("srv-a")
        ));
        assert!(!shares_address(&servers, "198.51.100.9", 22, None));
    }

    #[test]
    fn a_rename_keeps_a_name_and_ignores_a_blank_one() {
        let servers = [app("srv-a", "198.51.100.1", None)];

        assert_eq!(rename_server(&servers, "srv-a", " Forge ")[0].name, "Forge");
        assert_eq!(rename_server(&servers, "srv-a", "  ")[0].name, "srv-a");
    }
}
