//! The laptop's MCP clients as `local-mcp` reads and writes them: the real ones from our own folder only, an
//! in-memory set in the demo, the Electron folder and the tests, so nobody's own configuration is touched.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use data::ssh_config::app_ssh_paths;
use local_mcp::{
    APP_MCP_SOCKET, CliRun, ClientDeps, McpEntry, app_entry, binary_dirs, first_executable,
    machine_entry,
};
use serde_json::{Value, json};

use crate::fleet::{Origin, Server};

pub const SOCKET_PATH_LIMIT: usize = 103;
const CLI_TIMEOUT: Duration = Duration::from_secs(30);
const CLI_POLL: Duration = Duration::from_millis(50);

const RUNTIME_ROOT: &str = "/tmp";

/// Why this computer cannot serve its agents, so the settings page can say what to do about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unsupported {
    System,
    Netcat,
    /// The shortest place the socket could go, still over the limit.
    SocketPath(String),
}

/// `/tmp/pupitre-<uid>`: short whatever the home, and the user's own once `private_socket_dir` has checked it.
fn runtime_dir(home: &Path) -> Option<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;

        let uid = std::fs::metadata(home).ok()?.uid();

        Some(Path::new(RUNTIME_ROOT).join(format!("pupitre-{uid}")))
    }

    #[cfg(not(unix))]
    {
        let _ = home;
        None
    }
}

/// The per-user folder under `/tmp` is made `0700`, and one someone else made or linked is refused, so no other
/// account can reach the socket.
#[cfg(unix)]
pub fn private_socket_dir(socket: &Path, home: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};

    let (Some(dir), Some(wanted)) = (socket.parent(), runtime_dir(home)) else {
        return Ok(());
    };

    if dir != wanted {
        return Ok(());
    }

    if !dir.exists() {
        std::fs::DirBuilder::new().mode(0o700).create(dir)?;
    }

    let held = std::fs::symlink_metadata(dir)?;
    let owner = std::fs::metadata(home)?.uid();

    if !held.is_dir() || held.uid() != owner || held.permissions().mode() & 0o077 != 0 {
        return Err(std::io::Error::other(format!(
            "{} is not this user's private folder",
            dir.display()
        )));
    }

    Ok(())
}

/// What the AI agents section needs besides `ClientDeps`: whether this system can serve, and what to declare.
pub trait Clients: ClientDeps + Send + Sync {
    fn unsupported(&self) -> Option<Unsupported>;

    fn supported(&self) -> bool {
        self.unsupported().is_none()
    }

    /// `names`: the SSH name each server answers to, by id.
    fn entries(&self, servers: &[Server], names: &HashMap<String, String>) -> Vec<McpEntry>;

    /// Where the app listens for the `pupitre` entry; `None` when nothing here should bind a socket.
    fn socket_path(&self) -> Option<PathBuf>;
}

fn alias(server: &Server) -> String {
    match server.origin {
        Origin::System => server.host.clone(),
        Origin::App => format!("pupitre-{}", server.id),
    }
}

/// The app's entry when `nc` and a socket path fit, then one per server, each name once.
fn entries_of(
    servers: &[Server],
    names: &HashMap<String, String>,
    nc: Option<String>,
    ssh: Option<String>,
    socket: Option<String>,
    config: &str,
) -> Vec<McpEntry> {
    let mut laid: Vec<McpEntry> = Vec::new();

    if let (Some(nc), Some(socket)) = (nc, socket) {
        laid.push(app_entry(&nc, &socket));
    }

    for server in ssh.as_ref().map_or(&[][..], |_| servers) {
        let ssh = ssh.as_deref().unwrap_or_default();
        let host = alias(server);
        let name = names
            .get(&server.id)
            .cloned()
            .unwrap_or_else(|| host.clone());
        let config = (server.origin == Origin::App).then_some(config);
        let entry = machine_entry(ssh, &name, config, &host);

        if !laid.iter().any(|held| held.name == entry.name) {
            laid.push(entry);
        }
    }

    laid
}

/// This computer's own clients, found where their installers put them.
pub struct SystemClients {
    home: PathBuf,
    folder: PathBuf,
    path: Option<String>,
}

impl SystemClients {
    pub fn new(home: PathBuf, folder: PathBuf) -> Self {
        Self {
            home,
            folder,
            path: std::env::var("PATH").ok(),
        }
    }

    fn dirs(&self) -> Vec<String> {
        binary_dirs(&self.home.display().to_string(), self.path.as_deref())
    }

    fn binary(&self, name: &str) -> Option<String> {
        first_executable(name, &self.dirs(), |path| executable(Path::new(path)))
    }

