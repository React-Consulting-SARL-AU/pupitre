use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use agent_client::{AgentClient, Call, CallError};
use contract::Project;
use contract::schema::{
    PROJECT_DIR_CAPABILITY, PROJECT_REPO_CAPABILITY, ProjectAddResult, ProjectUpdateParams,
    ProjectUpdateParamsPatch,
};
use gpui::{Context, Entity, Task};

use crate::i18n::t;
use crate::stores::snapshot::Snapshot;
use crate::views::access::store::Access;
use crate::views::project::dns::{publish, records, release};
use crate::views::project::folder::{
    FolderProblem, cleaned, folder_problem, folders, group_of, leaf_of, under,
};
use crate::views::project::ports::{Held, RowProblem, held_by, held_subdomains, hostnames_of};
use crate::views::project::processes::{
    Edit, Exposure, ProcessDraft, ProcessProblem, SpanProblem, applied, follow_processes, new_span,
    process_patches, process_problem, processes_from_project, processes_ready, row_problems,
    span_problem,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    General,
    Runtimes,
    Processes,
    Access,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConfigDraft {
    /// The folder grouping the project, apart from the project's own.
    pub folder: String,
    pub repo: String,
    pub branch: String,
    pub boot: bool,
    /// A tool left out runs at the machine's default version.
    pub runtimes: BTreeMap<String, String>,
    pub processes: Vec<ProcessDraft>,
    pub protected: bool,
}

impl ConfigDraft {
    fn from(project: &Project) -> Self {
        Self {
            folder: group_of(&project.dir).to_owned(),
            repo: project.repo.clone().unwrap_or_default(),
            branch: project.branch.clone().unwrap_or_default(),
            boot: project.boot == Some(true),
            runtimes: project.runtimes.clone().unwrap_or_default(),
            processes: processes_from_project(&project.processes),
            protected: project.protected != Some(false),
        }
    }
}

pub enum Run {
    Idle,
    Saving,
    Saved {
        project: Box<Project>,
        warnings: Vec<String>,
        /// The registry is rewritten, but the names on the web were not all written.
        sync: Option<CallError>,
    },
    Failed(CallError),
}

/// The configuration tab's draft: opened on the project as it was, so a snapshot re-read never resets it under the reader.
pub struct ProjectConfig {
    client: Arc<AgentClient>,
    server: String,
    pub project: Project,
    pub draft: ConfigDraft,
    pub exposure: Option<Exposure>,
    pub part: Part,
    held: Held,
    others: Vec<Project>,
    /// False for an agent that predates a folder in the patch.
    pub moves: bool,
    /// False for an agent that predates a repository in the patch: the field stays read only and nothing is sent.
    pub repos: bool,
    pub run: Run,
    /// The server's access keys, held once the Access part opened.
    pub access: Option<Entity<Access>>,
    saving: Option<Task<()>>,
}

fn project_of(answer: ProjectAddResult) -> (Project, Vec<String>) {
    let project = Project {
        boot: answer.boot,
        branch: answer.branch,
        dir: answer.dir,
        name: answer.name,
        path: answer.path,
        processes: answer.processes,
        protected: answer.protected,
        repo: answer.repo,
        runtimes: answer.runtimes,
        state: answer.state,
        url: answer.url,
    };

    (project, answer.warnings.unwrap_or_default())
}

impl ProjectConfig {
    pub fn new(
        client: Arc<AgentClient>,
        server: String,
        project: Project,
        others: &[Project],
        exposure: Option<Exposure>,
        part: Part,
    ) -> Self {
        let hello = client.session(&server);
        let announced =
            |capability: &str| hello.as_ref().is_some_and(|hello| hello.allows(capability));
        let (repos, moves) = (
            announced(PROJECT_REPO_CAPABILITY),
            announced(PROJECT_DIR_CAPABILITY),
        );

        Self {
            client,
            server,
            draft: ConfigDraft::from(&project),
            held: held_by(others, Some(&project.name)),
            others: others
                .iter()
                .filter(|other| other.name != project.name)
                .cloned()
                .collect(),
            moves,
            repos,
            project,
            exposure,
            part,
            run: Run::Idle,
            access: None,
            saving: None,
        }
    }

    fn edited(&mut self, change: impl FnOnce(&mut ConfigDraft), cx: &mut Context<Self>) {
        change(&mut self.draft);

        if !matches!(self.run, Run::Saving) {
            self.run = Run::Idle;
        }

        cx.notify();
    }

    /// The keys that open the project are read each time the Access part opens, as Electron's are.
    pub fn set_part(&mut self, part: Part, cx: &mut Context<Self>) {
        self.part = part;

        if part == Part::Access && self.gated() {
            let access = Access::get(cx);

            access.update(cx, |access, cx| access.reread(cx));
            self.access = Some(access);
        }

        cx.notify();
    }

    pub fn set_folder(&mut self, value: String, cx: &mut Context<Self>) {
        self.edited(|draft| draft.folder = value, cx);
    }

    /// A project that takes up the whole projects folder has no folder of its own to move.
    pub fn sortable(&self) -> bool {
        !matches!(self.project.dir.as_str(), "" | ".")
    }

    pub fn folders(&self) -> Vec<String> {
        folders(&self.others)
    }

    /// The folder the save moves the project to, if it does.
    pub fn destination(&self) -> Option<String> {
        let folder = cleaned(&self.draft.folder);

        (self.moves && self.sortable() && folder != group_of(&self.project.dir))
            .then(|| under(folder, leaf_of(&self.project.dir)))
    }

    pub fn folder_problem(&self) -> Option<FolderProblem> {
        self.destination()
            .and_then(|_| folder_problem(&self.draft.folder, &self.others))
    }

    pub fn set_repo(&mut self, value: String, cx: &mut Context<Self>) {
        self.edited(|draft| draft.repo = value, cx);
    }

    /// Git would read a leading dash as one of its options, and an address never holds a space.
    pub fn repo_refused(&self) -> bool {
        let repo = self.draft.repo.trim();

        repo.starts_with('-') || repo.contains(char::is_whitespace)
    }

    pub fn set_branch(&mut self, value: String, cx: &mut Context<Self>) {
        self.edited(|draft| draft.branch = value, cx);
    }

    pub fn set_boot(&mut self, value: bool, cx: &mut Context<Self>) {
        self.edited(|draft| draft.boot = value, cx);
    }

    /// An empty version unpins the tool.
    pub fn set_runtime(&mut self, tool: &str, version: &str, cx: &mut Context<Self>) {
        self.edited(
            |draft| {
                if version.is_empty() {
                    draft.runtimes.remove(tool);
                } else {
                    draft.runtimes.insert(tool.to_owned(), version.to_owned());
                }
            },
            cx,
        );
    }

    pub fn set_protected(&mut self, value: bool, cx: &mut Context<Self>) {
        self.edited(|draft| draft.protected = value, cx);
    }

    pub fn edit(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let exposure = self.exposure.is_some();
        let next = applied(
            &self.draft.processes,
            edit,
            &self.held,
            exposure,
            new_span(self.spans()),
        );
        let followed = follow_processes(
            &next,
            &self.project.name,
            exposure,
            &held_subdomains(&self.held.hostnames),
        );

        self.edited(|draft| draft.processes = followed, cx);
    }

    /// False for an agent that has no access gate: nothing about protection is sent to it.
    pub fn gated(&self) -> bool {
        self.project.protected.is_some()
    }

    /// False for an agent that predates spans: the field stays hidden and nothing is sent.
    pub fn spans(&self) -> bool {
        self.project
            .processes
            .iter()
            .any(|process| process.port_span.is_some())
    }

    /// An empty branch or repository field means "leave it", never "clear it".
    pub fn patch(&self) -> ProjectUpdateParamsPatch {
        let repo = self.draft.repo.trim();
        let branch = self.draft.branch.trim();
        let declared = &self.project;

        ProjectUpdateParamsPatch {
            dir: self.destination(),
            repo: (self.repos && !repo.is_empty() && Some(repo) != declared.repo.as_deref())
                .then(|| repo.to_owned()),
            branch: (!branch.is_empty() && Some(branch) != declared.branch.as_deref())
                .then(|| branch.to_owned()),
            boot: (self.draft.boot != (declared.boot == Some(true))).then_some(self.draft.boot),
            runtimes: (self.draft.runtimes != declared.runtimes.clone().unwrap_or_default())
                .then(|| self.draft.runtimes.clone()),
            protected: declared
                .protected
                .filter(|protected| *protected != self.draft.protected)
                .map(|_| self.draft.protected),
            processes: Some(process_patches(
                &self.draft.processes,
                self.exposure.is_some(),
            )),
        }
    }

    pub fn changed(&self) -> bool {
        let patch = self.patch();
        let declared = process_patches(
            &processes_from_project(&self.project.processes),
            self.exposure.is_some(),
        );

        patch.processes.as_ref() != Some(&declared)
            || patch.dir.is_some()
            || patch.repo.is_some()
            || patch.branch.is_some()
            || patch.boot.is_some()
            || patch.runtimes.is_some()
            || patch.protected.is_some()
    }

    pub fn process_problem(&self, index: usize) -> Option<ProcessProblem> {
        process_problem(&self.draft.processes, index)
    }

    pub fn span_problem(&self, index: usize) -> Option<SpanProblem> {
        span_problem(&self.draft.processes, index, &self.held)
    }

    pub fn row_problems(&self, index: usize) -> Vec<Option<RowProblem>> {
        row_problems(
            &self.draft.processes,
            index,
            &self.held,
            self.exposure.is_some(),
        )
    }

    pub fn refused(&self) -> bool {
        self.repo_refused()
            || self.folder_problem().is_some()
            || (0..self.draft.processes.len()).any(|index| {
                self.process_problem(index).is_some()
                    || self.row_problems(index).iter().any(Option::is_some)
                    || (self.spans() && self.span_problem(index).is_some())
            })
    }

    pub fn ready(&self) -> bool {
        processes_ready(&self.draft.processes, &self.held, self.exposure.is_some())
            && !self.repo_refused()
            && self.folder_problem().is_none()
            && self.changed()
    }

    pub fn restarts(&self) -> Vec<String> {
        let moved = self.destination().is_some();

        self.draft
            .processes
            .iter()
            .filter(|current| {
                let dir = match current.dir.trim() {
                    "" => ".",
                    dir => dir,
                };

                self.project.processes.iter().any(|declared| {
                    declared.id == current.id
                        && (moved || declared.cmd != current.cmd.trim() || declared.dir != dir)
                })
            })
            .map(|current| current.id.clone())
            .collect()
    }

    /// Without an exposure every published name goes with the next save, but an untouched draft saves nothing.
    pub fn dropped(&self) -> Vec<String> {
        if !self.changed() {
            return Vec::new();
        }

        let kept: HashSet<String> = if self.exposure.is_some() {
            self.draft
                .processes
                .iter()
                .flat_map(|current| {
                    current
                        .rows
                        .iter()
                        .filter(|row| row.publish && row.whole)
                        .map(|row| row.web.trim().to_owned())
                })
                .collect()
        } else {
            HashSet::new()
        };

        hostnames_of(&self.project.processes)
            .into_iter()
            .filter(|hostname| !kept.contains(hostname))
            .collect()
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        if matches!(self.run, Run::Saving) {
            return;
        }

        let params = ProjectUpdateParams {
            name: self.project.name.clone(),
            patch: self.patch(),
        };
        let client = self.client.clone();
        let server = self.server.clone();
        let before = hostnames_of(&self.project.processes);
        let exposed = self.exposure.is_some();
        let dropped = !self.dropped().is_empty();
        let (released, published) = (records(cx), records(cx));
        let strings = t(cx);

        self.run = Run::Saving;
        cx.notify();

        self.saving = Some(cx.spawn(async move |this, cx| {
            let answer = client
                .call::<ProjectAddResult>(&server, "project.update", params, Call::new())
                .await;
            let mut sync = None;

            if let Ok(updated) = &answer {
                let kept = hostnames_of(&updated.processes);
                let gone = before
                    .into_iter()
                    .filter(|hostname| !kept.contains(hostname))
                    .collect();

                release(client.clone(), server.clone(), released, gone, cx).await;

                if exposed && (!kept.is_empty() || dropped) {
                    sync = publish(client, server, published, strings, cx).await.err();
                }
            }

            let _ = this.update(cx, |config, cx| {
                config.run = match answer {
                    Ok(answer) => {
                        let (project, warnings) = project_of(answer);

                        config.draft = ConfigDraft::from(&project);
                        config.project = project.clone();

                        Run::Saved {
                            project: Box::new(project),
                            warnings,
                            sync,
                        }
                    }
                    Err(error) => Run::Failed(error),
                };

                Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.reread(cx));
                cx.notify();
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::project::processes::Access;

    fn intranet() -> Project {
        serde_json::from_str(
            r#"{"name":"intranet","dir":"intranet","path":"/p/i","state":"online","protected":true,"repo":"https://github.com/eapc/intranet.git","branch":"main","processes":[
            {"id":"server","pkgmgr":"gradle","host":"127.0.0.1","port":8081,"cmd":"./gradlew bootRun","dir":".","path":"/p/i","routes":[{"label":"api","port":8081,"hostname":"api.example.dev"}],"state":"online"},
            {"id":"client","pkgmgr":"pnpm","host":"127.0.0.1","port":3001,"cmd":"pnpm dev","dir":"client","path":"/p/i/client","routes":[{"label":"web","port":3001}],"state":"online","protected":false}]}"#,
        )
        .unwrap_or_else(|error| panic!("{error}"))
    }

    fn config(exposure: bool) -> ProjectConfig {
        let exposure = exposure.then(|| Exposure {
            provider: crate::views::project::processes::Provider::Cloudflare,
            host: "1.2.3.4".into(),
        });

        ProjectConfig {
            client: Arc::new(AgentClient::new(
                Arc::new(crate::testing::Nowhere),
                agent_client::ClientOptions::default(),
            )),
            server: "demo-atelier".into(),
            draft: ConfigDraft::from(&intranet()),
            held: Held::default(),
            others: vec![Project {
                name: "api".into(),
                dir: "acme/api".into(),
                ..intranet()
            }],
            moves: true,
            repos: true,
            project: intranet(),
            exposure,
            part: Part::General,
            run: Run::Idle,
            access: None,
            saving: None,
        }
    }

    #[test]
    fn an_untouched_draft_sends_nothing() {
        let config = config(true);

        assert!(!config.changed());
        assert!(!config.ready());
        assert!(config.restarts().is_empty());
        assert!(config.dropped().is_empty());
    }

    #[test]
    fn a_draft_opened_and_untouched_announces_no_restart_and_no_dropped_address() {
        let mut config = config(false);

        assert!(config.restarts().is_empty());
        assert!(config.dropped().is_empty());

        config.draft.branch = "next".into();

        assert!(config.restarts().is_empty());
        assert_eq!(config.dropped(), vec!["api.example.dev".to_owned()]);
    }

    #[test]
    fn a_changed_command_restarts_its_process_and_a_dropped_name_is_named() {
        let mut config = config(true);
        let server = config.draft.processes[0].key;
        let row = config.draft.processes[0].rows[0].key;

        config.draft.processes = applied(
            &config.draft.processes,
            Edit::Cmd(server, "./gradlew run".into()),
            &Held::default(),
            true,
            1,
        );
        config.draft.processes = applied(
            &config.draft.processes,
            Edit::RowPublish(server, row, false),
            &Held::default(),
            true,
            1,
        );

        assert_eq!(config.restarts(), vec!["server".to_owned()]);
        assert_eq!(config.dropped(), vec!["api.example.dev".to_owned()]);
        assert!(config.ready());
    }

    #[test]
    fn protection_and_branch_travel_only_when_they_change() {
        let mut config = config(false);

        config.draft.branch = "  ".into();
        config.draft.protected = false;

        let patch = config.patch();

        assert_eq!(patch.branch, None);
        assert_eq!(patch.protected, Some(false));

        config.draft.processes[1].access = Access::Project;
        assert_eq!(
            config.patch().processes.unwrap_or_default()[1].protected,
            None
        );
    }

    #[test]
    fn a_moved_repository_travels_alone_and_only_to_an_agent_that_reads_it() {
        let mut config = config(false);
        let moved = "git@gitlab.com:eapc/intranet.git";

        config.draft.repo = "  ".into();
        assert_eq!(
            config.patch().repo,
            None,
            "an empty field leaves the repository"
        );
        assert!(!config.changed());

        config.draft.repo = format!(" {moved} ");
        assert_eq!(config.patch().repo.as_deref(), Some(moved));
        assert!(config.changed() && config.ready());
        assert!(
            config.restarts().is_empty(),
            "a repository restarts nothing"
        );

        config.repos = false;
        assert_eq!(
            config.patch().repo,
            None,
            "an older agent would drop it unread"
        );
    }

    #[test]
    fn a_folder_moves_the_project_under_its_own_name_and_restarts_it() {
        let mut config = config(false);
        assert_eq!(config.folders(), ["acme"]);

        config.draft.folder = " acme/ ".into();
        assert_eq!(config.patch().dir.as_deref(), Some("acme/intranet"));
        assert!(config.changed() && config.ready());
        assert_eq!(config.restarts(), ["server", "client"]);

        for refused in ["two words", "acme/api"] {
            config.draft.folder = refused.into();
            assert!(config.refused() && !config.ready(), "{refused}");
        }

        config.draft.folder = " ".into();
        assert!(!config.changed(), "back where it is");

        config.draft.folder = "acme".into();
        config.moves = false;
        assert_eq!(
            config.patch().dir,
            None,
            "an older agent would drop it unread"
        );
    }

    #[test]
    fn a_repository_git_would_read_as_an_option_is_refused_before_saving() {
        let mut config = config(false);

        for refused in ["--upload-pack=touch", "https://example.org/a b.git"] {
            config.draft.repo = refused.into();

            assert!(
                config.repo_refused() && config.refused() && !config.ready(),
                "{refused}"
            );
        }
    }
}
