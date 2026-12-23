use std::collections::HashMap;
use std::sync::Arc;
use std::time::SystemTime;

use agent_client::{AgentClient, Call, CallError};
use contract::schema::{
    ProjectCheckoutParams, ProjectCheckoutResult, ProjectDiffParams, ProjectDiffResult,
    ProjectEnvParams, ProjectEnvResult, ProjectRemoveResult, ProjectWorkingTreeResult,
};
use contract::{
    ActionResult, ProjectBranchesResult, ProjectGitStatusResult, ProjectName, ProjectSyncResult,
    ProjectTarget,
};
use gpui::{App, AppContext, Context, Entity, Keystroke, Task};

use crate::fleet::Origin;
use crate::runtime::Runtime;
use crate::stores::load::Load;
use crate::stores::navigation::{Navigation, ProjectTab, View};
use crate::stores::pending::{Gestures, Pending};
use crate::stores::servers::Servers;
use crate::stores::snapshot::Snapshot;
use crate::views::dashboard::DashboardStore;
use crate::views::forwards::store::{Forwards, Opening, Refused};
use crate::views::project::config::{Part, ProjectConfig, Run};
use crate::views::project::dns::{records, release};
use crate::views::project::editors::{EditorId, backend_of, editor_by_id, remote_editor_url};
use crate::views::project::forget;
use crate::views::project::patch::ReadDiff;
use crate::views::project::ports::hostnames_of;
use crate::views::project::processes::{Exposure, access_turned, exposure_of};
use crate::views::project::share::ssh_share;
use crate::views::project::shortcuts::{tab_after, tab_shortcut_of};
use crate::views::terminals::{Consoles, Terminals};

pub const CHECKOUT: &str = "checkout";
pub const REMOVE: &str = "remove";
pub const REGENERATE: &str = "regenerate";
pub const SHARE: &str = "share";

