use std::collections::BTreeMap;
use std::sync::Arc;

use contract::{ErrorCode, Machine, ProcessState, ProjectProcess, ProjectState, ServiceStatus, Snapshot, Status};
use i18n::t;
use modules::{ContextOptions, DEFAULT_INSTALL_PATH, Module, not_installed};
use tmux::Collection;

use crate::detect::below;
use crate::holders::elsewhere;
use crate::processes::ProcessTable;
use crate::projects::head;
use crate::{Reader, Result, machine};

impl Reader {
    pub fn snapshot(&self) -> Snapshot {
        // Before the reading spawns anything, or its own work would weigh in the first sample.
        let cpu_percent = self.cpu.read(self.ctx(), &self.options.sleep);
        let table = self.processes();
        let collected = self.collect();

        Snapshot {
            machine: Machine { cpu_percent, ..machine(self.ctx(), &self.options.agent_version) },
            services: Some(self.services(false)),
            projects: Some(self.listed(&collected, &table)),
            sessions: Some(self.sessions(&table, &collected.panes())),
            license: self.license(),
        }
    }

    pub fn status(&self) -> Status {
        Status { services: Some(self.services(false)), projects: Some(self.projects()) }
    }

    pub fn service_status(&self, id: &str) -> Result<ServiceStatus> {
        let Some(module) = self.module(id) else {
            return Err(unknown_service(id).into());
        };

        let ctx = self.module_context(module.as_ref());
        let status = module.status(&ctx)?;

        if !status.installed {
            return Err(not_installed(id, &module.manifest().name).into());
        }

        let mut service = status.service(&module.manifest());
        service.configured = !self.deferred().iter().any(|deferred| deferred == id);

        // The CLI sign-in check costs a round trip: worth it for one module, never in a snapshot.
        if let Some(account) = module.account() {
            service.login = account.login(&ctx);
        }

        Ok(service)
    }

    pub(crate) fn module(&self, id: &str) -> Option<Arc<dyn Module>> {
        self.options.registry.as_ref()?.get(id)
    }

    pub(crate) fn module_context(&self, module: &dyn Module) -> modules::Context {
        let install_path =
            if self.options.install_path.is_empty() { DEFAULT_INSTALL_PATH.to_string() } else { self.options.install_path.clone() };

        modules::Context::new(ContextOptions {
            now: Some(self.options.now.clone()),
            install_path,
            ..ContextOptions::new(self.options.sys.clone(), module.manifest())
        })
    }

    /// Configured comes from the deferred list, not the module: upgrade drift would read as questions nobody answered.
    pub(crate) fn services(&self, with_credentials: bool) -> Vec<ServiceStatus> {
        let Some(registry) = &self.options.registry else {
            return Vec::new();
        };

        let deferred = self.deferred();
        let mut services = Vec::new();

        for module in registry.all() {
            let status = match module.status(&self.module_context(module.as_ref())) {
                Ok(status) if status.installed => status,
                _ => continue,
            };

            let mut service = status.service(&module.manifest());
            service.configured = !deferred.contains(&service.id);
            if !with_credentials {
                service.credentials.clear();
            }

            services.push(service);
        }

        services
    }

    pub(crate) fn collect(&self) -> Collection {
        tmux::collect(self.ctx(), &self.options.tmux)
    }

    pub(crate) fn projects(&self) -> Vec<contract::Project> {
        self.listed(&self.collect(), &self.processes())
    }

    fn listed(&self, collected: &Collection, table: &ProcessTable) -> Vec<contract::Project> {
        let ctx = self.ctx();
        let file = self.registry();
        let panes = collected.panes();
        let memory = table.ram(&panes);
        let held = self.holders(table, &panes);
        let mut branches = BTreeMap::new();

        let root = self.projects_root();

        self.heal_environment(&file);

        let mut projects = Vec::with_capacity(file.projects.len());

        for declared in &file.projects {
            let mut project = declared.contract(&root);
            let mut processes = project.processes.take().unwrap_or_default();

            for (at, process) in declared.processes.iter().enumerate() {
                let window = declared.window(&process.id);

                let holder = elsewhere(&held, process.port, &window);

                let without;
                let seen = if holder.is_empty() {
                    collected
                } else {
                    without = collected.without(process.port);
                    &without
                };

                let environment = declared.process_environment(&root, &file.domain, process);
                let entry = &mut processes[at];

                entry.held_by = holder;
                entry.env_changed = collected.env_changed(&window, &registry::list(&environment));
                entry.state = tmux::state(ctx, &self.options.tmux, &window, &process.pkgmgr, process.port, seen);
                entry.url = process.url();
                entry.pid = collected.pid(&window);
                entry.ram_mb = memory.get(&window).copied().unwrap_or(0);
                entry.uptime_s = collected.seconds(&window);
            }

            project.state = aggregate(&processes);
            project.processes = Some(processes);
            project.url = declared.url();

            // The registry's branch stands until there is a working tree to read HEAD from.
            let head = self.branch(&mut branches, declared);
            if !head.is_empty() {
                project.branch = head;
            }

            projects.push(project);
        }

        projects
    }

    /// Reads .git/HEAD instead of spawning git, which takes ten milliseconds just to start.
    fn branch(&self, cache: &mut BTreeMap<String, String>, project: &registry::Project) -> String {
        let projects = self.projects_root();

        let root = project.root_path(&projects);
        if root.is_empty() {
            return String::new();
        }

        cache.entry(root.clone()).or_insert_with(|| head(self.ctx(), &projects, &below(&projects, &root))).clone()
    }
}

pub(crate) fn unknown_service(id: &str) -> protocol::Error {
    protocol::Error::new(ErrorCode::ServiceNotFound, t!("state.service.unknown", id)).with_fix(t!("state.service.unknown.fix"))
}

pub(crate) fn aggregate(processes: &[ProjectProcess]) -> ProjectState {
    let count = |state: ProcessState| processes.iter().filter(|process| process.state == state).count();
    let ours = processes.iter().filter(|process| process.state != ProcessState::Service && process.state != ProcessState::Down).count();

    if count(ProcessState::Failed) > 0 {
        return ProjectState::Failed;
    }

    if count(ProcessState::Starting) > 0 {
        return ProjectState::Starting;
    }

    if processes.is_empty() {
        return ProjectState::Stopped;
    }

    if ours == 0 {
        return if count(ProcessState::Service) > 0 { ProjectState::Service } else { ProjectState::Down };
    }

    let external = count(ProcessState::External);
    let up = count(ProcessState::Online) + external;

    if up == ours && external == ours {
        return ProjectState::External;
    }

    if up == ours {
        return ProjectState::Online;
    }

    if up > 0 {
        return ProjectState::Partial;
    }

    ProjectState::Stopped
}