    /// The link, then the data folder, then a short per-user folder: a long home makes the first two exceed what a
    /// socket path may hold.
    fn socket_candidates(&self) -> Vec<String> {
        let paths = app_ssh_paths(&self.folder, &self.home);

        [paths.link, paths.root]
            .into_iter()
            .filter(|dir| dir.exists())
            .chain(runtime_dir(&self.home))
            .map(|dir| dir.join(APP_MCP_SOCKET).display().to_string())
            .collect()
    }

    fn socket(&self) -> Option<String> {
        self.socket_candidates()
            .into_iter()
            .find(|path| path.len() <= SOCKET_PATH_LIMIT)
    }

    fn config(&self) -> String {
        let paths = app_ssh_paths(&self.folder, &self.home);

        if paths.link.exists() {
            paths.link.join("ssh").join("config")
        } else {
            paths.config_path
        }
        .display()
        .to_string()
    }
}

#[cfg(unix)]
fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;

    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn executable(path: &Path) -> bool {
    path.is_file()
}

impl ClientDeps for SystemClients {
    fn claude_cli(&self) -> Option<String> {
        self.binary("claude")
    }

    fn codex_cli(&self) -> Option<String> {
        self.binary("codex")
    }

    fn claude_desktop_config(&self) -> Option<String> {
        let dir = if cfg!(target_os = "macos") {
            self.home
                .join("Library")
                .join("Application Support")
                .join("Claude")
        } else {
            self.home.join(".config").join("Claude")
        };

        dir.exists()
            .then(|| dir.join("claude_desktop_config.json").display().to_string())
    }

    fn claude_code_config(&self) -> String {
        self.home.join(".claude.json").display().to_string()
    }

