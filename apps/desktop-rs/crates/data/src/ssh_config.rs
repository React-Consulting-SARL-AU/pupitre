use std::collections::{HashMap, HashSet};
use std::net::Ipv6Addr;
use std::path::{Component, Path, PathBuf};

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

const SLUG_LIMIT: usize = 63;

/// The SSH name typed for a server, folded to what a `Host` line accepts; `pupitre-` stays the aliases' own.
pub fn ssh_slug(typed: &str) -> Option<String> {
    let folded: String = typed
        .nfd()
        .filter(|c| !is_combining_mark(*c))
        .collect::<String>()
        .to_lowercase();

    let mut dashed = String::new();
    let mut in_gap = false;

    for c in folded.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' {
            dashed.push(c);
            in_gap = false;
        } else if !in_gap {
            dashed.push('-');
            in_gap = true;
        }
    }

    let cut: String = dashed.trim_matches('-').chars().take(SLUG_LIMIT).collect();
    let slug = cut.trim_matches('-');

    (!slug.is_empty() && !slug.starts_with("pupitre-")).then(|| slug.to_owned())
}

pub const CONTROL_PATH_LIMIT: usize = 104;
const CONTROL_HASH_LENGTH: usize = 40;
const CONTROL_TEMP_SUFFIX: usize = 11;
const DEFAULT_PORT: u32 = 22;
const LINK_DIR: &str = ".pupitre";
const HOST_MAX: usize = 253;
const LABEL_MAX: usize = 63;
const USER_MAX: usize = 32;

const HEADER: &str = "# Written by Pupitre. Your own ~/.ssh/config is never touched.\n# Passed to ssh with -F: nothing here leaks into your system configuration.\n\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    App,
    System,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SshServer {
    pub id: String,
    pub host: String,
    pub port: u32,
    pub user: String,
    pub origin: Origin,
    pub slug: Option<String>,
    pub key_path: Option<PathBuf>,
    pub host_fingerprint: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SshPaths {
    pub root: PathBuf,
    pub dir: PathBuf,
    pub config_path: PathBuf,
    pub known_hosts_path: PathBuf,
    pub keys_dir: PathBuf,
    /// The whitespace-free way into `root`, for the readers that split on spaces.
    pub link: PathBuf,
}

/// `Pupitre Dev (app.pupitre.studio)` becomes `pupitre-dev-app-pupitre-studio`.
fn link_name(root: &Path) -> String {
    let base = root
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();

    let mut dashed = String::new();
    let mut in_gap = false;

    for c in base.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            dashed.push(c);
            in_gap = false;
        } else if !in_gap {
            dashed.push('-');
            in_gap = true;
        }
    }

    let dashed = dashed.strip_prefix('-').unwrap_or(&dashed);

    dashed.strip_suffix('-').unwrap_or(dashed).to_owned()
}

pub fn app_ssh_paths(root: &Path, home: &Path) -> SshPaths {
    let dir = root.join("ssh");

    SshPaths {
        config_path: dir.join("config"),
        known_hosts_path: dir.join("known_hosts"),
        keys_dir: root.join("keys"),
        link: home.join(LINK_DIR).join(link_name(root)),
        root: root.to_path_buf(),
        dir,
    }
}

/// Named by identifier rather than address, since an address can move.
pub fn alias(server: &SshServer) -> String {
    match server.origin {
        Origin::System => server.host.clone(),
        Origin::App => format!("pupitre-{}", server.id),
    }
}

/// A chosen SSH name already claimed by a system host, an alias or an earlier server falls back to the alias.
pub fn ssh_names(servers: &[SshServer], reserved: &[String]) -> HashMap<String, String> {
    let mut taken: HashSet<String> = reserved
        .iter()
        .cloned()
        .chain(servers.iter().map(alias))
        .collect();
    let mut names = HashMap::new();

    for server in servers {
        let name = match (&server.origin, &server.slug) {
            (Origin::System, _) => server.host.clone(),
            (Origin::App, Some(slug)) if !slug.is_empty() && !taken.contains(slug) => {
                taken.insert(slug.clone());
                slug.clone()
            }
            _ => alias(server),
        };

        names.insert(server.id.clone(), name);
    }

    names
}

pub fn known_hosts_key(host: &str, port: u32) -> String {
    if port == DEFAULT_PORT {
        host.to_owned()
    } else {
        format!("[{host}]:{port}")
    }
}

/// In /tmp: the app's data folder and macOS's per-user temp eat most of the 104-char socket path budget.
pub fn control_dir(uid: u32, tmp: &Path) -> PathBuf {
    tmp.join(format!("pupitre-{uid}"))
}

/// `%C` hashes the account too: ssh picks a master by socket alone, and a root session must not serve dev.
pub fn control_path(dir: &Path) -> PathBuf {
    dir.join("%C")
}

pub fn control_path_fits(dir: &Path) -> bool {
    control_path(dir).as_os_str().len() - "%C".len() + CONTROL_HASH_LENGTH + CONTROL_TEMP_SUFFIX
        < CONTROL_PATH_LIMIT
}

/// ssh reads a bare argument up to the first space and then refuses the whole file.
pub fn argument(value: &str) -> String {
    if value.chars().any(char::is_whitespace) {
        format!("\"{value}\"")
    } else {
        value.to_owned()
    }
}

