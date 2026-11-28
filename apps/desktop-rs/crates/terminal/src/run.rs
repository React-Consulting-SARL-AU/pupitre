use agent_client::{AgentClient, Call, CallError};
use contract::schema::{
    AgentOpenParams, AgentOpenParamsKind, AgentOpenResult, CompletionsParams, CompletionsResult,
    ProjectAttachParams, ProjectAttachResult,
};

/// tmux refuses "." and ":" in a session name, and refuses an empty one.
const SESSION_MAX: usize = 80;
const NAME_PART: usize = 32;
const FOLDER_MAX: usize = 240;
const TMUX_LINES: [&str; 2] = ["tmux new-session ", "tmux attach-session "];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabKind {
    Shell,
    Agent(AgentOpenParamsKind),
}

impl TabKind {
    pub const ALL: [Self; 8] = [
        Self::Shell,
        Self::Agent(AgentOpenParamsKind::Claude),
        Self::Agent(AgentOpenParamsKind::Codex),
        Self::Agent(AgentOpenParamsKind::Cursor),
        Self::Agent(AgentOpenParamsKind::Gemini),
        Self::Agent(AgentOpenParamsKind::Copilot),
        Self::Agent(AgentOpenParamsKind::Opencode),
        Self::Agent(AgentOpenParamsKind::Hermes),
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Shell => "shell",
            Self::Agent(kind) => kind.as_str(),
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalCommand {
    pub kind: TabKind,
    /// The arguments after `tmux`, quoted for the remote shell.
    pub tmux: String,
    pub session: String,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Refused {
    #[error("no server by that name in this computer's list")]
    ServerUnknown,
    #[error("session name {0} is not one the app writes")]
    Session(String),
    #[error("no project {0} on this server")]
    ProjectUnknown(String),
    #[error("folder {0} cannot be opened")]
    Folder(String),
    #[error("an agent opens in a project")]
    AgentProject,
    #[error("the answer to {0} is not the contract's shape")]
    Shape(&'static str),
    #[error(transparent)]
    Agent(CallError),
}

impl Refused {
    /// The same phrase ids as the Electron app, for the screen to word.
    pub fn phrase(&self) -> &'static str {
        match self {
            Self::ServerUnknown => "refusal.server.unknown",
            Self::Session(_) => "refusal.terminal.session",
            Self::ProjectUnknown(_) => "refusal.project.unknown",
            Self::Folder(_) => "refusal.terminal.folder",
            Self::AgentProject => "refusal.agent.project",
            Self::Shape(_) => "refusal.agent.shape",
            Self::Agent(_) => "refusal.agent",
        }
    }
}

/// What a tab asks for; the session is the one a remembered tab carries.
#[derive(Debug, Clone, Copy)]
pub struct TerminalRequest<'a> {
    pub id: &'a str,
    pub server: &'a str,
    pub kind: TabKind,
    pub project: Option<&'a str>,
    pub session: Option<&'a str>,
    pub dir: Option<&'a str>,
}

/// What the app knows of the servers and what it asks the agent.
pub trait TerminalDeps {
    fn knows(&self, server: &str) -> bool;
    fn declares(&self, server: &str, project: &str) -> bool;
    /// The folder a project's terminal starts in.
    fn folder(&self, server: &str, project: &str) -> Option<String>;
    /// The project's own path, under which a subfolder is joined.
    fn path(&self, server: &str, project: &str) -> Option<String>;
    fn root(&self, server: &str) -> impl Future<Output = Option<String>>;
    fn agent_open(
        &self,
        server: &str,
        kind: AgentOpenParamsKind,
        project: &str,
    ) -> impl Future<Output = Result<AgentOpenResult, CallError>>;
}

fn word_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

fn path_character(character: char) -> bool {
    word_character(character) || matches!(character, '.' | '-' | '/' | '+' | '@')
}

pub fn is_session_name(value: &str) -> bool {
    (1..=SESSION_MAX).contains(&value.len())
        && value
            .chars()
            .all(|character| word_character(character) || character == '-')
}

pub fn is_subfolder(value: &str) -> bool {
    (1..=FOLDER_MAX).contains(&value.len())
        && value.chars().all(path_character)
        && !value.split('/').any(|part| part == ".." || part.is_empty())
}

fn is_folder(value: &str) -> bool {
    value.starts_with('/') && value.len() <= FOLDER_MAX + 1 && value.chars().all(path_character)
}

fn joined(base: Option<String>, dir: &str) -> Option<String> {
    base.filter(|base| is_folder(base))
        .map(|base| format!("{base}/{dir}"))
}

fn part(value: &str, fallback: &str) -> String {
    let mut name = String::new();
    let mut in_gap = false;

    for character in value.chars() {
        if word_character(character) || character == '-' {
            name.push(character);
            in_gap = false;
        } else if !in_gap {
            name.push('-');
            in_gap = true;
        }
    }

    let name: String = name.chars().take(NAME_PART).collect();

    if name.is_empty() {
        fallback.to_owned()
    } else {
        name
    }
}

/// The tab id is persisted, so the same tab reattaches with `-A` to the shell that kept running.
pub fn shell_session(project: Option<&str>, id: &str) -> String {
    format!(
        "shell-{}-{}",
        part(project.unwrap_or("server"), "server"),
        part(id, "tab")
    )
}

fn login_shell(session: &str, dir: Option<&str>) -> String {
    let mut words = vec!["new-session", "-A", "-s", session];

    if let Some(dir) = dir.filter(|dir| is_folder(dir)) {
        words.extend(["-c", dir]);
    }

    words.join(" ")
}

/// The contract promises a tmux line; anything else would run as is on the server, so it is refused.
pub fn tmux_arguments(command: &str) -> Option<&str> {
    TMUX_LINES
        .iter()
        .any(|line| command.starts_with(line))
        .then(|| &command["tmux ".len()..])
}

/// Quoted: zsh, dev's shell, would read `=name` as the path of a command; `=` makes the target exact.
pub fn process_attach(session: &str) -> Option<String> {
    is_session_name(session).then(|| format!("attach-session -t '={session}'"))
}

/// Closing a tab ends its session for good; quitting only lets go of the pipe.
pub fn kill_session(session: &str) -> Option<String> {
    is_session_name(session).then(|| format!("tmux kill-session -t '={session}'"))
}

async fn start_folder<D: TerminalDeps>(
    deps: &D,
    server: &str,
    project: Option<&str>,
    dir: Option<&str>,
) -> Option<String> {
    match (dir, project) {
        (None, Some(project)) => deps.folder(server, project),
        (None, None) => None,
        (Some(dir), Some(project)) => joined(deps.path(server, project), dir),
        (Some(dir), None) => joined(deps.root(server).await, dir),
    }
}

/// The base is always one the agent gave; the tab only ever names the rest.
pub async fn terminal_command<D: TerminalDeps>(
    request: TerminalRequest<'_>,
    deps: &D,
) -> Result<TerminalCommand, Refused> {
    let server = request.server;

    if !deps.knows(server) {
        return Err(Refused::ServerUnknown);
    }

    if let Some(session) = request.session.filter(|session| !is_session_name(session)) {
        return Err(Refused::Session(session.to_owned()));
    }

    if let Some(project) = request
        .project
        .filter(|project| !deps.declares(server, project))
    {
        return Err(Refused::ProjectUnknown(project.to_owned()));
    }

    if let Some(dir) = request.dir.filter(|dir| !is_subfolder(dir)) {
        return Err(Refused::Folder(dir.to_owned()));
    }

    match request.kind {
        TabKind::Shell => {
            let folder = start_folder(deps, server, request.project, request.dir).await;

            if let (Some(dir), None) = (request.dir, &folder) {
                return Err(Refused::Folder(dir.to_owned()));
            }

            let session = request
                .session
                .map_or_else(|| shell_session(request.project, request.id), str::to_owned);

            Ok(TerminalCommand {
                kind: TabKind::Shell,
                tmux: login_shell(&session, folder.as_deref()),
                session,
            })
        }
        TabKind::Agent(kind) => {
            let project = request.project.ok_or(Refused::AgentProject)?;
            let answer = deps
                .agent_open(server, kind, project)
                .await
                .map_err(Refused::Agent)?;
            let tmux = tmux_arguments(&answer.command).ok_or(Refused::Shape("agent.open"))?;

            if !is_session_name(&answer.session) {
                return Err(Refused::Shape("agent.open"));
            }

            Ok(TerminalCommand {
                kind: request.kind,
                tmux: tmux.to_owned(),
                session: answer.session,
            })
        }
    }
}

pub async fn open_agent(
    client: &AgentClient,
    server: &str,
    kind: AgentOpenParamsKind,
    project: &str,
) -> Result<AgentOpenResult, CallError> {
    let params = AgentOpenParams {
        kind,
        project: project.to_owned(),
    };

    client.call(server, "agent.open", params, Call::new()).await
}

/// The one source of completion: the app builds no list and reads no file itself. `path` is relative to the
/// projects root; an empty one asks for the grammar and the root.
pub async fn completions(
    client: &AgentClient,
    server: &str,
    path: &str,
) -> Result<CompletionsResult, CallError> {
    let params = CompletionsParams {
        path: Some(path.to_owned()),
    };

    client
        .call(server, "completions", params, Call::new())
        .await
}

/// The folder above the projects root, as the agent names it: where a server terminal's folders are joined.
pub fn work_root(projects_root: &str) -> Option<String> {
    let at = projects_root.rfind('/').filter(|at| *at > 0)?;

    Some(projects_root[..at].to_owned())
}

/// The Console tab watches a process's own window through a view session tmux ends with this client.
pub async fn attach_process(
    client: &AgentClient,
    server: &str,
    project: &str,
    process: &str,
) -> Result<String, Refused> {
    let params = ProjectAttachParams {
        name: project.to_owned(),
        process: process.to_owned(),
    };
    let answer: ProjectAttachResult = client
        .call(server, "project.attach", params, Call::new())
        .await
        .map_err(Refused::Agent)?;

    process_attach(&answer.session).ok_or(Refused::Shape("project.attach"))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use contract::AgentError;
    use futures::executor::block_on;

    use super::*;

    const SERVER: &str = "srv-1";
    const API: &str = "/home/dev/projects/flyleaf/api";

    #[derive(Default)]
    struct Fake {
        root: Option<String>,
        agents: HashMap<&'static str, Result<AgentOpenResult, CallError>>,
        asked: std::cell::Cell<usize>,
    }

    impl TerminalDeps for Fake {
        fn knows(&self, server: &str) -> bool {
            server == SERVER
        }

        fn declares(&self, _: &str, project: &str) -> bool {
            project == "flyleaf-api"
        }

        fn folder(&self, _: &str, _: &str) -> Option<String> {
            Some(API.to_owned())
        }

        fn path(&self, _: &str, _: &str) -> Option<String> {
            Some(API.to_owned())
        }

        async fn root(&self, _: &str) -> Option<String> {
            self.root.clone()
        }

        async fn agent_open(
            &self,
            _: &str,
            kind: AgentOpenParamsKind,
            _: &str,
        ) -> Result<AgentOpenResult, CallError> {
            self.asked.set(self.asked.get() + 1);
            self.agents.get(kind.as_str()).cloned().unwrap_or_else(|| {
                Err(CallError::Shape {
                    cmd: "agent.open".into(),
                    detail: String::new(),
                })
            })
        }
    }

    fn fake() -> Fake {
        let mut agents = HashMap::new();

        agents.insert(
            "claude",
            Ok(AgentOpenResult {
                command: format!("tmux new-session -A -s claude-flyleaf-api -c {API} claude"),
                session: "claude-flyleaf-api".into(),
            }),
        );
        agents.insert(
            "hermes",
            Err(CallError::Agent(Box::new(AgentError {
                code: "module_not_found".into(),
                message: "ai.hermes is not installed".into(),
                fix: Some("Ajoute le module ai.hermes depuis l'écran Services.".into()),
                remedy: None,
            }))),
        );
        agents.insert(
            "codex",
            Ok(AgentOpenResult {
                command: "rm -rf ~ ; tmux new-session".into(),
                session: "codex-x".into(),
            }),
        );

        Fake {
            root: Some("/home/dev".into()),
            agents,
            asked: std::cell::Cell::new(0),
        }
    }

    fn request<'a>(id: &'a str, project: Option<&'a str>, kind: TabKind) -> TerminalRequest<'a> {
        TerminalRequest {
            id,
            server: SERVER,
            kind,
            project,
            session: None,
            dir: None,
        }
    }

    fn shell<'a>(id: &'a str, project: Option<&'a str>) -> TerminalRequest<'a> {
        request(id, project, TabKind::Shell)
    }

    #[test]
    fn starts_a_projects_shell_in_its_folder_under_tmux() {
        let opened = block_on(terminal_command(
            shell("tabc1", Some("flyleaf-api")),
            &fake(),
        ));

        assert_eq!(
            opened,
            Ok(TerminalCommand {
                kind: TabKind::Shell,
                session: "shell-flyleaf-api-tabc1".into(),
                tmux: format!("new-session -A -s shell-flyleaf-api-tabc1 -c {API}"),
            })
        );
    }

    #[test]
    fn opens_the_login_shell_without_a_project_asking_the_agent_nothing() {
        let deps = fake();
        let opened = block_on(terminal_command(shell("tabc2", None), &deps)).expect("a shell");

        assert_eq!(opened.tmux, "new-session -A -s shell-server-tabc2");
        assert_eq!(deps.asked.get(), 0);
    }

    #[test]
    fn reattaches_the_remembered_session_and_names_sessions_as_tmux_accepts() {
        let remembered = TerminalRequest {
            session: Some("shell-flyleaf-api-tabc1"),
            ..shell("tabc3", Some("flyleaf-api"))
        };
        let opened = block_on(terminal_command(remembered, &fake())).expect("a shell");
        let dotted = block_on(terminal_command(shell("tab.4:x", None), &fake())).expect("a shell");

        assert_eq!(opened.session, "shell-flyleaf-api-tabc1");
        assert_eq!(dotted.session, "shell-server-tab-4-x");
    }

    #[test]
    fn refuses_a_session_a_project_or_a_server_it_does_not_know() {
        let session = TerminalRequest {
            session: Some("shell; rm -rf /"),
            ..shell("tabc5", None)
        };
        let server = TerminalRequest {
            server: "srv-parti",
            ..shell("tag6", None)
        };

        assert_eq!(
            block_on(terminal_command(session, &fake())).map_err(|refused| refused.phrase()),
            Err("refusal.terminal.session")
        );
        assert_eq!(
            block_on(terminal_command(shell("tabc6", Some("jamais-vu")), &fake())),
            Err(Refused::ProjectUnknown("jamais-vu".into()))
        );
        assert_eq!(
            block_on(terminal_command(server, &fake())),
            Err(Refused::ServerUnknown)
        );
    }

    #[test]
    fn joins_a_subfolder_under_the_project_or_the_root_never_elsewhere() {
        let in_project = TerminalRequest {
            dir: Some("src/lib"),
            ..shell("tabd1", Some("flyleaf-api"))
        };
        let in_root = TerminalRequest {
            dir: Some("projects/flyleaf"),
            ..shell("tabd2", None)
        };

        assert_eq!(
            block_on(terminal_command(in_project, &fake())).map(|command| command.tmux),
            Ok(format!(
                "new-session -A -s shell-flyleaf-api-tabd1 -c {API}/src/lib"
            ))
        );
        assert_eq!(
            block_on(terminal_command(in_root, &fake())).map(|command| command.tmux),
            Ok("new-session -A -s shell-server-tabd2 -c /home/dev/projects/flyleaf".into())
        );

        for dir in ["../secrets", "src/../../etc", "/etc", "a b; rm", ""] {
            let climbing = TerminalRequest {
                dir: Some(dir),
                ..shell("tabd3", Some("flyleaf-api"))
            };

            assert_eq!(
                block_on(terminal_command(climbing, &fake())),
                Err(Refused::Folder(dir.into()))
            );
        }

        let rootless = Fake {
            root: None,
            ..fake()
        };
        let no_root = TerminalRequest {
            dir: Some("projects"),
            ..shell("tabd4", None)
        };

        assert_eq!(
            block_on(terminal_command(no_root, &rootless)),
            Err(Refused::Folder("projects".into()))
        );
    }

    #[test]
    fn attaches_the_agents_command_and_relays_its_refusal_untouched() {
        let claude = TabKind::Agent(AgentOpenParamsKind::Claude);
        let hermes = TabKind::Agent(AgentOpenParamsKind::Hermes);
        let opened = block_on(terminal_command(
            request("tag1", Some("flyleaf-api"), claude),
            &fake(),
        ));

        assert_eq!(
            opened,
            Ok(TerminalCommand {
                kind: claude,
                session: "claude-flyleaf-api".into(),
                tmux: format!("new-session -A -s claude-flyleaf-api -c {API} claude"),
            })
        );

        let refused = block_on(terminal_command(
            request("tag3", Some("flyleaf-api"), hermes),
            &fake(),
        ));

        assert!(matches!(
            refused,
            Err(Refused::Agent(CallError::Agent(error)))
                if error.fix.as_deref() == Some("Ajoute le module ai.hermes depuis l'écran Services.")
        ));
    }

    #[test]
    fn refuses_an_agent_line_that_is_not_tmux_and_an_agent_without_project() {
        let deps = fake();
        let codex = TabKind::Agent(AgentOpenParamsKind::Codex);

        assert_eq!(
            block_on(terminal_command(
                request("tag4", Some("flyleaf-api"), codex),
                &deps
            )),
            Err(Refused::Shape("agent.open"))
        );
        assert_eq!(
            block_on(terminal_command(request("tag5", None, codex), &deps)),
            Err(Refused::AgentProject)
        );
        assert_eq!(
            block_on(terminal_command(
                request("tag6", Some("jamais-vu"), codex),
                &deps
            )),
            Err(Refused::ProjectUnknown("jamais-vu".into()))
        );
        assert_eq!(deps.asked.get(), 1);
        assert_eq!(TabKind::parse("bash -c 'rm -rf /'"), None);
        assert_eq!(
            TabKind::parse("hermes"),
            Some(TabKind::Agent(AgentOpenParamsKind::Hermes))
        );
    }

    #[test]
    fn takes_from_the_agent_only_a_line_that_runs_tmux() {
        assert_eq!(
            tmux_arguments("tmux new-session -A -s claude-web claude"),
            Some("new-session -A -s claude-web claude")
        );
        assert_eq!(tmux_arguments("rm -rf ~ ; tmux new-session"), None);
        assert_eq!(tmux_arguments("tmux kill-server"), None);
    }

    #[test]
    fn takes_the_work_root_above_the_projects_root() {
        assert_eq!(
            work_root("/home/dev/projects").as_deref(),
            Some("/home/dev")
        );
        assert_eq!(work_root("/projects"), None);
        assert_eq!(work_root(""), None);
    }

    #[test]
    fn attaches_and_kills_sessions_by_their_exact_quoted_name() {
        assert_eq!(
            process_attach("pupitre-view-1a2b").as_deref(),
            Some("attach-session -t '=pupitre-view-1a2b'")
        );
        assert_eq!(process_attach("x; rm"), None);
        assert_eq!(
            kill_session("shell-web-t1").as_deref(),
            Some("tmux kill-session -t '=shell-web-t1'")
        );
    }
}