pub fn turning(process: &str) -> String {
    format!("access:{process}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    Start,
    Stop,
    Restart,
}

impl Gesture {
    fn command(self) -> &'static str {
        match self {
            Self::Start => "project.up",
            Self::Stop => "project.down",
            Self::Restart => "project.restart",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Busy {
    pub gesture: Gesture,
    pub process: Option<String>,
}

pub enum GitReading {
    Reading,
    Read {
        git: ProjectGitStatusResult,
        at: SystemTime,
    },
    Failed(CallError),
}

/// The branch list's own gestures: a pick is not a switch, and a new name is typed before it is taken.
#[derive(Default)]
pub struct BranchForm {
    pub picked: Option<String>,
    pub creating: bool,
    pub name: String,
    /// The name's problem shows once the field was left or the form sent, not at the first keystroke.
    pub touched: bool,
}

/// The address whose key the reader is about to drop, asked before it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unguarding {
    pub hostname: String,
    pub process: String,
}

/// One project's page on one server: what the screen asked the agent, and what it is waiting on.
pub struct ProjectPage {
    client: Arc<AgentClient>,
    pub server: String,
    pub name: String,
    pub git: GitReading,
    pub branches: Load<ProjectBranchesResult>,
    pub env: Load<ProjectEnvResult>,
    pub tree: Load<ProjectWorkingTreeResult>,
    pub diff: Option<(String, Load<ReadDiff>)>,
    pub branch_form: BranchForm,
    pub env_expanded: bool,
    pub unguarding: Option<Unguarding>,
    pub busy: Option<Busy>,
    pub syncing: bool,
    pub problem: Option<CallError>,
    pub reach_refused: Option<Refused>,
    pub copied: Option<String>,
    /// The reader's SSH file to share into before an editor opens, or none when it already resolves the server.
    pub share_first: Option<String>,
    pub editor_asking: Option<EditorId>,
    pub pending: Pending,
    /// The page is on screen: what it answered to is dropped once the reader leaves it.
    shown: bool,
    config: Option<Entity<ProjectConfig>>,
    config_at: Part,
    gesture: Option<Task<()>>,
    /// One read of each kind at a time: a new one drops the answer of the one it replaces.
    reads: HashMap<&'static str, Task<()>>,
    sync_task: Option<Task<()>>,
    copied_task: Option<Task<()>>,
}

impl Gestures for ProjectPage {
    fn pending(&mut self) -> &mut Pending {
        &mut self.pending
    }
}

impl ProjectPage {
    pub fn new(
        client: Arc<AgentClient>,
        server: String,
        name: String,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&Snapshot::get(cx), |page: &mut Self, _, cx| page.follow(cx))
            .detach();
        cx.observe(&Navigation::get(cx), |page: &mut Self, _, cx| page.look(cx))
            .detach();
        let forwards = Forwards::get(cx);

        cx.observe(&forwards, |_, _, cx| cx.notify()).detach();

        let terminals = Terminals::get(cx);

        cx.observe(&terminals, |_, _, cx| cx.notify()).detach();

        let mut page = Self {
            client,
            server,
            name,
            git: GitReading::Reading,
            branches: Load::Loading,
            env: Load::Loading,
            tree: Load::Loading,
            diff: None,
            branch_form: BranchForm::default(),
            env_expanded: false,
            unguarding: None,
            busy: None,
            syncing: false,
            problem: None,
            reach_refused: None,
            copied: None,
            share_first: None,
            editor_asking: None,
            pending: Pending::default(),
            shown: true,
            config: None,
            config_at: Part::General,
            gesture: None,
            reads: HashMap::new(),
            sync_task: None,
            copied_task: None,
        };

        page.read_share(cx);
        page.read_git(cx);
        page.read_branches(cx);
        page.read_env(false, cx);

        if page.tab(cx) == ProjectTab::Diff {
            page.read_tree(cx);
        }

        page
    }

    fn exposure(&self, cx: &App) -> Option<Exposure> {
        let host = Servers::get(cx)
            .read(cx)
            .server()
            .map(|server| server.host.clone())
            .unwrap_or_default();
        let snapshot = Snapshot::get(cx).read(cx).of(Some(&self.server))?;

        exposure_of(&snapshot.services, &host)
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let Some(projects) = Snapshot::get(cx)
            .read(cx)
            .of(Some(&self.server))
            .map(|snapshot| snapshot.projects.clone())
        else {
            return cx.notify();
        };

        if !projects.iter().any(|project| project.name == self.name) {
            // The removal still has the names on the web to take down: it forgets the page itself.
            if !self.pending.is(REMOVE) {
                forget(&self.server, &self.name, cx);
            }

            return;
        }

        let active = Servers::get(cx).read(cx).active() == Some(self.server.as_str());

        if let Some(config) = self.config.clone().filter(|_| active) {
            let exposure = self.exposure(cx);

            config.update(cx, |config, cx| config.follow(&projects, exposure, cx));
        }

        cx.notify();
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let navigation = Navigation::get(cx).read(cx);
        let shown = navigation.view() == View::Project
            && navigation.selection() == Some(self.name.as_str())
            && Servers::get(cx).read(cx).active() == Some(self.server.as_str());

        if self.shown && !shown {
            self.leave(cx);
        } else if shown && !self.shown {
            self.read_again(cx);
        }

        self.shown = shown;
        cx.notify();
    }

    /// Refusals, questions and a branch half picked stay behind; a configuration being typed waits.
    fn leave(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        self.reach_refused = None;
        self.unguarding = None;
        self.editor_asking = None;
        self.branch_form = BranchForm::default();

        if let Some(config) = self.config.clone() {
            if config.read(cx).changed() {
                config.update(cx, |config, cx| config.leave(cx));
            } else if !matches!(config.read(cx).run, Run::Saving) {
                self.config = None;
            }
        }
    }

    /// The folder may have been cloned, or its branch switched, since the last visit.
    fn read_again(&mut self, cx: &mut Context<Self>) {
        self.read_branches(cx);
        self.read_env(false, cx);

        if !matches!(self.git, GitReading::Read { .. }) {
            self.read_git(cx);
        }
    }

    /// The forward belongs to the sidebar's store, so it outlives this page; the server's own number is tried first.
    pub fn reach(&mut self, port: u16, process: &str, cx: &mut Context<Self>) {
        let label = format!("{}/{process}", self.name);
        let opening = Opening {
            prefer_remote: true,
            ..Opening::default()
        };
        let opened = Forwards::get(cx).update(cx, |forwards, cx| {
            forwards.open(&self.server, i64::from(port), Some(&label), opening, cx)
        });

        self.reach_refused = opened.err();
        cx.notify();
    }

    pub fn dismiss_reach(&mut self, cx: &mut Context<Self>) {
        self.reach_refused = None;
        cx.notify();
    }

    /// A remembered tab the project no longer has falls back to the overview.
    pub fn tab(&self, cx: &App) -> ProjectTab {
        let tab = Navigation::get(cx).read(cx).project_tab(&self.name);

        if self.has_tab(tab, cx) {
            tab
        } else {
            ProjectTab::Overview
        }
    }

    fn has_tab(&self, tab: ProjectTab, cx: &App) -> bool {
        match tab {
            ProjectTab::Diff => self.repo(),
            ProjectTab::Logs => !self.project(cx).is_some_and(|project| project.is_bare()),
            _ => true,
        }
    }

    pub fn repo(&self) -> bool {
        self.branches.ready().is_none_or(|branches| branches.repo)
    }

    pub fn set_tab(&mut self, tab: ProjectTab, cx: &mut Context<Self>) {
        self.open_tab(tab, Part::General, cx);
    }

    /// The tabs in the bar's order: the diff only for a repository, the console only for a process.
    pub fn shown_tabs(&self, cx: &App) -> Vec<ProjectTab> {
        ProjectTab::ALL
            .into_iter()
            .filter(|tab| self.has_tab(*tab, cx))
            .collect()
    }

    /// Electron's project shortcuts: true when the keystroke moved to another tab.
    pub fn shortcut(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(shortcut) = tab_shortcut_of(keystroke, cfg!(target_os = "macos")) else {
            return false;
        };
        let Some(next) = tab_after(&self.shown_tabs(cx), self.tab(cx), shortcut) else {
            return false;
        };

        self.set_tab(next, cx);

        true
    }

    /// The configuration opens on `part`; any other tab lets its draft go.
    pub fn open_tab(&mut self, tab: ProjectTab, part: Part, cx: &mut Context<Self>) {
        self.config_at = part;

        if tab != ProjectTab::Configuration {
            self.config = None;
        } else if let Some(config) = self.config(cx) {
            config.update(cx, |config, cx| config.set_part(part, cx));
        }

        if tab == ProjectTab::Diff {
            self.read_tree(cx);
        }

        Navigation::get(cx).update(cx, |navigation, cx| {
            navigation.set_project_tab(&self.name, tab, cx);
        });
    }

    /// Made on the first look at the tab, on the project as the snapshot holds it then.
    pub fn config(&mut self, cx: &mut Context<Self>) -> Option<Entity<ProjectConfig>> {
        if let Some(config) = &self.config {
            return Some(config.clone());
        }

        let snapshot = Snapshot::get(cx).read(cx).of(Some(&self.server))?.clone();
        let project = snapshot
            .projects
            .iter()
            .find(|project| project.name == self.name)?
            .clone();
        let exposure = self.exposure(cx);
        let client = self.client.clone();
        let server = self.server.clone();
        let part = self.config_at;
        let config = cx.new(|cx| {
            ProjectConfig::new(
                client,
                server,
                project,
                &snapshot.projects,
                exposure,
                part,
                cx,
            )
        });

        cx.observe(&config, |_, _, cx| cx.notify()).detach();
        self.config = Some(config.clone());

        Some(config)
    }

    /// The Console tab shows the process's own window; picking another lets the first go.
    pub fn open_console(&mut self, process: &str, cx: &mut Context<Self>) {
        let (server, project) = (self.server.clone(), self.name.clone());

        Consoles::get(cx).update(cx, |consoles, cx| {
            consoles.choose(&server, &project, process, cx);
        });
        self.set_tab(ProjectTab::Logs, cx);
        cx.notify();
    }

    /// A server of the app's own list is reached by its block, which the reader's file must include first.
    fn read_share(&mut self, cx: &mut Context<Self>) {
        let own =
            Runtime::server(cx, &self.server).is_some_and(|server| server.origin == Origin::App);
        let share = ssh_share(cx);

        self.share_first = (own && !share.shared()).then(|| share.user_config());
    }

    pub fn ask_editor(&mut self, editor: Option<EditorId>, cx: &mut Context<Self>) {
        self.editor_asking = editor;
        cx.notify();
    }

    pub fn pick_editor(&mut self, editor: EditorId, cx: &mut Context<Self>) {
        if self.share_first.is_some() {
            self.ask_editor(Some(editor), cx);
        } else {
            self.open_editor(editor, cx);
        }
    }

    /// The host is the name this computer gave the server.
    pub fn open_editor(&mut self, editor: EditorId, cx: &mut Context<Self>) {
        let GitReading::Read { git, .. } = &self.git else {
            return;
        };
        let (Some(server), Some(name)) = (
            Runtime::server(cx, &self.server),
            Runtime::ssh_name(cx, &self.server),
        ) else {
            return;
        };
        let folder = self.folder(git, cx);
        let editor = editor_by_id(editor);
        let services = Snapshot::get(cx)
            .read(cx)
            .of(Some(&self.server))
            .map(|snapshot| snapshot.services.clone())
            .unwrap_or_default();
        let backend = backend_of(&services, editor.module);

        if let Some(url) = remote_editor_url(editor, &server, &name, &folder, backend.as_deref()) {
            cx.open_url(&url);
        }
    }

    pub fn share_and_open(&mut self, editor: EditorId, cx: &mut Context<Self>) {
        let share = ssh_share(cx);
        let work = cx
            .background_executor()
            .spawn(async move { share.share().map_err(|error| error.to_string()) });

        self.gesture(SHARE, cx, work, move |page, shared, cx| {
            page.editor_asking = None;

            match shared {
                Ok(()) => {
                    page.share_first = None;
                    page.open_editor(editor, cx);
                }
                Err(reason) => {
                    page.problem = Some(CallError::Agent(Box::new(contract::AgentError::new(
                        "internal", reason,
                    ))));
                }
            }
        });
    }

    pub fn act(&mut self, gesture: Gesture, process: Option<String>, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }

        self.busy = Some(Busy {
            gesture,
            process: process.clone(),
        });
        self.problem = None;
        cx.notify();

        let client = self.client.clone();
        let server = self.server.clone();
        let target = ProjectTarget {
            name: self.name.clone(),
            process,
        };

        self.gesture = Some(cx.spawn(async move |this, cx| {
            let answer = client
                .call::<ActionResult>(&server, gesture.command(), target, Call::new())
                .await;

            let _ = this.update(cx, |page, cx| {
                page.busy = None;
                page.problem = answer.err();
                page.reread(cx);
                cx.notify();
            });
        }));
    }

    fn named(&self) -> ProjectName {
        ProjectName {
            name: self.name.clone(),
        }
    }

    fn read<T: serde::de::DeserializeOwned + 'static>(
        &mut self,
        kind: &'static str,
        cmd: &'static str,
        params: impl serde::Serialize + 'static,
        cx: &mut Context<Self>,
        land: impl FnOnce(&mut Self, Result<T, CallError>) + 'static,
    ) {
        let client = self.client.clone();
        let server = self.server.clone();

        self.reads.insert(
            kind,
            cx.spawn(async move |this, cx| {
                let answer = client.call::<T>(&server, cmd, params, Call::new()).await;

                let _ = this.update(cx, |page, cx| {
                    page.reads.remove(kind);
                    land(page, answer);
                    cx.notify();
                });
            }),
        );
        cx.notify();
    }

    pub fn is_reading(&self, kind: &str) -> bool {
        self.reads.contains_key(kind)
    }

    /// The only read that leaves the machine: never on a timer, and stamped so an old answer is not taken as live.
    /// What was read stays on screen until the new answer lands.
    pub fn read_git(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.git, GitReading::Read { .. }) {
            self.git = GitReading::Reading;
        }

        let project = self.named();

        self.read(
            "git",
            "project.git_status",
            project,
            cx,
            |page, answer: Result<ProjectGitStatusResult, CallError>| {
                page.git = match answer {
                    Ok(git) => GitReading::Read {
                        git,
                        at: SystemTime::now(),
                    },
                    Err(error) => GitReading::Failed(error),
                };
            },
        );
    }

    #[cfg(test)]
    pub fn show_git(&mut self, git: ProjectGitStatusResult, cx: &mut Context<Self>) {
        self.reads.remove("git");
        self.git = GitReading::Read {
            git,
            at: SystemTime::now(),
        };
        cx.notify();
    }

    pub fn read_branches(&mut self, cx: &mut Context<Self>) {
        if self.branches.ready().is_none() {
            self.branches = Load::Loading;
        }

        let project = self.named();

        self.read(
            "branches",
            "project.branches",
            project,
            cx,
            |page, answer| {
                page.branches = Load::from_answer(answer);
            },
        );
    }

    /// `force` makes the agent rewrite `.env.local`; a plain read writes it only when a template exists and the file does not.
    pub fn read_env(&mut self, force: bool, cx: &mut Context<Self>) {
        let params = ProjectEnvParams {
            force: force.then_some(true),
            name: self.name.clone(),
            process: None,
        };

        if !force {
            if self.env.ready().is_none() {
                self.env = Load::Loading;
            }

            self.read("env", "project.env", params, cx, |page, answer| {
                page.env = Load::from_answer(answer);
            });

            return;
        }

        let client = self.client.clone();
        let server = self.server.clone();

        self.gesture(
            REGENERATE,
            cx,
            async move {
                client
                    .call::<ProjectEnvResult>(&server, "project.env", params, Call::new())
                    .await
            },
            |page, answer, _| page.env = Load::from_answer(answer),
        );
    }

    pub fn read_tree(&mut self, cx: &mut Context<Self>) {
        if self.tree.ready().is_none() {
            self.tree = Load::Loading;
        }

        let project = self.named();

        self.read(
            "tree",
            "project.working_tree",
            project,
            cx,
            |page, answer: Result<ProjectWorkingTreeResult, CallError>| {
                page.tree = Load::from_answer(answer);
            },
        );
    }

    pub fn read_diff(&mut self, path: String, cx: &mut Context<Self>) {
        self.diff = Some((path.clone(), Load::Loading));

        let params = ProjectDiffParams {
            name: self.name.clone(),
            path: path.clone(),
        };

        self.read(
            "diff",
            "project.diff",
            params,
            cx,
            move |page, answer: Result<ProjectDiffResult, CallError>| {
                page.diff = Some((path, Load::from_answer(answer.map(ReadDiff::new))));
            },
        );
    }

    pub fn pick_branch(&mut self, branch: String, cx: &mut Context<Self>) {
        self.branch_form.picked = Some(branch);
        cx.notify();
    }

    pub fn set_creating(&mut self, creating: bool, cx: &mut Context<Self>) {
        self.branch_form = BranchForm {
            creating,
            ..BranchForm::default()
        };
        cx.notify();
    }

    pub fn type_branch(&mut self, name: String, cx: &mut Context<Self>) {
        self.branch_form.name = name;
        cx.notify();
    }

    pub fn touch_branch(&mut self, cx: &mut Context<Self>) {
        self.branch_form.touched = true;
        cx.notify();
    }

    /// The new branch has its own lead on the remote, so git status is read again.
    pub fn checkout(&mut self, branch: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let server = self.server.clone();
        let params = ProjectCheckoutParams {
            branch,
            name: self.name.clone(),
        };

        self.problem = None;

        self.gesture(
            CHECKOUT,
            cx,
            async move {
                client
                    .call::<ProjectCheckoutResult>(&server, "project.checkout", params, Call::new())
                    .await
            },
            |page, answer, cx| match answer {
                Ok(_) => {
                    page.branch_form = BranchForm::default();
                    page.git = GitReading::Reading;
                    page.read_branches(cx);
                    page.read_git(cx);
                }
                Err(error) => page.problem = Some(error),
            },
        );
    }

    pub fn sync(&mut self, cx: &mut Context<Self>) {
        if self.syncing {
            return;
        }

        self.syncing = true;
        self.problem = None;
        cx.notify();

        let client = self.client.clone();
        let server = self.server.clone();
        let project = self.named();

        self.sync_task = Some(cx.spawn(async move |this, cx| {
            let answer = client
                .call::<ProjectSyncResult>(&server, "project.sync", project, Call::new())
                .await;

            let _ = this.update(cx, |page, cx| {
                page.syncing = false;
                page.problem = answer.err();
                page.read_git(cx);
                page.reread(cx);
            });
        }));
    }

    pub fn ask_unguard(&mut self, asked: Option<Unguarding>, cx: &mut Context<Self>) {
        self.unguarding = asked;
        cx.notify();
    }

    /// A protected process becomes public, a public one protected.
    pub fn turn_access(&mut self, process: String, cx: &mut Context<Self>) {
        let Some(params) = self
            .project(cx)
            .and_then(|project| access_turned(&project, &process))
        else {
            return;
        };
        let client = self.client.clone();
        let server = self.server.clone();

        self.problem = None;

        self.gesture(
            turning(&process),
            cx,
            async move {
                client
                    .call::<serde_json::Value>(&server, "project.update", params, Call::new())
                    .await
            },
            |page, answer, cx| {
                page.unguarding = None;
                page.problem = answer.err();
                page.reread(cx);
            },
        );
    }

    /// Re-read first, or the dashboard keeps the removed project's live card until the next beat.
    /// The names it published answer nothing anymore, so their records go with it.
    pub fn remove(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let server = self.server.clone();
        let project = self.named();
        let hostnames = self
            .project(cx)
            .map(|project| hostnames_of(&project.processes))
            .unwrap_or_default();
        let records = records(cx);
        let async_cx = cx.to_async();

        self.problem = None;

        self.gesture(
            REMOVE,
            cx,
            async move {
                let removed = client
                    .call::<ProjectRemoveResult>(&server, "project.remove", project, Call::new())
                    .await;

                if removed.is_ok() {
                    release(client, server, records, hostnames, &async_cx).await;
                }

                removed
            },
            |page, answer, cx| match answer {
                Ok(removed) => {
                    page.reread(cx);
                    Navigation::get(cx).update(cx, |navigation, cx| {
                        navigation.go_to(View::Dashboard, cx);
                    });
                    DashboardStore::get(cx).update(cx, |dashboard, cx| {
                        dashboard.warn(removed.warnings.unwrap_or_default(), cx);
                    });
                    forget(&page.server, &page.name, cx);
                }
                Err(error) => page.problem = Some(error),
            },
        );
    }

    pub fn toggle_env(&mut self, cx: &mut Context<Self>) {
        self.env_expanded = !self.env_expanded;
        cx.notify();
    }

    pub fn dismiss_problem(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        cx.notify();
    }

    pub fn copy(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()));
        self.copied = Some(text);
        cx.notify();

        self.copied_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1600))
                .await;

            let _ = this.update(cx, |page, cx| {
                page.copied = None;
                cx.notify();
            });
        }));
    }

    /// What an editor opens: the repository, or the project's own folder when it holds none.
    pub fn folder(&self, git: &ProjectGitStatusResult, cx: &App) -> String {
        if git.root.is_empty() {
            self.project(cx)
                .map(|project| project.path)
                .unwrap_or_default()
        } else {
            git.root.clone()
        }
    }

    pub fn project(&self, cx: &App) -> Option<contract::Project> {
        Snapshot::get(cx)
            .read(cx)
            .project(Some(&self.server), &self.name)
            .cloned()
    }

    fn reread(&self, cx: &mut Context<Self>) {
        Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.reread(cx));
    }
}