fn through(paths: &SshPaths, link: Option<&Path>, path: &Path) -> PathBuf {
    let Some(link) = link else {
        return path.to_path_buf();
    };

    match path.strip_prefix(&paths.root) {
        Ok(inside) if !inside.components().any(|part| part == Component::ParentDir) => {
            link.join(inside)
        }
        _ => path.to_path_buf(),
    }
}

fn is_dns_label(label: &str) -> bool {
    let bytes = label.as_bytes();
    let edge = |byte: &u8| byte.is_ascii_alphanumeric();

    !bytes.is_empty()
        && bytes.len() <= LABEL_MAX
        && bytes.first().is_some_and(edge)
        && bytes.last().is_some_and(edge)
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_' || *byte == b'-')
}

pub fn is_ssh_host(value: &str) -> bool {
    value.len() <= HOST_MAX
        && (value.split('.').all(is_dns_label) || value.parse::<Ipv6Addr>().is_ok())
}

pub fn is_ssh_user(value: &str) -> bool {
    let bytes = value.as_bytes();

    !bytes.is_empty()
        && bytes.len() <= USER_MAX
        && (bytes[0].is_ascii_alphabetic() || bytes[0] == b'_')
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_' || *byte == b'-')
}

fn is_host_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn is_safe_path(path: &str) -> bool {
    !path.chars().any(|c| c.is_control() || c == '"')
}

/// Checked again at the last moment: a newline or a quote here would become a directive of its own.
fn fit_for_config(server: &SshServer, names: &[String], files: &[String]) -> bool {
    is_ssh_host(&server.host)
        && is_ssh_user(&server.user)
        && (1..=65_535).contains(&server.port)
        && names.iter().all(|name| is_host_name(name))
        && files.iter().all(|file| is_safe_path(file))
}

pub struct RenderOptions<'a> {
    pub multiplexes: bool,
    pub control: Option<&'a Path>,
    pub reserved: &'a [String],
    pub link: Option<&'a Path>,
}

fn block(
    server: &SshServer,
    name: &str,
    paths: &SshPaths,
    options: &RenderOptions,
) -> Option<String> {
    let own = alias(server);
    let names = if name == own {
        vec![own]
    } else {
        vec![own, name.to_owned()]
    };

    let identity = server.key_path.as_deref().map(|key| {
        through(paths, options.link, key)
            .to_string_lossy()
            .into_owned()
    });
    let known_hosts = through(paths, options.link, &paths.known_hosts_path)
        .to_string_lossy()
        .into_owned();
    let socket = options
        .control
        .filter(|_| options.multiplexes)
        .map(|dir| control_path(dir).to_string_lossy().into_owned());

    let files: Vec<String> = [identity.clone(), Some(known_hosts.clone()), socket.clone()]
        .into_iter()
        .flatten()
        .collect();

    if !fit_for_config(server, &names, &files) {
        return None;
    }

    let mut lines = vec![
        format!("Host {}", names.join(" ")),
        format!("  HostName {}", server.host),
        format!("  Port {}", server.port),
        format!("  User {}", server.user),
    ];

    if let Some(identity) = identity {
        lines.push(format!("  IdentityFile {}", argument(&identity)));
    }

    lines.push("  IdentitiesOnly yes".to_owned());
    lines.push(format!("  UserKnownHostsFile {}", argument(&known_hosts)));
    lines.push(format!(
        "  StrictHostKeyChecking {}",
        if server
            .host_fingerprint
            .as_deref()
            .is_some_and(|pin| !pin.is_empty())
        {
            "yes"
        } else {
            "accept-new"
        }
    ));

    if let Some(socket) = socket {
        lines.push("  ControlMaster auto".to_owned());
        lines.push(format!("  ControlPath {}", argument(&socket)));
        lines.push("  ControlPersist 10m".to_owned());
    }

    lines.push("  ServerAliveInterval 30".to_owned());

    Some(format!("{}\n", lines.join("\n")))
}

/// System hosts get no block and their names are reserved: once included, ours would answer in their place.
pub fn render_ssh_config(
    servers: &[SshServer],
    paths: &SshPaths,
    options: &RenderOptions,
) -> String {
    let names = ssh_names(servers, options.reserved);

    let blocks: Vec<String> = servers
        .iter()
        .filter(|server| server.origin == Origin::App)
        .filter_map(|server| {
            let name = names
                .get(&server.id)
                .cloned()
                .unwrap_or_else(|| alias(server));

            block(server, &name, paths, options)
        })
        .collect();

    format!("{HEADER}{}", blocks.join("\n"))
}

pub fn ssh_args(server: &SshServer, paths: &SshPaths) -> Vec<String> {
    match server.origin {
        Origin::System => vec![server.host.clone()],
        Origin::App => vec![
            "-F".to_owned(),
            paths.config_path.to_string_lossy().into_owned(),
            alias(server),
        ],
    }
}

pub fn read_system_hosts(text: &str) -> Vec<String> {
    let mut hosts: Vec<String> = Vec::new();

    for line in text.split('\n') {
        let trimmed = line.trim_start();
        let Some(keyword) = trimmed
            .get(..4)
            .filter(|word| word.eq_ignore_ascii_case("host"))
        else {
            continue;
        };

        let rest = &trimmed[keyword.len()..];

        if !rest.starts_with(char::is_whitespace) || rest.trim().is_empty() {
            continue;
        }

        for name in rest.split_whitespace() {
            let pattern = name.contains('*') || name.contains('?') || name.starts_with('!');

            if !pattern && !hosts.iter().any(|held| held == name) {
                hosts.push(name.to_owned());
            }
        }
    }

    hosts
}
