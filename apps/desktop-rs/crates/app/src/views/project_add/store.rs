use std::sync::Arc;
use std::time::{Duration, Instant};

use agent_client::{AgentClient, Call, CallError};
use contract::naming::{Naming, WebNames};
use contract::schema::{
    CompletionsResult, DbUrlResult, FsListParams, FsListResult, FsMkdirParams, FsMkdirResult,
    FsStatResultKind, PORT_SPAN_CAPABILITY, PROJECT_BARE_CAPABILITY, PROJECT_DIR_CAPABILITY,
    PROJECT_REPO_CAPABILITY, ProjectAddParams, ProjectAddResult, ProjectDetectParams,
    ProjectDetectParams0, ProjectDetectParams1, ProjectDetectResult, ProjectInstallResult,
    ProjectNaming, ProjectPullResult, ProjectRemoveResult, ProjectUpdateParams,
    ProjectUpdateParamsPatch,
};
use contract::{
    ActionResult, AgentError, Project, ProjectLogsParams, ProjectLogsResult, ProjectName,
    ProjectState, ProjectTarget, ProjectsList,
};
use futures::StreamExt;
use futures::channel::mpsc;
use futures::future::select;
use gpui::{App, Context, Entity, Task};
use platform::GithubRepo;

use crate::i18n::{fill, t};
use crate::looks::state_word;
use crate::stores::load::Load;
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::dashboard::DashboardStore;
use crate::views::project::config::project_of;
use crate::views::project::dns::{publish, records, release};
use crate::views::project::folder::{FolderProblem, cleaned, folder_problem, folders, under};
use crate::views::project::forget;
use crate::views::project::ports::{FIRST_PORT, Held, RowProblem, held_by, hostnames_of};
use crate::views::project::process_card::ProcessForm;
use crate::views::project::processes::{
    Edit, Exposure, ProcessDraft, ProcessProblem, SetAside, SpanProblem, applied, exposure_of,
    first_process, follow_processes, new_span, nothing_detected, on_free_ports, process_patches,
    process_problem, process_requests, processes_from_detection, processes_from_project,
    processes_ready, published_names, row_problems, span_problem,
};
use crate::views::project::web_names::{
    Affix, ServerNames, TypedNaming, read_server_names, web_names,
};
use crate::views::project_add::attempts::Attempts;
use crate::views::project_add::github::{self, Kept, Repos, digest, source, token};

const LOG_KEPT: usize = 500;
const TAIL: i64 = 200;
const SETTLE_POLL: Duration = Duration::from_secs(2);

/// About a minute of polling; a slower start is not a failure, the outcome keeps following the state.
pub const SETTLE_READS: usize = 30;

pub fn name_refused(name: &str) -> bool {
    let mut characters = name.chars();

    !name.is_empty()
        && !(characters
            .next()
            .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit())
            && characters.all(|rest| {
                rest.is_ascii_lowercase() || rest.is_ascii_digit() || "._-".contains(rest)
            }))
}

fn is_git_source(value: &str) -> bool {
    let trimmed = value.trim();
    let scp_like = trimmed
        .split_once(':')
        .is_some_and(|(head, _)| head.contains('@') && !head.contains('/') && !head.contains(' '));

    ["http://", "https://", "ssh://", "git://"]
        .iter()
        .any(|scheme| trimmed.starts_with(scheme))
        || scp_like
        || trimmed.ends_with(".git")
}