    /// A CLI that hangs is killed: the section waits on it, and nobody may be at the computer.
    fn run(&self, file: &str, args: &[String]) -> CliRun {
        let spawned = Command::new(file)
            .args(args)
            .env("PATH", self.dirs().join(":"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = spawned else {
            return CliRun {
                code: Some(1),
                stdout: String::new(),
            };
        };
        let began = Instant::now();

        while began.elapsed() < CLI_TIMEOUT {
            if let Ok(Some(_)) = child.try_wait() {
                break;
            }

            std::thread::sleep(CLI_POLL);
        }

        let _ = child.kill();

        child.wait_with_output().map_or(
            CliRun {
                code: Some(1),
                stdout: String::new(),
            },
            |output| CliRun {
                code: output.status.code(),
                stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            },
        )
    }

    fn read_file(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn write_file(&self, path: &str, content: &str) {
        if let Err(error) = std::fs::write(path, content) {
            log::warn!("{path} was not written: {error}");
        }
    }
}

impl Clients for SystemClients {
    fn unsupported(&self) -> Option<Unsupported> {
        if !cfg!(unix) {
            return Some(Unsupported::System);
        }

        if self.binary("nc").is_none() {
            return Some(Unsupported::Netcat);
        }

        if self.socket().is_none() {
            let shortest = self
                .socket_candidates()
                .into_iter()
                .min_by_key(String::len)
                .unwrap_or_default();

            return Some(Unsupported::SocketPath(shortest));
        }

        None
    }

    fn entries(&self, servers: &[Server], names: &HashMap<String, String>) -> Vec<McpEntry> {
        entries_of(
            servers,
            names,
            self.binary("nc"),
            self.binary("ssh"),
            self.socket(),
            &self.config(),
        )
    }

    fn socket_path(&self) -> Option<PathBuf> {
        self.socket().map(PathBuf::from)
    }
}

const CLAUDE: &str = "/demo/bin/claude";
const CODEX: &str = "/demo/bin/codex";
const CLAUDE_CODE_CONFIG: &str = "/demo/.claude.json";
const CLAUDE_DESKTOP_CONFIG: &str = "/demo/Claude/claude_desktop_config.json";

/// Three clients held in memory, their CLIs answered here: what `--demo` shows and what the tests drive.
#[derive(Default)]
pub struct RunClients {
    files: Mutex<HashMap<String, String>>,
    codex: Mutex<BTreeMap<String, Value>>,
}

impl RunClients {
    fn files(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn codex(&self) -> MutexGuard<'_, BTreeMap<String, Value>> {
        self.codex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn claude_servers(&self) -> serde_json::Map<String, Value> {
        self.files()
            .get(CLAUDE_CODE_CONFIG)
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .and_then(|document| document.get("mcpServers").cloned())
            .and_then(|servers| servers.as_object().cloned())
            .unwrap_or_default()
    }

    fn set_claude_servers(&self, servers: serde_json::Map<String, Value>) {
        let text = json!({ "mcpServers": servers }).to_string();

        self.files().insert(CLAUDE_CODE_CONFIG.to_owned(), text);
    }
}

/// `mcp add [--scope user] <name> -- <command> <args…>` as both CLIs take it.
fn added(args: &[String]) -> Option<(String, Value)> {
    let split = args.iter().position(|arg| arg == "--")?;
    let name = args[..split].last()?.clone();
    let command = args.get(split + 1)?.clone();
    let rest: Vec<String> = args[split + 2..].to_vec();

    Some((name, json!({ "command": command, "args": rest })))
}

impl ClientDeps for RunClients {
    fn claude_cli(&self) -> Option<String> {
        Some(CLAUDE.to_owned())
    }

    fn codex_cli(&self) -> Option<String> {
        Some(CODEX.to_owned())
    }

    fn claude_desktop_config(&self) -> Option<String> {
        Some(CLAUDE_DESKTOP_CONFIG.to_owned())
    }

    fn claude_code_config(&self) -> String {
        CLAUDE_CODE_CONFIG.to_owned()
    }

    fn run(&self, file: &str, args: &[String]) -> CliRun {
        let verb = args.get(1).map(String::as_str);
        let done = |stdout: String| CliRun {
            code: Some(0),
            stdout,
        };

        match (file, verb) {
            (CODEX, Some("list")) => {
                let listing: Vec<Value> = self
                    .codex()
                    .iter()
                    .map(|(name, transport)| json!({ "name": name, "transport": transport }))
                    .collect();

                done(Value::Array(listing).to_string())
            }
            (_, Some("remove")) => {
                let name = args.last().cloned().unwrap_or_default();

                if file == CODEX {
                    self.codex().remove(&name);
                } else {
                    let mut servers = self.claude_servers();

                    servers.remove(&name);
                    self.set_claude_servers(servers);
                }

                done(String::new())
            }
            (_, Some("add")) => {
                let Some((name, entry)) = added(args) else {
                    return CliRun {
                        code: Some(1),
                        stdout: String::new(),
                    };
                };

                if file == CODEX {
                    self.codex().insert(name, entry);
                } else {
                    let mut servers = self.claude_servers();

                    servers.insert(name, entry);
                    self.set_claude_servers(servers);
                }

                done(String::new())
            }
            _ => done(String::new()),
        }
    }

    fn read_file(&self, path: &str) -> Option<String> {
        self.files().get(path).cloned()
    }

    fn write_file(&self, path: &str, content: &str) {
        self.files().insert(path.to_owned(), content.to_owned());
    }
}

impl Clients for RunClients {
    fn unsupported(&self) -> Option<Unsupported> {
        (!cfg!(unix)).then_some(Unsupported::System)
    }

    fn entries(&self, servers: &[Server], names: &HashMap<String, String>) -> Vec<McpEntry> {
        entries_of(
            servers,
            names,
            Some("/usr/bin/nc".to_owned()),
            Some("/usr/bin/ssh".to_owned()),
            Some("/demo/pupitre/mcp.sock".to_owned()),
            "/demo/pupitre/ssh/config",
        )
    }

    fn socket_path(&self) -> Option<PathBuf> {
        None
    }
}

#[cfg(test)]
mod tests {
    use local_mcp::sync_clients;

    use super::*;

    fn server(id: &str, origin: Origin) -> Server {
        Server {
            id: id.to_owned(),
            name: id.to_owned(),
            host: format!("{id}.example"),
            port: 22,
            user: "dev".to_owned(),
            origin,
            slug: None,
            key_path: None,
            grant: None,
        }
    }

    #[test]
    fn the_app_and_each_machine_are_declared_once_and_only_app_servers_get_the_config() {
        let names = HashMap::from([("a1".to_owned(), "atelier".to_owned())]);
        let laid = entries_of(
            &[server("a1", Origin::App), server("b2", Origin::System)],
            &names,
            Some("/usr/bin/nc".to_owned()),
            Some("/usr/bin/ssh".to_owned()),
            Some("/data/mcp.sock".to_owned()),
            "/data/ssh/config",
        );
        let names: Vec<&str> = laid.iter().map(|entry| entry.name.as_str()).collect();

        assert_eq!(names, ["pupitre", "pupitre-atelier", "pupitre-b2-example"]);
        assert!(laid[1].args.contains(&"-F".to_owned()));
        assert!(!laid[2].args.contains(&"-F".to_owned()));
    }

    #[test]
    fn the_run_clients_answer_like_the_real_ones() {
        let clients = RunClients::default();
        let wanted = clients.entries(&[server("a1", Origin::App)], &HashMap::new());

        let laid = sync_clients(Some(&wanted), &clients);

        assert!(
            laid.iter()
                .all(|client| client.found && client.problem.is_none())
        );
        assert!(laid.iter().all(|client| client.declared.len() == 2));

        let cleared = sync_clients(Some(&[]), &clients);

        assert!(cleared.iter().all(|client| client.declared.is_empty()));
    }
}