/// Unfit characters become dashes rather than vanish, so two repositories never share a name.
pub fn name_from_source(value: &str) -> String {
    let trimmed = value.trim().trim_end_matches('/');
    let segment = trimmed.rsplit(['/', ':']).next().unwrap_or_default();
    let stem = segment
        .strip_suffix(".git")
        .or_else(|| segment.strip_suffix(".GIT"))
        .unwrap_or(segment);
    let mut name = String::with_capacity(stem.len());

    for character in stem.to_lowercase().chars() {
        let fit = character.is_ascii_lowercase()
            || character.is_ascii_digit()
            || "._-".contains(character);

        if fit && !(character == '-' && name.ends_with('-')) {
            name.push(character);
        } else if !fit && !name.ends_with('-') {
            name.push('-');
        }
    }

    name.trim_start_matches(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
        .trim_end_matches(['-', '.', '_'])
        .to_owned()
}

pub fn folder_from_source(value: &str, name: &str) -> String {
    if is_git_source(value) {
        return name.to_owned();
    }

    let cleaned = value.trim().trim_start_matches('/').trim_end_matches('/');

    if cleaned.is_empty() || cleaned.contains("..") {
        name.to_owned()
    } else {
        cleaned.to_owned()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    Github,
    Git,
    Dir,
}

/// Puts a git identity and a key on the machine: without it a private clone fails.
pub const GITHUB_TOOL: &str = "tool.github";

/// The new folder's name while the dialog asks it, and the agent's refusal under it.
#[derive(Default)]
pub struct FolderNaming {
    pub name: String,
    pub refusal: Option<CallError>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Source,
    Config,
}

// "publish" follows "add" directly: a failed clone or install is no reason to leave the route unwritten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhaseId {
    Add,
    Publish,
    Sources,
    Install,
    Up,
    Logs,
}

pub const PHASES: [PhaseId; 6] = [
    PhaseId::Add,
    PhaseId::Publish,
    PhaseId::Sources,
    PhaseId::Install,
    PhaseId::Up,
    PhaseId::Logs,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhaseStatus {
    Pending,
    Running,
    Ok,
    Skip,
    Fail,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Phase {
    pub id: PhaseId,
    pub status: PhaseStatus,
    pub detail: Option<String>,
    /// Refused by the agent after the row was written: the phase still stands.
    pub warnings: Vec<String>,
}

/// A project that starts nothing has no dependency to install, no start to wait for and no journal.
fn pending(bare: bool) -> Vec<Phase> {
    PHASES
        .into_iter()
        .filter(|id| !bare || matches!(id, PhaseId::Add | PhaseId::Sources))
        .map(|id| Phase {
            id,
            status: PhaseStatus::Pending,
            detail: None,
            warnings: Vec::new(),
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub kind: SourceKind,
    /// A repository address, or a folder relative to the projects root.
    pub source: String,
    /// Cloning a private repository needs the GitHub module.
    pub private_repo: bool,
    /// Empty means the repository's own default branch.
    pub branch: String,
    pub name: String,
    /// The folder grouping the project, for a clone: an existing folder is already where it is.
    pub folder: String,
    pub dir: String,
    /// The first one is the main one.
    pub processes: Vec<ProcessDraft>,
    pub naming: TypedNaming,
    pub start_now: bool,
    pub boot: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Edited {
    name: bool,
    /// Once the reader edits the list, a detection no longer replaces it.
    processes: bool,
}

pub struct Known {
    pub projects: Vec<Project>,
    /// The agent announced port spans in its hello; an older one is sent none.
    pub spans: bool,
    /// The agent takes a project without a process; an older one refuses the empty list.
    pub bare: bool,
    /// The agent moves the folder, and changes the repository, of a project it already holds.
    pub moves: bool,
    pub repos: bool,
}

/// What puts the project in the registry: once a first run declared it, the next one corrects it there.
#[derive(Debug, PartialEq)]
pub enum Declaration {
    Add(ProjectAddParams),
    Update(Box<ProjectUpdateParams>),
    /// The agent cannot turn the declared project into this one: a new name, or a change it does not take.
    Replace {
        name: String,
        params: ProjectAddParams,
    },
}

pub enum Detection {
    Idle,
    /// No branch means the repository's default one.
    Reading {
        source: String,
        branch: Option<String>,
    },
    Read {
        source: String,
        result: ProjectDetectResult,
    },
    Failed {
        error: CallError,
    },
}

/// `path` is relative to the projects root, like a project's `dir`, and browsing never leaves it.
pub struct Folders {
    pub path: String,
    pub list: Load<Vec<String>>,
}

pub enum Run {
    Idle,
    Running,
    Done {
        name: String,
        state: ProjectState,
        url: Option<String>,
    },
    Failed {
        phase: PhaseId,
        error: CallError,
    },
}

/// One creation: its form, then its run. A detour to the settings keeps the draft; another project is another entity.
pub struct ProjectAdd {
    client: Arc<AgentClient>,
    pub server: String,
    pub known: Load<Known>,
    pub draft: Draft,
    edited: Edited,
    /// The processes came from a project the agent already knows.
    pub detected: bool,
    /// The project as this creation put it on the server, once its first step went through.
    pub registered: Option<Project>,
    aside: SetAside,
    /// The reader came back to this form: what it declared may be gone, or fixed, since.
    returning: bool,
    pub detection: Detection,
    pub step: Step,
    pub repos: Repos,
    kept: Option<Kept>,
    pub repo_filter: String,
    /// The list unfolds under the search while it has the focus.
    pub repos_open: bool,
    /// A picked repository folds to its summary until the reader asks for another.
    pub repos_changing: bool,
    pub folders: Option<Folders>,
    pub folder_naming: Option<FolderNaming>,
    /// The projects root the agent named, read once per server.
    projects_folder: Option<String>,
    pub exposure: Option<Exposure>,
    /// None until the server's exposure answered.
    pub server_names: Option<ServerNames>,
    pub phases: Vec<Phase>,
    pub logs: Vec<String>,
    pub run: Run,
    pub settle: Duration,
    work: Option<Task<()>>,
    withdrawing: Option<Task<()>>,
    reading: Option<Task<()>>,
    browsing: Option<Task<()>>,
    detecting: Option<Task<()>>,
    listing: Option<Task<()>>,
    making: Option<Task<()>>,
    following: Option<Task<()>>,
}

fn empty_draft() -> Draft {
    Draft {
        kind: SourceKind::Github,
        source: String::new(),
        private_repo: false,
        branch: String::new(),
        name: String::new(),
        folder: String::new(),
        dir: String::new(),
        processes: vec![first_process(FIRST_PORT, true)],
        naming: TypedNaming::default(),
        start_now: true,
        boot: false,
    }
}

fn gone(error: &CallError) -> bool {
    matches!(error, CallError::Agent(said) if said.code == "project_not_found")
}

/// A declaration the agent refused, and whether the project it was to replace is already off the server.
struct Undeclared {
    error: CallError,
    removed: bool,
}

async fn declare(
    client: &AgentClient,
    server: &str,
    declaration: Declaration,
) -> Result<ProjectAddResult, Undeclared> {
    let (params, removed) = match declaration {
        Declaration::Add(params) => (params, false),
        Declaration::Update(params) => {
            return client
                .call::<ProjectAddResult>(server, "project.update", *params, Call::new())
                .await
                .map_err(|error| Undeclared {
                    error,
                    removed: false,
                });
        }
        Declaration::Replace { name, params } => {
            let answer = client
                .call::<ProjectRemoveResult>(
                    server,
                    "project.remove",
                    ProjectName { name },
                    Call::new(),
                )
                .await;

            if let Some(error) = answer.err().filter(|error| !gone(error)) {
                return Err(Undeclared {
                    error,
                    removed: false,
                });
            }

            (params, true)
        }
    };

    client
        .call::<ProjectAddResult>(server, "project.add", params, Call::new())
        .await
        .map_err(|error| Undeclared { error, removed })
}

impl ProcessForm for ProjectAdd {
    fn edit(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let touched = edit.touches_processes();
        let next = self
            .aside
            .given_back(&edit, &self.draft.processes)
            .unwrap_or_else(|| {
                applied(
                    &self.draft.processes,
                    edit,
                    &self.held(),
                    self.exposure.is_some(),
                    new_span(self.spans()),
                )
            });

        self.refresh(
            Draft {
                processes: next,
                ..self.draft.clone()
            },
            Edited {
                processes: self.edited.processes || touched,
                ..self.edited
            },
            cx,
        );
    }
}

impl ProjectAdd {
    /// The creation on screen, on the active server.
    pub fn get(cx: &mut App) -> Option<Entity<Self>> {
        Some(Attempts::get(cx)?.read(cx).current())
    }

    pub fn new(client: Arc<AgentClient>, server: String, cx: &mut Context<Self>) -> Self {
        let mut form = Self {
            client,
            server,
            known: Load::Loading,
            draft: empty_draft(),
            edited: Edited::default(),
            detected: false,
            registered: None,
            aside: SetAside::default(),
            returning: false,
            detection: Detection::Idle,
            step: Step::Source,
            repos: Repos::Idle,
            kept: None,
            repo_filter: String::new(),
            repos_open: false,
            repos_changing: false,
            folders: None,
            folder_naming: None,
            projects_folder: None,
            exposure: None,
            server_names: None,
            phases: pending(false),
            logs: Vec::new(),
            run: Run::Idle,
            settle: SETTLE_POLL,
            work: None,
            withdrawing: None,
            reading: None,
            browsing: None,
            detecting: None,
            listing: None,
            making: None,
            following: None,
        };

        form.prepare(cx);
        form.load_repos(false, cx);
        form
    }

    /// What the server holds now. The previous reading stays on screen until the new one lands.
    pub fn prepare(&mut self, cx: &mut Context<Self>) {
        let host = Servers::get(cx)
            .read(cx)
            .server()
            .map(|server| server.host.clone())
            .unwrap_or_default();
        let services = Snapshot::get(cx)
            .read(cx)
            .of(Some(&self.server))
            .map(|snapshot| snapshot.services.clone())
            .unwrap_or_default();
        let client = self.client.clone();
        let server = self.server.clone();

        self.exposure = exposure_of(&services, &host);

        if self.known.ready().is_none() {
            self.known = Load::Loading;
        }

        cx.notify();

        let exposed = self.exposure.is_some();

        self.reading = Some(cx.spawn(async move |this, cx| {
            let answer = client
                .call::<ProjectsList>(&server, "project.list", serde_json::json!({}), Call::new())
                .await;
            let hello = client.session(&server);
            let named = |capability: &str| {
                hello
                    .as_ref()
                    .is_some_and(|hello| hello.capabilities.iter().any(|held| held == capability))
            };
            let allows =
                |capability: &str| hello.as_ref().is_some_and(|hello| hello.allows(capability));
            let (spans, bare) = (named(PORT_SPAN_CAPABILITY), allows(PROJECT_BARE_CAPABILITY));
            let (moves, repos) = (
                allows(PROJECT_DIR_CAPABILITY),
                allows(PROJECT_REPO_CAPABILITY),
            );

            let names = if exposed && answer.is_ok() {
                read_server_names(&client, &server).await
            } else {
                None
            };

            let _ = this.update(cx, |form, cx| {
                let renamed =
                    form.exposure.is_none() || (names.is_some() && names != form.server_names);

                if renamed {
                    form.server_names = names;
                }

                form.known = Load::from_answer(answer.map(|list| Known {
                    projects: list.projects,
                    spans,
                    bare,
                    moves,
                    repos,
                }));

                if std::mem::take(&mut form.returning) && form.outdated() {
                    return form.reset(cx);
                }

                if !form.edited.processes && form.known.ready().is_some() {
                    let processes =
                        on_free_ports(&form.draft.processes, &form.held(), new_span(spans));

                    form.refresh(
                        Draft {
                            processes,
                            ..form.draft.clone()
                        },
                        form.edited,
                        cx,
                    );
                } else if renamed {
                    form.refresh(form.draft.clone(), form.edited, cx);
                }

                cx.notify();
            });
        }));
    }

    /// The screen opens again on this form.
    pub fn come_back(&mut self, cx: &mut Context<Self>) {
        self.returning = true;
        self.prepare(cx);
    }

    /// The project this creation declared was removed since, or the failed run was fixed elsewhere: nothing left to finish.
    fn outdated(&self) -> bool {
        let (Some(own), Some(known)) = (&self.registered, self.known.ready()) else {
            return false;
        };

        if matches!(self.run, Run::Running | Run::Done { .. }) || self.withdrawing.is_some() {
            return false;
        }

        known
            .projects
            .iter()
            .find(|project| project.name == own.name)
            .is_none_or(|project| {
                matches!(self.run, Run::Failed { .. }) && project.state == ProjectState::Online
            })
    }

    // Includes a project declared elsewhere the draft may name again, never the one this creation declared.
    fn held(&self) -> Held {
        let own = self
            .registered
            .as_ref()
            .map(|project| project.name.as_str());
        let held = self
            .known
            .ready()
            .map(|known| held_by(&known.projects, own))
            .unwrap_or_default();

        Held {
            names: self.names(),
            ..held
        }
    }

    /// The server's own affixes, when it has some to say and its agent reads a project's.
    pub fn server_naming(&self) -> Option<&Naming> {
        self.exposure.as_ref()?;
        self.server_names.as_ref()?.naming.as_ref()
    }

    pub fn names(&self) -> WebNames {
        web_names(self.server_names.as_ref(), &self.draft.naming)
    }

    pub fn set_affix(&mut self, affix: Affix, value: String, cx: &mut Context<Self>) {
        self.draft.naming.set(affix, value);

        self.refresh(self.draft.clone(), self.edited, cx);
    }

    pub fn naming_refused(&self) -> bool {
        self.server_naming().is_some() && self.draft.naming.refused()
    }

    pub fn takes_bare(&self) -> bool {
        self.known.ready().is_some_and(|known| known.bare)
    }

    /// Nothing worth coming back to: a fresh form.
    pub fn touched(&self) -> bool {
        self.registered.is_some()
            || self.edited.name
            || self.edited.processes
            || !self.draft.source.trim().is_empty()
    }

    pub fn spans(&self) -> bool {
        self.known.ready().is_some_and(|known| known.spans)
    }

    pub fn declared(&self) -> Option<Project> {
        self.declared_at(&self.draft.name, &self.draft.dir)
    }

    fn declared_at(&self, name: &str, dir: &str) -> Option<Project> {
        self.known
            .ready()?
            .projects
            .iter()
            .filter(|project| {
                self.registered
                    .as_ref()
                    .is_none_or(|own| own.name != project.name)
            })
            .find(|project| project.dir == dir || project.name == name)
            .cloned()
    }

    fn refresh(&mut self, next: Draft, edited: Edited, cx: &mut Context<Self>) {
        let exposure = self.exposure.is_some();
        let name = if edited.name {
            next.name.clone()
        } else {
            name_from_source(&next.source)
        };
        let dir = match next.kind {
            SourceKind::Dir => folder_from_source(&next.source, &name),
            SourceKind::Github | SourceKind::Git if name.is_empty() => String::new(),
            SourceKind::Github | SourceKind::Git => under(cleaned(&next.folder), &name),
        };
        let processes = follow_processes(&next.processes, &name, exposure, &self.held());
        let wanted = Draft {
            name,
            dir,
            processes,
            ..next
        };

        self.edited = edited;

        match self.declared_at(&wanted.name, &wanted.dir) {
            Some(already) if !edited.processes => {
                self.detected = true;
                self.draft = Draft {
                    processes: processes_from_project(&already.processes),
                    ..wanted
                };
            }
            _ => {
                self.detected = false;
                self.draft = wanted;
            }
        }

        cx.notify();
    }

    fn forget_detection(&mut self, cx: &mut Context<Self>) {
        self.detection = Detection::Idle;

        if self.edited.processes {
            return;
        }

        // From the first port again: one freed since the last reading is offered again.
        let first = [first_process(FIRST_PORT, self.exposure.is_some())];
        let draft = Draft {
            processes: on_free_ports(&first, &self.held(), new_span(self.spans())),
            ..self.draft.clone()
        };

        self.refresh(draft, self.edited, cx);
    }

    pub fn set_kind(&mut self, kind: SourceKind, cx: &mut Context<Self>) {
        if kind == self.draft.kind {
            return;
        }

        self.forget_detection(cx);

        let draft = Draft {
            kind,
            branch: String::new(),
            source: String::new(),
            private_repo: false,
            ..self.draft.clone()
        };

        self.refresh(draft, self.edited, cx);

        if kind == SourceKind::Dir && self.folders.is_none() {
            self.browse(String::new(), cx);
        }

        if kind == SourceKind::Github && matches!(self.repos, Repos::Idle) {
            self.load_repos(false, cx);
        }
    }

    /// The GitHub token stays with the connections: only the list comes back here.
    pub fn load_repos(&mut self, refresh: bool, cx: &mut Context<Self>) {
        if self.draft.kind != SourceKind::Github {
            return;
        }

        let (Some(token), Some(read)) = (token(cx), source(cx)) else {
            self.kept = None;
            self.repos = Repos::Absent;
            cx.notify();

            return;
        };
        let digest = digest(&token);

        if let Some(kept) = self
            .kept
            .as_ref()
            .filter(|kept| !refresh && kept.serves(&digest, Instant::now()))
        {
            self.repos = Repos::Ready(kept.repos.clone());
            cx.notify();

            return;
        }

        let strings = t(cx);
        let listed = cx
            .background_executor()
            .spawn(async move { read.repos(&token) });

        self.repos = Repos::Loading;
        cx.notify();

        self.listing = Some(cx.spawn(async move |this, cx| {
            let answer = listed.await;

            let _ = this.update(cx, |form, cx| {
                form.repos = match answer {
                    Ok(repos) => {
                        form.kept = Some(Kept {
                            at: Instant::now(),
                            digest,
                            repos: repos.clone(),
                        });
                        Repos::Ready(repos)
                    }
                    Err(reason) => Repos::Failed(github::refused(strings, &reason)),
                };
                cx.notify();
            });
        }));
    }

    pub fn pick_repo(&mut self, repo: GithubRepo, cx: &mut Context<Self>) {
        self.repo_filter.clear();
        self.repos_open = false;
        self.repos_changing = false;
        self.forget_detection(cx);

        let draft = Draft {
            branch: repo.default_branch,
            private_repo: repo.private,
            source: repo.clone_url,
            ..self.draft.clone()
        };

        self.refresh(draft, self.edited, cx);
    }

    pub fn set_repo_filter(&mut self, value: String, cx: &mut Context<Self>) {
        self.repo_filter = value;
        self.repos_open = true;
        cx.notify();
    }

    pub fn open_repos(&mut self, open: bool, cx: &mut Context<Self>) {
        self.repos_open = open;

        if !open {
            self.repos_changing = false;
        }

        cx.notify();
    }

    pub fn change_repo(&mut self, cx: &mut Context<Self>) {
        self.repos_changing = true;
        self.repos_open = true;
        cx.notify();
    }

    pub fn ask_folder(&mut self, asking: bool, cx: &mut Context<Self>) {
        self.folder_naming = asking.then(FolderNaming::default);
        cx.notify();
    }

    pub fn name_folder(&mut self, name: String, cx: &mut Context<Self>) {
        if let Some(naming) = &mut self.folder_naming {
            naming.name = name;
            naming.refusal = None;
            cx.notify();
        }
    }

    /// Made in the folder on screen, then listed again; the agent's refusal stays under the name.
    pub fn make_folder(&mut self, cx: &mut Context<Self>) {
        let Some(naming) = &self.folder_naming else {
            return;
        };
        let wanted = naming.name.trim().to_owned();
        let (Some(root), Some(folders)) = (self.projects_folder.clone(), &self.folders) else {
            return;
        };

        if wanted.is_empty() || self.making.is_some() {
            return;
        }

        let path = folders.path.clone();
        let client = self.client.clone();
        let server = self.server.clone();
        let params = FsMkdirParams {
            path: under(&root, &under(&path, &wanted)),
        };

        cx.notify();

        self.making = Some(cx.spawn(async move |this, cx| {
            let answer = client
                .call::<FsMkdirResult>(&server, "fs.mkdir", params, Call::new())
                .await;

            let _ = this.update(cx, |form, cx| {
                form.making = None;

                match answer {
                    Ok(_) => {
                        form.folder_naming = None;
                        form.browse(path, cx);
                    }
                    Err(error) => {
                        if let Some(naming) = &mut form.folder_naming {
                            naming.refusal = Some(error);
                        }
                    }
                }

                cx.notify();
            });
        }));
    }

    pub fn making_folder(&self) -> bool {
        self.making.is_some()
    }

    pub fn set_source(&mut self, value: String, cx: &mut Context<Self>) {
        if value.trim() != self.draft.source.trim() {
            self.forget_detection(cx);
        }

        let draft = Draft {
            source: value,
            ..self.draft.clone()
        };

        self.refresh(draft, self.edited, cx);
    }

    pub fn set_branch(&mut self, value: String, cx: &mut Context<Self>) {
        if value.trim() != self.draft.branch.trim() {
            self.forget_detection(cx);
        }

        let draft = Draft {
            branch: value,
            ..self.draft.clone()
        };

        self.refresh(draft, self.edited, cx);
    }

    pub fn set_name(&mut self, value: String, cx: &mut Context<Self>) {
        let draft = Draft {
            name: value,
            ..self.draft.clone()
        };

        self.refresh(
            draft,
            Edited {
                name: true,
                ..self.edited
            },
            cx,
        );
    }

    pub fn set_folder(&mut self, value: String, cx: &mut Context<Self>) {
        let draft = Draft {
            folder: value,
            ..self.draft.clone()
        };

        self.refresh(draft, self.edited, cx);
    }

    pub fn folders(&self) -> Vec<String> {
        self.known
            .ready()
            .map(|known| folders(&known.projects))
            .unwrap_or_default()
    }

    pub fn folder_problem(&self) -> Option<FolderProblem> {
        if self.draft.kind == SourceKind::Dir {
            return None;
        }

        let projects = self
            .known
            .ready()
            .map(|known| known.projects.as_slice())
            .unwrap_or_default();

        folder_problem(&self.draft.folder, projects)
    }

    pub fn set_start_now(&mut self, value: bool, cx: &mut Context<Self>) {
        let draft = Draft {
            start_now: value,
            ..self.draft.clone()
        };

        self.refresh(draft, self.edited, cx);
    }

    pub fn set_boot(&mut self, value: bool, cx: &mut Context<Self>) {
        let draft = Draft {
            boot: value,
            ..self.draft.clone()
        };

        self.refresh(draft, self.edited, cx);
    }

    /// `fs.list` counts from the projects account's home, `dir` from the projects folder `completions` names.
    pub fn browse(&mut self, path: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let server = self.server.clone();
        let known = self.projects_folder.clone();

        self.folders = Some(Folders {
            path: path.clone(),
            list: Load::Loading,
        });
        cx.notify();

        self.browsing = Some(cx.spawn(async move |this, cx| {
            let folder = match known {
                Some(folder) => Ok(folder),
                None => client
                    .call::<CompletionsResult>(
                        &server,
                        "completions",
                        serde_json::json!({}),
                        Call::new(),
                    )
                    .await
                    .map(|named| {
                        named
                            .root
                            .split('/')
                            .rfind(|part| !part.is_empty())
                            .unwrap_or_default()
                            .to_owned()
                    }),
            };

            let listed = match &folder {
                Ok(folder) => client
                    .call::<FsListResult>(
                        &server,
                        "fs.list",
                        FsListParams {
                            path: under(folder, &path),
                        },
                        Call::new(),
                    )
                    .await
                    .map(|listed| {
                        let mut names: Vec<String> = listed
                            .entries
                            .into_iter()
                            .filter(|entry| entry.kind == FsStatResultKind::Dir)
                            .map(|entry| entry.name)
                            .collect();

                        names.sort();
                        names
                    }),
                Err(error) => Err(error.clone()),
            };

            let _ = this.update(cx, |form, cx| {
                form.projects_folder = folder.ok();
                form.folders = Some(Folders {
                    path,
                    list: Load::from_answer(listed),
                });
                cx.notify();
            });
        }));
    }

    pub fn pick_folder(&mut self, path: String, cx: &mut Context<Self>) {
        self.forget_detection(cx);

        let draft = Draft {
            source: path,
            ..self.draft.clone()
        };

        self.refresh(draft, self.edited, cx);
    }

    pub fn detect(&mut self, cx: &mut Context<Self>) {
        let source = self.draft.source.trim().to_owned();

        if source.is_empty() || self.detected {
            return;
        }

        match &self.detection {
            Detection::Read { source: read, .. } if *read == source => {
                self.step = Step::Config;
                cx.notify();

                return;
            }
            Detection::Reading {
                source: reading, ..
            } if *reading == source => return,
            _ => {}
        }

        let branch = self.draft.branch.trim().to_owned();
        let params = match self.draft.kind {
            SourceKind::Dir => ProjectDetectParams::V1(ProjectDetectParams1 {
                dir: self.draft.dir.clone(),
            }),
            SourceKind::Github | SourceKind::Git => ProjectDetectParams::V0(ProjectDetectParams0 {
                branch: (!branch.is_empty()).then(|| branch.clone()),
                repo: source.clone(),
            }),
        };
        let client = self.client.clone();
        let server = self.server.clone();

        self.detection = Detection::Reading {
            source: source.clone(),
            branch: (self.draft.kind != SourceKind::Dir && !branch.is_empty()).then_some(branch),
        };
        cx.notify();

        self.detecting = Some(cx.spawn(async move |this, cx| {
            let answer = client
                .call::<ProjectDetectResult>(&server, "project.detect", params, Call::new())
                .await;

            let _ = this.update(cx, |form, cx| form.detected_answer(source, answer, cx));
        }));
    }

    fn detected_answer(
        &mut self,
        source: String,
        answer: Result<ProjectDetectResult, CallError>,
        cx: &mut Context<Self>,
    ) {
        // The reader moved on to another source while the agent was reading.
        if self.draft.source.trim() != source {
            return;
        }

        let result = match answer {
            Ok(result) => result,
            Err(error) => {
                self.detection = Detection::Failed { error };
                cx.notify();

                return;
            }
        };

        let processes = processes_from_detection(
            &result,
            self.exposure.is_some(),
            &self.held(),
            new_span(self.spans()),
        );

        let nothing = self.takes_bare() && nothing_detected(&result);

        self.detection = Detection::Read { source, result };
        self.step = Step::Config;

        if !self.edited.processes {
            let processes = if nothing {
                self.aside.keep(&processes);

                Vec::new()
            } else {
                processes
            };
            let draft = Draft {
                processes,
                ..self.draft.clone()
            };

            self.refresh(draft, self.edited, cx);
        }

        cx.notify();
    }

    #[cfg(test)]
    pub fn show_known(&mut self, projects: Vec<Project>, spans: bool, cx: &mut Context<Self>) {
        self.reading = None;
        self.known = Load::Ready(Known {
            projects,
            spans,
            bare: true,
            moves: true,
            repos: true,
        });
        cx.notify();
    }

    #[cfg(test)]
    pub fn show_server_names(&mut self, names: ServerNames, cx: &mut Context<Self>) {
        self.server_names = Some(names);
        self.refresh(self.draft.clone(), self.edited, cx);
    }

    #[cfg(test)]
    pub fn show_detection(&mut self, result: ProjectDetectResult, cx: &mut Context<Self>) {
        let source = self.draft.source.trim().to_owned();

        self.detected_answer(source, Ok(result), cx);
    }

    pub fn skip_reading(&mut self, cx: &mut Context<Self>) {
        if !self.draft.source.trim().is_empty() {
            self.step = Step::Config;
            cx.notify();
        }
    }

    pub fn edit_source(&mut self, cx: &mut Context<Self>) {
        self.step = Step::Source;
        cx.notify();
    }

    pub fn process_problem(&self, index: usize) -> Option<ProcessProblem> {
        process_problem(&self.draft.processes, index)
    }

    pub fn span_problem(&self, index: usize) -> Option<SpanProblem> {
        span_problem(&self.draft.processes, index, &self.held())
    }

    // A declared project is refused as a whole: its rows are not weighed against itself.
    pub fn row_problems(&self, index: usize) -> Vec<Option<RowProblem>> {
        if self.declared().is_some() {
            return self
                .draft
                .processes
                .get(index)
                .map(|process| vec![None; process.rows.len()])
                .unwrap_or_default();
        }

        row_problems(
            &self.draft.processes,
            index,
            &self.held(),
            self.exposure.is_some(),
        )
    }

    pub fn ready(&self) -> bool {
        self.declared().is_none()
            && !self.draft.name.is_empty()
            && !name_refused(&self.draft.name)
            && !self.draft.dir.is_empty()
            && self.folder_problem().is_none()
            && !self.naming_refused()
            && (self.draft.kind == SourceKind::Dir || !self.draft.source.trim().is_empty())
            && (self.takes_bare() || !self.draft.processes.is_empty())
            && processes_ready(&self.draft.processes, &self.held(), self.exposure.is_some())
    }

    /// Optional params at their default are left out: agents older than `boot` and `runtimes` refuse unknown keys.
    pub fn params(&self) -> ProjectAddParams {
        let branch = self.draft.branch.trim();
        let git = self.draft.kind != SourceKind::Dir;

        ProjectAddParams {
            boot: (self.draft.boot && !self.draft.processes.is_empty()).then_some(true),
            branch: (git && !branch.is_empty()).then(|| branch.to_owned()),
            dir: self.draft.dir.clone(),
            name: self.draft.name.clone(),
            naming: self.server_naming().and_then(|_| self.draft.naming.sent()),
            processes: process_requests(&self.draft.processes, self.exposure.is_some()),
            protected: None,
            repo: git.then(|| self.draft.source.trim().to_owned()),
            runtimes: None,
        }
    }

    pub fn declaration(&self) -> Declaration {
        let params = self.params();
        let Some(own) = &self.registered else {
            return Declaration::Add(params);
        };
        let (moves, repos) = self
            .known
            .ready()
            .map_or((false, false), |known| (known.moves, known.repos));
        let moved = params.dir != own.dir;
        let pointed = params.repo != own.repo;
        let branched = params.branch.is_some() && params.branch != own.branch;

        let beyond = params.name != own.name
            || (moved && !moves)
            || (pointed && (!repos || params.repo.is_none()));

        if beyond {
            return Declaration::Replace {
                name: own.name.clone(),
                params,
            };
        }

        Declaration::Update(Box::new(ProjectUpdateParams {
            name: params.name,
            patch: ProjectUpdateParamsPatch {
                boot: Some(params.boot == Some(true)),
                branch: params.branch.filter(|_| branched),
                dir: moved.then_some(params.dir),
                naming: self
                    .server_naming()
                    .map(|_| self.draft.naming.naming())
                    .filter(|naming| *naming != Naming::of(own.naming.as_ref()))
                    .map(|naming| ProjectNaming::from(&naming)),
                processes: Some(process_patches(
                    &self.draft.processes,
                    self.exposure.is_some(),
                )),
                protected: None,
                repo: params.repo.filter(|_| pointed),
                runtimes: None,
            },
        }))
    }

    fn mark(
        &mut self,
        id: PhaseId,
        status: PhaseStatus,
        detail: Option<String>,
        warnings: Vec<String>,
    ) {
        if let Some(phase) = self.phases.iter_mut().find(|phase| phase.id == id) {
            *phase = Phase {
                id,
                status,
                detail,
                warnings,
            };
        }
    }

    fn fail(&mut self, phase: PhaseId, error: CallError, cx: &mut Context<Self>) {
        self.mark(phase, PhaseStatus::Fail, None, Vec::new());
        self.run = Run::Failed { phase, error };
        self.prepare(cx);
        Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.reread(cx));
    }

    fn finish(
        &mut self,
        name: String,
        state: ProjectState,
        url: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.run = Run::Done { name, state, url };
        Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.reread(cx));
        cx.notify();
    }

    fn append(&mut self, lines: Vec<String>) {
        self.logs.extend(lines);

        let over = self.logs.len().saturating_sub(LOG_KEPT);

        self.logs.drain(..over);
    }

    // The remedy names a free port, not the row: the first row on a held port is taken to be the one that collided.
    fn take_port(&mut self, free: i64, cx: &mut Context<Self>) {
        let held = self.held().ports;
        let target = self
            .draft
            .processes
            .iter()
            .find_map(|process| {
                process
                    .rows
                    .iter()
                    .find(|row| held.contains(&row.port))
                    .map(|row| (process.key, row.key))
            })
            .or_else(|| {
                let first = self.draft.processes.first()?;

                Some((first.key, first.rows.first()?.key))
            });

        if let Some((process, row)) = target {
            self.edit(Edit::RowPort(process, row, free), cx);
        }
    }

    /// The main process's journal, live, until the reader leaves the outcome.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let Some(process) = self
            .draft
            .processes
            .first()
            .map(|process| process.id.clone())
        else {
            return;
        };
        let (sender, mut lines) = mpsc::unbounded::<String>();
        let client = self.client.clone();
        let server = self.server.clone();
        let params = ProjectLogsParams {
            follow: Some(true),
            lines: Some(TAIL),
            name: self.draft.name.clone(),
            process,
        };

        self.following = Some(cx.spawn(async move |this, cx| {
            let call = client.call::<ProjectLogsResult>(
                &server,
                "project.logs",
                params,
                Call::new().on_event(move |event| {
                    if let Some(line) = event.text("line") {
                        let _ = sender.unbounded_send(line.to_owned());
                    }
                }),
            );
            let drain = async {
                while let Some(line) = lines.next().await {
                    let appended = this.update(cx, |form, cx| {
                        form.append(vec![line]);
                        cx.notify();
                    });

                    if appended.is_err() {
                        return;
                    }
                }
            };

            select(Box::pin(call), Box::pin(drain)).await;
        }));
    }

    pub fn launch(&mut self, cx: &mut Context<Self>) {
        self.logs.clear();
        self.phases = pending(self.draft.processes.is_empty());
        self.sequence(PhaseId::Add, cx);
    }

    pub fn retry(&mut self, cx: &mut Context<Self>) {
        let from = match self.run {
            Run::Failed { phase, .. } => phase,
            Run::Idle | Run::Running | Run::Done { .. } => PhaseId::Add,
        };

        self.sequence(from, cx);
    }

    /// Back to the form with what was typed. A project already declared stays there, and the next run corrects it.
    pub fn park(&mut self, cx: &mut Context<Self>) {
        self.work = None;
        self.following = None;
        self.logs.clear();
        self.phases = pending(self.draft.processes.is_empty());
        self.run = Run::Idle;
        self.step = Step::Config;
        cx.notify();
    }

    /// The outcome is read: its journal holds a channel for as long as it is followed.
    pub fn quiet(&mut self) {
        self.following = None;
    }

    pub fn withdrawing(&self) -> bool {
        self.withdrawing.is_some()
    }

    /// Takes the project this creation declared off the server, and keeps the form as it was typed.
    pub fn withdraw(&mut self, cx: &mut Context<Self>) {
        let Some(own) = self.registered.clone().filter(|_| !self.withdrawing()) else {
            return;
        };
        let client = self.client.clone();
        let server = self.server.clone();
        let records = records(cx);

        cx.notify();

        self.withdrawing = Some(cx.spawn(async move |this, cx| {
            let answer = client
                .call::<ProjectRemoveResult>(
                    &server,
                    "project.remove",
                    ProjectName {
                        name: own.name.clone(),
                    },
                    Call::new(),
                )
                .await;
            let (warnings, refused) = match answer {
                Ok(removed) => (removed.warnings.unwrap_or_default(), None),
                Err(error) => (Vec::new(), Some(error).filter(|error| !gone(error))),
            };

            if refused.is_none() {
                release(
                    client,
                    server.clone(),
                    records,
                    hostnames_of(&own.processes),
                    cx,
                )
                .await;
            }

            let _ = this.update(cx, |form, cx| {
                form.withdrawing = None;

                if let Some(error) = refused {
                    let phase = match form.run {
                        Run::Failed { phase, .. } => phase,
                        Run::Idle | Run::Running | Run::Done { .. } => PhaseId::Add,
                    };

                    form.run = Run::Failed { phase, error };
                    cx.notify();

                    return;
                }

                if let Load::Ready(known) = &mut form.known {
                    known.projects.retain(|project| project.name != own.name);
                }

                form.registered = None;
                form.park(cx);
                form.prepare(cx);
                forget(&server, &own.name, cx);

                if !warnings.is_empty() {
                    DashboardStore::get(cx).update(cx, |store, cx| store.warn(warnings, cx));
                }

                Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.reread(cx));
            });
        }));
    }

    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.work = None;
        self.following = None;
        self.making = None;
        self.folder_naming = None;
        self.repos = Repos::Idle;
        self.repo_filter.clear();
        self.repos_open = false;
        self.repos_changing = false;
        self.projects_folder = None;
        self.draft = empty_draft();
        self.edited = Edited::default();
        self.detected = false;
        self.registered = None;
        self.aside = SetAside::default();
        self.withdrawing = None;
        self.detecting = None;
        self.detection = Detection::Idle;
        self.step = Step::Source;
        self.folders = None;
        self.logs.clear();
        self.phases = pending(false);
        self.run = Run::Idle;
        self.prepare(cx);
        self.load_repos(false, cx);
    }

    fn sequence(&mut self, from: PhaseId, cx: &mut Context<Self>) {
        let start = PHASES.iter().position(|id| *id == from).unwrap_or_default();
        let shown = self
            .phases
            .iter()
            .position(|phase| phase.id == from)
            .unwrap_or_default();

        for phase in self.phases.iter_mut().skip(shown) {
            *phase = Phase {
                id: phase.id,
                status: PhaseStatus::Pending,
                detail: None,
                warnings: Vec::new(),
            };
        }

        self.run = Run::Running;
        cx.notify();

        let client = self.client.clone();
        let server = self.server.clone();
        let name = self.draft.name.clone();
        let declaration = self.declaration();
        let before = self.registered.clone();
        let bare = self.draft.processes.is_empty();
        let published = published_names(
            &self.draft.processes,
            self.exposure.is_some(),
            &self.names(),
        );
        let dir_kind = self.draft.kind == SourceKind::Dir;
        let source = self.draft.source.trim().to_owned();
        let start_now = self.draft.start_now;
        let processes: Vec<String> = self
            .draft
            .processes
            .iter()
            .map(|process| process.id.clone())
            .collect();
        let settle = self.settle;
        let (released, records) = (records(cx), records(cx));
        let strings = t(cx);
        let at = |phase: PhaseId| {
            start
                <= PHASES
                    .iter()
                    .position(|id| *id == phase)
                    .unwrap_or_default()
        };

        let (do_add, do_publish, do_sources, do_install, do_up) = (
            at(PhaseId::Add),
            at(PhaseId::Publish),
            at(PhaseId::Sources),
            at(PhaseId::Install),
            at(PhaseId::Up),
        );

        self.work = Some(cx.spawn(async move |this, cx| {
            let named = || ProjectName { name: name.clone() };
            let step = |phase: PhaseId, cx: &mut gpui::AsyncApp| {
                let _ = this.update(cx, |form, cx| {
                    form.mark(phase, PhaseStatus::Running, None, Vec::new());
                    cx.notify();
                });
            };
            let mark = |phase: PhaseId,
                        status: PhaseStatus,
                        detail: Option<String>,
                        warnings: Vec<String>,
                        cx: &mut gpui::AsyncApp| {
                let _ = this.update(cx, |form, cx| {
                    form.mark(phase, status, detail, warnings);
                    cx.notify();
                });
            };
            let fail = |phase: PhaseId, error: CallError, cx: &mut gpui::AsyncApp| {
                let _ = this.update(cx, |form, cx| {
                    form.fail(phase, error, cx);
                    cx.notify();
                });
            };

            // Every process's journal, so a project that never started still says why.
            let read_logs = async |cx: &mut gpui::AsyncApp| {
                for process in &processes {
                    let answer = client
                        .call::<ProjectLogsResult>(
                            &server,
                            "project.logs",
                            ProjectLogsParams {
                                follow: None,
                                lines: Some(TAIL),
                                name: name.clone(),
                                process: process.clone(),
                            },
                            Call::new(),
                        )
                        .await;

                    if let Ok(read) = answer {
                        let _ = this.update(cx, |form, cx| {
                            form.append(read.lines);
                            cx.notify();
                        });
                    }
                }
            };

            if do_add {
                step(PhaseId::Add, cx);

                match declare(&client, &server, declaration).await {
                    Ok(added) => {
                        let detail = std::iter::once(added.dir.clone())
                            .chain(
                                added
                                    .processes
                                    .iter()
                                    .map(|process| format!("{}:{}", process.id, process.port)),
                            )
                            .collect::<Vec<_>>()
                            .join(" · ");
                        let (project, warnings) = project_of(added);
                        let kept = hostnames_of(&project.processes);
                        let dropped: Vec<String> = before
                            .iter()
                            .flat_map(|before| hostnames_of(&before.processes))
                            .filter(|hostname| !kept.contains(hostname))
                            .collect();

                        let _ = this.update(cx, |form, cx| {
                            form.registered = Some(project);
                            Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.reread(cx));
                        });
                        release(client.clone(), server.clone(), released, dropped, cx).await;

                        mark(PhaseId::Add, PhaseStatus::Ok, Some(detail), warnings, cx);
                    }
                    Err(Undeclared { error, removed }) => {
                        if removed {
                            let dropped = before
                                .iter()
                                .flat_map(|before| hostnames_of(&before.processes))
                                .collect();

                            let _ = this.update(cx, |form, _| form.registered = None);
                            release(client.clone(), server.clone(), released, dropped, cx).await;
                        }

                        let free = match &error {
                            CallError::Agent(said) => said
                                .remedy
                                .as_ref()
                                .filter(|remedy| remedy["code"] == "port_taken")
                                .and_then(|remedy| remedy["port_free"].as_i64()),
                            CallError::Refused(_) | CallError::Shape { .. } => None,
                        };
                        let _ = this.update(cx, |form, cx| {
                            if let Some(free) = free {
                                form.take_port(free, cx);
                            }

                            form.fail(PhaseId::Add, error, cx);
                            cx.notify();
                        });

                        return;
                    }
                }
            }

            // Done only once the app wrote the records: the agent's route alone answers nothing on the web.
            if do_publish && !bare {
                if published.is_empty() {
                    mark(
                        PhaseId::Publish,
                        PhaseStatus::Skip,
                        Some(strings.project_add.publish_local.to_owned()),
                        Vec::new(),
                        cx,
                    );
                } else {
                    step(PhaseId::Publish, cx);

                    if let Err(error) =
                        publish(client.clone(), server.clone(), records, strings, cx).await
                    {
                        return fail(PhaseId::Publish, error, cx);
                    }

                    mark(
                        PhaseId::Publish,
                        PhaseStatus::Ok,
                        Some(published.join(" · ")),
                        Vec::new(),
                        cx,
                    );
                }
            }

            if do_sources {
                if dir_kind {
                    mark(
                        PhaseId::Sources,
                        PhaseStatus::Skip,
                        Some(strings.project_add.sources_already_present.to_owned()),
                        Vec::new(),
                        cx,
                    );
                } else {
                    step(PhaseId::Sources, cx);

                    match client
                        .call::<ProjectPullResult>(&server, "project.pull", named(), Call::new())
                        .await
                    {
                        Ok(pulled) => mark(
                            PhaseId::Sources,
                            PhaseStatus::Ok,
                            pulled.pulled.then(|| source.clone()),
                            Vec::new(),
                            cx,
                        ),
                        Err(error) => return fail(PhaseId::Sources, error, cx),
                    }
                }
            }

            if bare {
                let _ = this.update(cx, |form, cx| {
                    form.finish(name.clone(), ProjectState::Stopped, None, cx);
                });

                return;
            }

            if do_install {
                step(PhaseId::Install, cx);

                match client
                    .call::<ProjectInstallResult>(&server, "project.install", named(), Call::new())
                    .await
                {
                    Ok(installed) if installed.installed.is_empty() => mark(
                        PhaseId::Install,
                        PhaseStatus::Skip,
                        Some(strings.project_add.install_nothing.to_owned()),
                        Vec::new(),
                        cx,
                    ),
                    Ok(installed) => {
                        let detail = installed
                            .installed
                            .iter()
                            .map(|one| format!("{}: {}", one.process, one.command))
                            .collect::<Vec<_>>()
                            .join(" · ");

                        mark(
                            PhaseId::Install,
                            PhaseStatus::Ok,
                            Some(detail),
                            Vec::new(),
                            cx,
                        );
                    }
                    Err(error) => {
                        read_logs(cx).await;

                        return fail(PhaseId::Install, error, cx);
                    }
                }
            }

            // A retry past the start assumes it was made.
            let state = if !do_up {
                ProjectState::Online
            } else if !start_now {
                mark(
                    PhaseId::Up,
                    PhaseStatus::Skip,
                    Some(strings.project_add.up_not_asked.to_owned()),
                    Vec::new(),
                    cx,
                );
                ProjectState::Stopped
            } else {
                step(PhaseId::Up, cx);

                // A first try may have left a window that hangs: an "up" would take it for a start already made.
                let start = if before.is_some() {
                    "project.restart"
                } else {
                    "project.up"
                };
                let started = client
                    .call::<ActionResult>(
                        &server,
                        start,
                        ProjectTarget {
                            name: name.clone(),
                            process: None,
                        },
                        Call::new(),
                    )
                    .await;
                let mut state = match started {
                    Ok(started) => started.state,
                    Err(error) => {
                        read_logs(cx).await;

                        return fail(PhaseId::Up, error, cx);
                    }
                };

                // `project.up` answers while still starting, so the state is read until it moves or the reads run out.
                for _ in 0..SETTLE_READS {
                    if state != ProjectState::Starting {
                        break;
                    }

                    cx.background_executor().timer(settle).await;

                    match client
                        .call::<ProjectsList>(
                            &server,
                            "project.list",
                            serde_json::json!({}),
                            Call::new(),
                        )
                        .await
                    {
                        Ok(list) => {
                            state = list
                                .projects
                                .iter()
                                .find(|project| project.name == name)
                                .map_or(state, |project| project.state);
                        }
                        Err(error) => {
                            read_logs(cx).await;

                            return fail(PhaseId::Up, error, cx);
                        }
                    }
                }

                // A command that dies on the spot comes back as a stopped or failed state, not an error.
                if matches!(
                    state,
                    ProjectState::Failed | ProjectState::Stopped | ProjectState::Down
                ) {
                    read_logs(cx).await;

                    let error = CallError::Agent(Box::new(AgentError {
                        code: "internal".to_owned(),
                        message: fill(
                            strings.project_add.up_not_running_message,
                            &[("name", &name), ("state", state.as_str())],
                        ),
                        fix: Some(strings.project_add.up_not_running_fix.to_owned()),
                        remedy: None,
                    }));

                    return fail(PhaseId::Up, error, cx);
                }

                mark(
                    PhaseId::Up,
                    PhaseStatus::Ok,
                    Some(state_word(strings, state).to_owned()),
                    Vec::new(),
                    cx,
                );
                state
            };

            step(PhaseId::Logs, cx);

            match client
                .call::<DbUrlResult>(&server, "project.url", named(), Call::new())
                .await
            {
                Ok(address) => {
                    mark(
                        PhaseId::Logs,
                        PhaseStatus::Ok,
                        Some(address.url.clone()),
                        Vec::new(),
                        cx,
                    );

                    let _ = this.update(cx, |form, cx| {
                        form.finish(name.clone(), state, Some(address.url), cx);
                        form.follow(cx);
                    });
                }
                Err(error) => fail(PhaseId::Logs, error, cx),
            }
        }));
    }
}
