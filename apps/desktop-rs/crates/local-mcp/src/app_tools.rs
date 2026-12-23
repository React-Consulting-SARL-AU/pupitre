use std::collections::BTreeMap;

use contract::AgentError;
use contract::naming::{Naming, WebNames};
use contract::ports::ReservedPorts;
use contract::schema::{
    CatalogResult, DbDropParams, DbDropResult, DbDumpResult, DbListParams, DbListResult,
    DbListResultDatabasesItem as Database, DbUrlParamsEngine as Engine, InstallCheckResult,
    InstallResult, Manifest, Project, ProjectAddParams, ProjectAddResult, ProjectDetectParams,
    ProjectDetectParams0, ProjectDetectParams1, ProjectListResult, ProjectRemoveResult,
    ProjectUpdateParams, ProjectUpdateParamsPatch, ProjectUpdateResult, UninstallResult,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::changes::{
    ChangeLine, ModuleConfig, Say, add_lines, database_lines, detail_text, module_lines,
    module_subject, reboot_lines, remove_lines, update_lines,
};
use crate::names::APP_MCP_NAME;
use crate::schemas::tool_schema;
use crate::session::{Hints, McpServer, ToolInfo, ToolResult};
use crate::tools::{APP_MCP_INSTRUCTIONS, APP_MCP_TOOLS, Gate, tool_texts};
use crate::validate::validate;

const REFUSED_BY_OWNER: &str =
    "The owner did not allow this change in the Pupitre app. Ask them before trying again.";

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Machine {
    pub id: String,
    pub name: String,
    /// The client entry that runs and reads this machine's projects and services.
    pub entry: String,
}

/// What a machine is using now; `cpu_percent` is missing from an agent too old to say it.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct MachineUse {
    pub cores: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_percent: Option<f64>,
    pub ram_used_mb: u64,
    pub ram_total_mb: u64,
    pub disk_free_gb: f64,
    pub disk_total_gb: f64,
}

#[derive(serde::Serialize)]
struct ListedMachine {
    #[serde(flatten)]
    machine: Machine,
    #[serde(rename = "usage", skip_serializing_if = "Option::is_none")]
    used: Option<MachineUse>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForwardInfo {
    pub id: String,
    pub server_id: String,
    pub label: String,
    pub local_port: u16,
    pub remote_port: u16,
    pub kept: bool,
    pub reconnecting: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opening {
    pub keep: bool,
    /// Imposed: a sign-in that calls back on one port only works there.
    pub local_port: Option<u16>,
    /// The server's own number when it is free here.
    pub prefer_remote: bool,
}

/// What the owner reads in the allow dialog before a change runs, worded in the app's language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalRequest {
    pub tool: &'static str,
    pub server_id: String,
    pub server_name: String,
    pub title: String,
    pub detail: String,
}

/// Everything the tools reach; calls block, as each MCP connection is served on its own thread.
pub trait McpDeps: Say + Send + Sync {
    fn machines(&self) -> Vec<Machine>;

    /// What each machine that answers in time is using, by id; one that does not answer is left out.
    fn uses(&self, machines: &[Machine]) -> BTreeMap<String, MachineUse>;

    fn catalog(&self, server: &str) -> Result<CatalogResult, Box<AgentError>>;

    fn projects(&self, server: &str) -> Result<ProjectListResult, Box<AgentError>>;

    fn detect(&self, server: &str, params: &ProjectDetectParams) -> Result<Value, Box<AgentError>>;

    /// The configuration keys the catalogue marks as secrets, per module.
    fn secret_fields(
        &self,
        server: &str,
        modules: &[String],
    ) -> Result<BTreeMap<String, Vec<String>>, Box<AgentError>>;

    /// The values installed modules hold now, secrets left out; `wanted` keeps to these modules.
    fn configs(&self, server: &str, wanted: Option<&[String]>) -> ModuleConfig;

    fn check(
        &self,
        server: &str,
        modules: &[String],
        config: &ModuleConfig,
    ) -> Result<InstallCheckResult, Box<AgentError>>;

    fn install(
        &self,
        server: &str,
        modules: &[String],
        config: &ModuleConfig,
    ) -> Result<InstallResult, Box<AgentError>>;

    fn uninstall(
        &self,
        server: &str,
        modules: &[String],
    ) -> Result<UninstallResult, Box<AgentError>>;

    fn add_project(
        &self,
        server: &str,
        params: &ProjectAddParams,
    ) -> Result<ProjectAddResult, Box<AgentError>>;

    fn update_project(
        &self,
        server: &str,
        params: &ProjectUpdateParams,
    ) -> Result<ProjectUpdateResult, Box<AgentError>>;

    fn remove_project(
        &self,
        server: &str,
        name: &str,
    ) -> Result<ProjectRemoveResult, Box<AgentError>>;

    fn ports(&self, server: &str) -> Result<ReservedPorts, Box<AgentError>>;

    /// Refused when the owner closed this engine to AI agents.
    fn databases(&self, server: &str, engine: Engine) -> Result<DbListResult, Box<AgentError>>;

    /// Its size and its tables, worded for the owner; empty when the engine says neither.
    fn figures(&self, engine: Engine, database: &Database) -> String;

    fn export_database(
        &self,
        server: &str,
        params: &DbDropParams,
    ) -> Result<DbDumpResult, Box<AgentError>>;

    fn drop_database(
        &self,
        server: &str,
        params: &DbDropParams,
    ) -> Result<DbDropResult, Box<AgentError>>;

    /// Answers once the server accepted, long before it is back.
    fn reboot(&self, server: &str) -> Result<(), Box<AgentError>>;

    fn forwards(&self) -> Vec<ForwardInfo>;

    fn open_forward(
        &self,
        server: &str,
        port: u16,
        opening: Opening,
        label: &str,
    ) -> Result<ForwardInfo, Box<AgentError>>;

    fn close_forward(&self, id: &str);

    /// `ssh -L` listens only once authenticated: the model gets an address that answers.
    fn listening(&self, port: u16) -> bool;

    /// True once the owner allowed it in the app; false when refused, unanswered or with no window to ask in.
    fn confirm(&self, request: &ApprovalRequest) -> bool;

    /// The owner chose to let changes run without asking.
    fn unattended(&self) -> bool;
}

/// The app's own MCP server, `pupitre`, for the laptop's Claude and Codex.
pub struct AppMcp<D: McpDeps> {
    pub deps: D,
    pub version: String,
}

#[derive(Deserialize)]
struct ServerArg {
    server: String,
}

#[derive(Deserialize)]
struct DetectArgs {
    repo: Option<String>,
    branch: Option<String>,
    dir: Option<String>,
}

#[derive(Deserialize)]
struct ModulesArgs {
    modules: Vec<String>,
    #[serde(default)]
    config: ModuleConfig,
}

#[derive(Deserialize)]
struct AddArgs {
    project: ProjectAddParams,
}

#[derive(Deserialize)]
struct UpdateArgs {
    name: String,
    patch: ProjectUpdateParamsPatch,
}

#[derive(Deserialize)]
struct RemoveArgs {
    name: String,
}

#[derive(Deserialize)]
struct ForwardOpenArgs {
    port: u16,
    local_port: Option<u16>,
    keep: Option<bool>,
}

#[derive(Deserialize)]
struct ForwardCloseArgs {
    port: u16,
}

const EXPOSURES: [&str; 2] = ["exposure.cloudflare", "exposure.caddy"];

/// The agent takes a module's configuration as a whole: what the call leaves out keeps its value.
fn completed(given: ModuleConfig, held: ModuleConfig) -> ModuleConfig {
    let mut whole = given;

    for (module, values) in held {
        let asked = whole.entry(module).or_default();

        for (key, value) in values {
            asked.entry(key).or_insert(value);
        }
    }

    whole
}

struct Change {
    subject: String,
    lines: Vec<ChangeLine>,
}

fn pretty(value: &impl serde::Serialize) -> ToolResult {
    ToolResult::text(serde_json::to_string_pretty(value).unwrap_or_default())
}

fn described(error: &AgentError) -> String {
    let fix = error
        .fix
        .as_ref()
        .map(|fix| format!("\n{fix}"))
        .unwrap_or_default();

    format!("{}: {}{fix}", error.code, error.message)
}

fn answered<T: serde::Serialize>(answer: Result<T, Box<AgentError>>) -> ToolResult {
    match answer {
        Ok(result) => pretty(&result),
        Err(error) => ToolResult::refusal(described(&error)),
    }
}

fn args<T: DeserializeOwned>(tool: &str, raw: &Value) -> Result<T, ToolResult> {
    serde_json::from_value(raw.clone())
        .map_err(|error| ToolResult::refusal(format!("invalid arguments for {tool}: {error}")))
}

/// The keys the catalogue marks as secrets, per wanted module: `McpDeps::secret_fields` from the manifests.
pub fn secret_fields_of(
    manifests: &[Manifest],
    modules: &[String],
) -> BTreeMap<String, Vec<String>> {
    manifests
        .iter()
        .filter(|manifest| modules.contains(&manifest.id))
        .map(|manifest| {
            let keys = manifest
                .fields
                .iter()
                .filter_map(|field| serde_json::to_value(field).ok())
                .filter(|field| {
                    field["kind"] == "secret"
                        || (field["kind"] == "list" && field["items"] == "secret")
                })
                .filter_map(|field| field["key"].as_str().map(str::to_owned))
                .collect();

            (manifest.id.clone(), keys)
        })
        .collect()
}

fn secret_keys_in(config: &ModuleConfig, secrets: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    config
        .iter()
        .flat_map(|(module, fields)| {
            fields
                .keys()
                .filter(|key| {
                    let root = key.split('.').next().unwrap_or(key);

                    secrets
                        .get(module)
                        .is_some_and(|secret| secret.iter().any(|one| one == root))
                })
                .map(move |key| format!("{module}.{key}"))
        })
        .collect()
}

fn opened_view(forward: &ForwardInfo) -> Value {
    let mut view = json!({
        "address": format!("127.0.0.1:{}", forward.local_port),
        "kept": forward.kept,
        "local_port": forward.local_port,
        "remote_port": forward.remote_port,
        "server": forward.server_id,
    });

    if forward.reconnecting {
        view["reconnecting"] = Value::Bool(true);
    }

    view
}

fn engine_name(engine: Engine) -> &'static str {
    match engine {
        Engine::Mysql => "MySQL",
        Engine::Postgres => "PostgreSQL",
        Engine::Mongodb => "MongoDB",
    }
}

fn title_key(tool: &str) -> &'static str {
    match tool {
        "db_drop" => "mcpDbDrop",
        "db_export" => "mcpDbExport",
        "module_install" => "mcpModuleInstall",
        "module_uninstall" => "mcpModuleUninstall",
        "project_add" => "mcpProjectAdd",
        "project_remove" => "mcpProjectRemove",
        "server_reboot" => "mcpServerReboot",
        _ => "mcpProjectUpdate",
    }
}

impl<D: McpDeps> AppMcp<D> {
    /// Asked once the arguments are read and the server is known, so the owner never sees a call that could not run.
    fn confirmed<T: serde::Serialize>(
        &self,
        tool: &'static str,
        machine: &Machine,
        describe: impl FnOnce() -> Change,
        run: impl FnOnce() -> Result<T, Box<AgentError>>,
    ) -> ToolResult {
        if !self.deps.unattended() {
            let Change { subject, lines } = describe();
            let request = ApprovalRequest {
                tool,
                server_id: machine.id.clone(),
                server_name: machine.name.clone(),
                title: self.deps.say(
                    title_key(tool),
                    &[("server", &machine.name), ("subject", &subject)],
                ),
                detail: detail_text(&lines, &self.deps.say("mcpAskedBy", &[])),
            };

            if !self.deps.confirm(&request) {
                return ToolResult::refusal(REFUSED_BY_OWNER);
            }
        }

        answered(run())
    }

    /// A project the agent cannot read now is described from the call alone.
    fn held_project(&self, server: &str, name: &str) -> Option<Project> {
        self.deps
            .projects(server)
            .ok()
            .and_then(|listed| listed.projects.into_iter().find(|one| one.name == name))
    }

    fn manifests(&self, server: &str) -> Vec<Manifest> {
        self.deps
            .catalog(server)
            .map(|catalog| catalog.modules)
            .unwrap_or_default()
    }

    /// The domain a server publishes and its own affixes, empty when no exposure says them.
    fn server_names(&self, server: &str) -> WebNames {
        let held = self
            .deps
            .configs(server, Some(&EXPOSURES.map(str::to_owned)));
        let text = |values: &BTreeMap<String, Value>, key: &str| {
            values
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };

        held.values()
            .find(|values| !text(values, "domain").is_empty())
            .map(|values| WebNames {
                domain: text(values, "domain"),
                naming: Naming::new(&text(values, "name_prefix"), &text(values, "name_suffix")),
                previous: None,
            })
            .unwrap_or_default()
    }

    /// The modules, each installed one with the values it holds.
    fn catalogue(&self, server: &str) -> ToolResult {
        let catalog = match self.deps.catalog(server) {
            Ok(catalog) => catalog,
            Err(error) => return ToolResult::refusal(described(&error)),
        };
        let held = self.deps.configs(server, None);
        let mut view = json!(catalog);

        for module in view["modules"].as_array_mut().into_iter().flatten() {
            if let Some(values) = module["id"].as_str().and_then(|id| held.get(id)) {
                module["values"] = json!(values);
            }
        }

        pretty(&view)
    }

    fn module_change(&self, server: &str, modules: &[String], config: &ModuleConfig) -> Change {
        let manifests = self.manifests(server);

        Change {
            lines: module_lines(&self.deps, modules, config, &manifests),
            subject: module_subject(modules, &manifests),
        }
    }

    fn install_modules(&self, machine: &Machine, call: ModulesArgs) -> ToolResult {
        let secrets = match self.deps.secret_fields(&machine.id, &call.modules) {
            Ok(secrets) => secrets,
            Err(error) => return ToolResult::refusal(described(&error)),
        };
        let named = secret_keys_in(&call.config, &secrets);

        if !named.is_empty() {
            return ToolResult::refusal(format!(
                "secret fields are never passed through MCP: {}. Leave them out; the owner fills them in the Pupitre app.",
                named.join(", ")
            ));
        }

        let config = completed(
            call.config.clone(),
            self.deps.configs(&machine.id, Some(&call.modules)),
        );

        let check = match self.deps.check(&machine.id, &call.modules, &config) {
            Ok(check) => check,
            Err(error) => return ToolResult::refusal(described(&error)),
        };

        if !check.problems.is_empty() {
            return ToolResult::refusal(format!(
                "the configuration is refused:\n{}",
                serde_json::to_string_pretty(&check.problems).unwrap_or_default()
            ));
        }

        self.confirmed(
            "module_install",
            machine,
            || self.module_change(&machine.id, &call.modules, &call.config),
            || self.deps.install(&machine.id, &call.modules, &config),
        )
    }

    fn detect_project(&self, machine: &Machine, call: DetectArgs) -> ToolResult {
        let params = match (call.dir, call.repo) {
            (Some(dir), None) => ProjectDetectParams::V1(ProjectDetectParams1 { dir }),
            (None, Some(repo)) => ProjectDetectParams::V0(ProjectDetectParams0 {
                repo,
                branch: call.branch,
            }),
            _ => return ToolResult::refusal("name either repo (with an optional branch) or dir"),
        };

        answered(self.deps.detect(&machine.id, &params))
    }

    /// Read before the owner is asked, so the dialog says what the database holds now and never names one that is gone.
    fn change_database<T: serde::Serialize>(
        &self,
        tool: &'static str,
        machine: &Machine,
        call: &DbDropParams,
        outcome: &str,
        run: impl FnOnce() -> Result<T, Box<AgentError>>,
    ) -> ToolResult {
        let engine = engine_name(call.engine);
        let listed = match self.deps.databases(&machine.id, call.engine) {
            Ok(listed) => listed.databases,
            Err(error) => return ToolResult::refusal(described(&error)),
        };
        let Some(database) = listed.iter().find(|one| one.name == call.name) else {
            return ToolResult::refusal(format!(
                "{engine} on {} has no database named {}. Call db_list for the ones it has.",
                machine.name, call.name
            ));
        };

        self.confirmed(
            tool,
            machine,
            || Change {
                lines: database_lines(
                    &self.deps,
                    &self.deps.figures(call.engine, database),
                    outcome,
                ),
                subject: format!("{} ({engine})", call.name),
            },
            run,
        )
    }

    fn reboot(&self, machine: &Machine) -> ToolResult {
        let asked = self.confirmed(
            "server_reboot",
            machine,
            || Change {
                lines: reboot_lines(&self.deps),
                subject: machine.name.clone(),
            },
            || self.deps.reboot(&machine.id),
        );

        if asked.is_error {
            return asked;
        }

        ToolResult::text(format!(
            "{} is restarting. It comes back by itself, usually within a few minutes: until then its MCP server, {}, does not answer. \
Do not ask for another restart.",
            machine.name, machine.entry
        ))
    }

    /// Named after the process that listens there, so the app's list of forwards reads like the project.
    fn forward_label(&self, server: &str, port: u16) -> String {
        let projects = self
            .deps
            .projects(server)
            .map(|listed| listed.projects)
            .unwrap_or_default();

        projects
            .iter()
            .find_map(|project| {
                project
                    .processes
                    .iter()
                    .find(|process| {
                        process.port == port
                            || process.routes.iter().any(|route| route.port == port)
                    })
                    .map(|process| format!("{}/{}", project.name, process.id))
            })
            .unwrap_or_else(|| port.to_string())
    }

    fn open_forward(&self, machine: &Machine, call: ForwardOpenArgs) -> ToolResult {
        let keep = call.keep == Some(true);
        let opening = Opening {
            keep,
            local_port: call.local_port,
            prefer_remote: call.local_port.is_none(),
        };
        let label = self.forward_label(&machine.id, call.port);

        let forward = match self
            .deps
            .open_forward(&machine.id, call.port, opening, &label)
        {
            Ok(forward) => forward,
            Err(error) => return ToolResult::refusal(described(&error)),
        };

        if !self.deps.listening(forward.local_port) {
            if !forward.kept {
                self.deps.close_forward(&forward.id);
            }

            return ToolResult::refusal(format!(
                "the forward to port {} on {} did not come up: the app's SSH connection to the machine failed. \
Call status on the {} MCP server to check that the machine answers.",
                call.port, machine.name, machine.entry
            ));
        }

        pretty(&opened_view(&forward))
    }

    fn close_forwards(&self, machine: &Machine, call: ForwardCloseArgs) -> ToolResult {
        let matching: Vec<ForwardInfo> = self
            .deps
            .forwards()
            .into_iter()
            .filter(|forward| forward.server_id == machine.id && forward.remote_port == call.port)
            .collect();

        for forward in &matching {
            self.deps.close_forward(&forward.id);
        }

        ToolResult::text(format!(
            "{} forward(s) to port {} on {} closed.",
            matching.len(),
            call.port,
            machine.name
        ))
    }

    fn servers(&self) -> ToolResult {
        let machines = self.deps.machines();
        let mut uses = self.deps.uses(&machines);
        let listed: Vec<ListedMachine> = machines
            .into_iter()
            .map(|machine| ListedMachine {
                used: uses.remove(&machine.id),
                machine,
            })
            .collect();

        pretty(&listed)
    }

    fn forward_list(&self) -> ToolResult {
        let machines = self.deps.machines();
        let views: Vec<Value> = self
            .deps
            .forwards()
            .iter()
            .map(|forward| {
                let mut view = opened_view(forward);
                let server_name = machines
                    .iter()
                    .find(|machine| machine.id == forward.server_id)
                    .map(|machine| machine.name.clone())
                    .unwrap_or_default();

                view["label"] = Value::String(forward.label.clone());
                view["server_name"] = Value::String(server_name);
                view
            })
            .collect();

        pretty(&views)
    }

    fn run_on_machine(
        &self,
        tool: &'static str,
        machine: &Machine,
        raw: &Value,
    ) -> Result<ToolResult, ToolResult> {
        let server = machine.id.as_str();

        Ok(match tool {
            "catalog" => self.catalogue(server),
            "project_list" => answered(self.deps.projects(server)),
            "project_detect" => self.detect_project(machine, args(tool, raw)?),
            "module_install" => self.install_modules(machine, args(tool, raw)?),
            "module_uninstall" => {
                let call: ModulesArgs = args(tool, raw)?;

                self.confirmed(
                    tool,
                    machine,
                    || self.module_change(server, &call.modules, &ModuleConfig::new()),
                    || self.deps.uninstall(server, &call.modules),
                )
            }
            "project_add" => {
                let call: AddArgs = args(tool, raw)?;

                self.confirmed(
                    tool,
                    machine,
                    || Change {
                        lines: add_lines(&self.deps, &call.project, &self.server_names(server)),
                        subject: call.project.name.clone(),
                    },
                    || self.deps.add_project(server, &call.project),
                )
            }
            "project_update" => {
                let call: UpdateArgs = args(tool, raw)?;
                let params = ProjectUpdateParams {
                    name: call.name,
                    patch: call.patch,
                };

                self.confirmed(
                    tool,
                    machine,
                    || Change {
                        lines: update_lines(
                            &self.deps,
                            self.held_project(server, &params.name).as_ref(),
                            &params.patch,
                            &self.server_names(server),
                        ),
                        subject: params.name.clone(),
                    },
                    || self.deps.update_project(server, &params),
                )
            }
            "project_remove" => {
                let call: RemoveArgs = args(tool, raw)?;

                self.confirmed(
                    tool,
                    machine,
                    || Change {
                        lines: remove_lines(
                            &self.deps,
                            self.held_project(server, &call.name).as_ref(),
                        ),
                        subject: call.name.clone(),
                    },
                    || self.deps.remove_project(server, &call.name),
                )
            }
            "port_list" => answered(self.deps.ports(server)),
            "db_list" => {
                let call: DbListParams = args(tool, raw)?;

                answered(self.deps.databases(server, call.engine))
            }
            "db_export" => {
                let call: DbDropParams = args(tool, raw)?;

                self.change_database(tool, machine, &call, "mcpDbCopied", || {
                    self.deps.export_database(server, &call)
                })
            }
            "db_drop" => {
                let call: DbDropParams = args(tool, raw)?;

                self.change_database(tool, machine, &call, "mcpDbLost", || {
                    self.deps.drop_database(server, &call)
                })
            }
            "server_reboot" => self.reboot(machine),
            "forward_open" => self.open_forward(machine, args(tool, raw)?),
            _ => self.close_forwards(machine, args(tool, raw)?),
        })
    }

    fn run(&self, tool: &'static str, raw: &Value) -> ToolResult {
        let schema = tool_schema(tool).unwrap_or_default();

        if let Err(problem) = validate(&schema, raw) {
            return ToolResult::refusal(format!("invalid arguments for {tool}: {problem}"));
        }

        match tool {
            "servers" => return self.servers(),
            "forward_list" => return self.forward_list(),
            _ => {}
        }

        let server = match args::<ServerArg>(tool, raw) {
            Ok(arg) => arg.server,
            Err(refusal) => return refusal,
        };
        let Some(machine) = self
            .deps
            .machines()
            .into_iter()
            .find(|known| known.id == server)
        else {
            return ToolResult::refusal(format!(
                "unknown server: {server}. Call servers for the ids this app manages."
            ));
        };

        self.run_on_machine(tool, &machine, raw)
            .unwrap_or_else(|refusal| refusal)
    }
}

impl<D: McpDeps> McpServer for AppMcp<D> {
    fn name(&self) -> &str {
        APP_MCP_NAME
    }

    fn version(&self) -> &str {
        &self.version
    }

    fn instructions(&self) -> &str {
        APP_MCP_INSTRUCTIONS
    }

    fn tools(&self) -> Vec<ToolInfo> {
        APP_MCP_TOOLS
            .iter()
            .filter_map(|(name, gate)| {
                let (title, description) = tool_texts(name)?;

                Some(ToolInfo {
                    name: (*name).to_owned(),
                    title: title.to_owned(),
                    description: description.to_owned(),
                    input_schema: tool_schema(name)?,
                    hints: Hints {
                        read_only: *gate == Gate::Read,
                        destructive: matches!(
                            *name,
                            "module_uninstall" | "project_remove" | "db_drop" | "server_reboot"
                        ),
                        idempotent: *gate != Gate::Confirmed,
                        open_world: false,
                    },
                })
            })
            .collect()
    }

    fn call(&self, tool: &str, arguments: &Value) -> ToolResult {
        match APP_MCP_TOOLS
            .iter()
            .map(|(name, _)| *name)
            .find(|name| *name == tool)
        {
            Some(known) => self.run(known, arguments),
            None => ToolResult::refusal(format!("unknown tool: {tool}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::changes::tests::{English, project};

    #[derive(Default)]
    struct Fake {
        allow: bool,
        unattended: bool,
        listening: bool,
        unreached: bool,
        reboot_refused: bool,
        secrets: BTreeMap<String, Vec<String>>,
        held: ModuleConfig,
        asked: Mutex<Vec<ApprovalRequest>>,
        ran: Mutex<Vec<String>>,
        forwards: Mutex<Vec<ForwardInfo>>,
        closed: Mutex<Vec<String>>,
    }

    impl Say for Fake {
        fn say(&self, key: &str, values: &[(&str, &str)]) -> String {
            English.say(key, values)
        }
    }

    fn exposure() -> Value {
        json!({
            "arch": ["amd64"], "category": "exposure", "conflicts": [], "id": "exposure.caddy", "mandatory": false,
            "name": "Caddy", "requires": [], "resources": { "disk_mb": 1, "ram_mb": 1 }, "since": "1.0.0", "summary": "s",
            "fields": [
                { "key": "domain", "kind": "text", "label": "Domain", "required": true },
                { "key": "name_suffix", "kind": "text", "label": "Subdomain suffix", "required": false }
            ]
        })
    }

    fn ran(fake: &Fake, what: &str) -> Result<Value, Box<AgentError>> {
        fake.ran
            .lock()
            .map(|mut ran| ran.push(what.to_owned()))
            .ok();
        Ok(json!({ "done": what }))
    }

    fn typed<T: DeserializeOwned>(value: Value) -> Result<T, Box<AgentError>> {
        serde_json::from_value(value)
            .map_err(|error| Box::new(AgentError::new("fake", error.to_string())))
    }

    impl McpDeps for Fake {
        fn machines(&self) -> Vec<Machine> {
            vec![Machine {
                id: "srv_1".into(),
                name: "mclovin".into(),
                entry: "pupitre-mclovin".into(),
            }]
        }

        fn uses(&self, machines: &[Machine]) -> BTreeMap<String, MachineUse> {
            let used = MachineUse {
                cores: 8,
                cpu_percent: Some(23.4),
                ram_used_mb: 6120,
                ram_total_mb: 16384,
                disk_free_gb: 211.,
                disk_total_gb: 320.,
            };

            machines
                .iter()
                .filter(|_| !self.unreached)
                .map(|machine| (machine.id.clone(), used.clone()))
                .collect()
        }

        fn catalog(&self, _: &str) -> Result<CatalogResult, Box<AgentError>> {
            typed(json!({ "modules": [exposure()], "presets": [] }))
        }

        fn projects(&self, _: &str) -> Result<ProjectListResult, Box<AgentError>> {
            Ok(ProjectListResult {
                projects: vec![project()],
            })
        }

        fn detect(&self, _: &str, params: &ProjectDetectParams) -> Result<Value, Box<AgentError>> {
            Ok(serde_json::to_value(params).unwrap_or_default())
        }

        fn secret_fields(
            &self,
            _: &str,
            _: &[String],
        ) -> Result<BTreeMap<String, Vec<String>>, Box<AgentError>> {
            Ok(self.secrets.clone())
        }

        fn configs(&self, _: &str, _: Option<&[String]>) -> ModuleConfig {
            self.held.clone()
        }

        fn check(
            &self,
            _: &str,
            _: &[String],
            config: &ModuleConfig,
        ) -> Result<InstallCheckResult, Box<AgentError>> {
            let problems = if config.contains_key("bad") {
                json!([{ "code": "required", "field": "version", "module": "bad" }])
            } else {
                json!([])
            };

            typed(json!({ "problems": problems, "warnings": [] }))
        }

        fn install(
            &self,
            _: &str,
            _: &[String],
            config: &ModuleConfig,
        ) -> Result<InstallResult, Box<AgentError>> {
            ran(self, &format!("install {}", json!(config)))?;
            typed(json!({ "failed": [], "report_path": "/r", "warned": [] }))
        }

        fn uninstall(&self, _: &str, _: &[String]) -> Result<UninstallResult, Box<AgentError>> {
            ran(self, "uninstall")?;
            typed(json!({ "failed": [] }))
        }

        fn add_project(
            &self,
            _: &str,
            _: &ProjectAddParams,
        ) -> Result<ProjectAddResult, Box<AgentError>> {
            ran(self, "add")?;
            Err(Box::new(AgentError::new("conflict", "the project exists")))
        }

        fn update_project(
            &self,
            _: &str,
            _: &ProjectUpdateParams,
        ) -> Result<ProjectUpdateResult, Box<AgentError>> {
            ran(self, "update")?;
            Err(Box::new(AgentError::new("x", "y")))
        }

        fn remove_project(
            &self,
            _: &str,
            name: &str,
        ) -> Result<ProjectRemoveResult, Box<AgentError>> {
            ran(self, "remove")?;
            Ok(ProjectRemoveResult {
                dir: "shop".into(),
                name: name.into(),
                warnings: None,
            })
        }

        fn ports(&self, _: &str) -> Result<ReservedPorts, Box<AgentError>> {
            Ok(contract::ports::reserved_ports(&[project()], &[]))
        }

        fn databases(&self, _: &str, _: Engine) -> Result<DbListResult, Box<AgentError>> {
            typed(json!({ "databases": [{ "name": "shop", "size_bytes": 1024, "tables": 3 }] }))
        }

        fn figures(&self, _: Engine, database: &Database) -> String {
            format!("{} bytes", database.size_bytes.unwrap_or_default())
        }

        fn export_database(
            &self,
            _: &str,
            params: &DbDropParams,
        ) -> Result<DbDumpResult, Box<AgentError>> {
            ran(self, &format!("export {}", params.name))?;
            typed(json!({ "path": "/dumps/shop.sql", "size_bytes": 512 }))
        }

        fn drop_database(
            &self,
            _: &str,
            params: &DbDropParams,
        ) -> Result<DbDropResult, Box<AgentError>> {
            ran(self, &format!("drop {}", params.name))?;
            typed(json!({ "dropped": params.name }))
        }

        fn reboot(&self, _: &str) -> Result<(), Box<AgentError>> {
            if self.reboot_refused {
                return Err(Box::new(AgentError::new("sudo", "a password is required")));
            }

            ran(self, "reboot").map(|_| ())
        }

        fn forwards(&self) -> Vec<ForwardInfo> {
            self.forwards
                .lock()
                .map(|forwards| forwards.clone())
                .unwrap_or_default()
        }

        fn open_forward(
            &self,
            server: &str,
            port: u16,
            opening: Opening,
            label: &str,
        ) -> Result<ForwardInfo, Box<AgentError>> {
            let forward = ForwardInfo {
                id: "f1".into(),
                server_id: server.into(),
                label: label.into(),
                local_port: if opening.prefer_remote {
                    port
                } else {
                    opening.local_port.unwrap_or(0)
                },
                remote_port: port,
                kept: opening.keep,
                reconnecting: false,
            };

            self.forwards
                .lock()
                .map(|mut forwards| forwards.push(forward.clone()))
                .ok();

            Ok(forward)
        }

        fn close_forward(&self, id: &str) {
            self.closed
                .lock()
                .map(|mut closed| closed.push(id.to_owned()))
                .ok();
        }

        fn listening(&self, _: u16) -> bool {
            self.listening
        }

        fn confirm(&self, request: &ApprovalRequest) -> bool {
            self.asked
                .lock()
                .map(|mut asked| asked.push(request.clone()))
                .ok();
            self.allow
        }

        fn unattended(&self) -> bool {
            self.unattended
        }
    }

    fn server(fake: Fake) -> AppMcp<Fake> {
        AppMcp {
            deps: fake,
            version: "3.0.0".into(),
        }
    }

    fn call(mcp: &AppMcp<Fake>, tool: &str, arguments: Value) -> ToolResult {
        mcp.call(tool, &arguments)
    }

    #[test]
    fn every_tool_is_listed_with_its_schema_and_hints() {
        let tools = server(Fake::default()).tools();
        let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();

        assert_eq!(names, APP_MCP_TOOLS.map(|(name, _)| name));
        assert!(tools[0].hints.read_only);

        let remove = tools
            .iter()
            .find(|tool| tool.name == "project_remove")
            .expect("remove");
        assert!(remove.hints.destructive && !remove.hints.idempotent && !remove.hints.read_only);

        let open = tools
            .iter()
            .find(|tool| tool.name == "forward_open")
            .expect("open");
        assert!(open.hints.idempotent && !open.hints.read_only);
    }

    #[test]
    fn a_change_waits_for_the_owner_and_a_refusal_runs_nothing() {
        let mcp = server(Fake::default());
        let result = call(
            &mcp,
            "project_remove",
            json!({ "server": "srv_1", "name": "shop" }),
        );

        assert_eq!(result, ToolResult::refusal(REFUSED_BY_OWNER));
        assert!(
            mcp.deps
                .ran
                .lock()
                .map(|ran| ran.is_empty())
                .unwrap_or(false)
        );

        let asked = mcp
            .deps
            .asked
            .lock()
            .map(|asked| asked[0].clone())
            .expect("asked");
        assert_eq!(asked.title, "Remove the project shop from mclovin?");
        assert_eq!(
            asked.detail,
            "•  Its processes stop and its addresses go.\n•  The folder /home/dev/projects/shop stays on the server.\n\nAsked by an AI agent on this computer."
        );
    }

    #[test]
    fn an_allowed_change_runs_and_answers_the_agent() {
        let mcp = server(Fake {
            allow: true,
            ..Fake::default()
        });
        let result = call(
            &mcp,
            "project_remove",
            json!({ "server": "srv_1", "name": "shop" }),
        );

        assert!(!result.is_error);
        assert!(result.text.contains("\"name\": \"shop\""));
    }

    #[test]
    fn a_database_is_deleted_only_once_the_owner_read_what_it_holds() {
        let target = json!({ "server": "srv_1", "engine": "mysql", "name": "shop" });
        let refused = server(Fake::default());

        assert_eq!(
            call(&refused, "db_drop", target.clone()),
            ToolResult::refusal(REFUSED_BY_OWNER)
        );
        assert_eq!(refused.deps.ran.lock().map(|ran| ran.len()).unwrap_or(1), 0);

        let asked = refused
            .deps
            .asked
            .lock()
            .map(|asked| asked[0].clone())
            .expect("asked");
        assert_eq!(
            asked.title,
            "Delete the database shop (MySQL) from mclovin?"
        );
        assert_eq!(
            asked.detail,
            "•  It holds 1024 bytes.\n•  All of it is lost, with no way back.\n\nAsked by an AI agent on this computer."
        );

        let allowed = server(Fake {
            allow: true,
            ..Fake::default()
        });
        assert!(
            call(&allowed, "db_drop", target)
                .text
                .contains("\"dropped\": \"shop\"")
        );
    }

    #[test]
    fn an_export_answers_where_the_file_is() {
        let mcp = server(Fake {
            allow: true,
            ..Fake::default()
        });
        let result = call(
            &mcp,
            "db_export",
            json!({ "server": "srv_1", "engine": "postgres", "name": "shop" }),
        );

        assert!(!result.is_error && result.text.contains("/dumps/shop.sql"));
        assert_eq!(
            mcp.deps
                .asked
                .lock()
                .map(|asked| asked[0].title.clone())
                .unwrap_or_default(),
            "Export the database shop (PostgreSQL) on mclovin?"
        );
    }

    #[test]
    fn a_database_that_is_not_there_is_refused_before_the_owner_is_asked() {
        let mcp = server(Fake {
            unattended: true,
            ..Fake::default()
        });
        let result = call(
            &mcp,
            "db_drop",
            json!({ "server": "srv_1", "engine": "mongodb", "name": "gone" }),
        );

        assert_eq!(
            result,
            ToolResult::refusal(
                "MongoDB on mclovin has no database named gone. Call db_list for the ones it has."
            )
        );
        assert_eq!(mcp.deps.ran.lock().map(|ran| ran.len()).unwrap_or(1), 0);
    }

    #[test]
    fn ports_and_databases_are_read_without_asking() {
        let mcp = server(Fake::default());
        let ports: Value =
            serde_json::from_str(&call(&mcp, "port_list", json!({ "server": "srv_1" })).text)
                .unwrap_or_default();
        let databases = call(
            &mcp,
            "db_list",
            json!({ "server": "srv_1", "engine": "mysql" }),
        );

        assert_eq!(ports["ports"][0]["project"], "shop");
        assert!(ports["next_free"]["port"].is_number());
        assert!(databases.text.contains("\"size_bytes\": 1024"));
        assert_eq!(
            mcp.deps.asked.lock().map(|asked| asked.len()).unwrap_or(1),
            0
        );
    }

    #[test]
    fn a_restart_waits_for_the_owner_then_says_the_server_comes_back() {
        let refused = server(Fake::default());
        let arguments = json!({ "server": "srv_1" });

        assert_eq!(
            call(&refused, "server_reboot", arguments.clone()),
            ToolResult::refusal(REFUSED_BY_OWNER)
        );
        assert!(refused.deps.ran.lock().is_ok_and(|ran| ran.is_empty()));
        assert!(refused.deps.asked.lock().is_ok_and(|asked| {
            asked[0].title == "Restart the server mclovin?"
                && asked[0].detail.starts_with("•  Everything that runs on it")
        }));

        let allowed = server(Fake {
            allow: true,
            ..Fake::default()
        });
        let result = call(&allowed, "server_reboot", arguments.clone());

        assert!(!result.is_error);
        assert!(result.text.contains("comes back by itself"));
        assert!(result.text.contains("pupitre-mclovin"));
        assert!(allowed.deps.ran.lock().is_ok_and(|ran| *ran == ["reboot"]));

        let failing = server(Fake {
            allow: true,
            reboot_refused: true,
            ..Fake::default()
        });

        assert_eq!(
            call(&failing, "server_reboot", arguments),
            ToolResult::refusal("sudo: a password is required")
        );
    }

    #[test]
    fn unattended_mode_runs_without_asking() {
        let mcp = server(Fake {
            unattended: true,
            ..Fake::default()
        });

        call(
            &mcp,
            "module_uninstall",
            json!({ "server": "srv_1", "modules": ["db.redis"] }),
        );

        assert!(
            mcp.deps
                .asked
                .lock()
                .map(|asked| asked.is_empty())
                .unwrap_or(false)
        );
        assert_eq!(
            mcp.deps
                .ran
                .lock()
                .map(|ran| ran.clone())
                .unwrap_or_default(),
            ["uninstall"]
        );
    }

    #[test]
    fn an_agent_refusal_reaches_the_model_as_a_refusal() {
        let mcp = server(Fake {
            allow: true,
            ..Fake::default()
        });
        let result = call(
            &mcp,
            "project_add",
            json!({ "server": "srv_1", "project": { "name": "shop", "dir": "shop", "processes": [
                { "id": "web", "cmd": "bun dev", "host": "127.0.0.1", "pkgmgr": "bun", "port": 3000, "routes": [] }
            ] } }),
        );

        assert_eq!(result, ToolResult::refusal("conflict: the project exists"));
    }

    #[test]
    fn secrets_and_refused_configurations_never_reach_the_owner() {
        let mcp = server(Fake {
            allow: true,
            secrets: BTreeMap::from([("db.postgres".to_owned(), vec!["password".to_owned()])]),
            ..Fake::default()
        });

        let secret = call(
            &mcp,
            "module_install",
            json!({ "server": "srv_1", "modules": ["db.postgres"], "config": { "db.postgres": { "password": "x" } } }),
        );
        let bad = call(
            &mcp,
            "module_install",
            json!({ "server": "srv_1", "modules": ["bad"], "config": { "bad": {} } }),
        );

        assert!(
            secret.is_error
                && secret.text.starts_with(
                    "secret fields are never passed through MCP: db.postgres.password."
                )
        );
        assert!(bad.is_error && bad.text.starts_with("the configuration is refused:"));
        assert!(
            mcp.deps
                .asked
                .lock()
                .map(|asked| asked.is_empty())
                .unwrap_or(false)
        );
    }

    #[test]
    fn the_servers_affixes_are_read_in_the_catalogue_and_set_alone() {
        let mcp = server(Fake {
            allow: true,
            held: serde_json::from_value(
                json!({ "exposure.caddy": { "domain": "example.com", "name_suffix": "dev" } }),
            )
            .expect("held"),
            ..Fake::default()
        });
        let catalog: Value =
            serde_json::from_str(&call(&mcp, "catalog", json!({ "server": "srv_1" })).text)
                .unwrap_or_default();

        assert_eq!(catalog["modules"][0]["values"]["name_suffix"], "dev");

        let set = call(
            &mcp,
            "module_install",
            json!({ "server": "srv_1", "modules": ["exposure.caddy"],
                "config": { "exposure.caddy": { "name_suffix": "qa" } } }),
        );
        let lock = |list: &Mutex<Vec<String>>| list.lock().map(|it| it.clone()).unwrap_or_default();

        assert!(!set.is_error);
        assert_eq!(
            lock(&mcp.deps.ran),
            [r#"install {"exposure.caddy":{"domain":"example.com","name_suffix":"qa"}}"#],
            "the domain it holds goes along"
        );

        let asked = mcp
            .deps
            .asked
            .lock()
            .map(|asked| asked[0].clone())
            .expect("asked");

        assert!(asked.detail.contains("Subdomain suffix: qa"));
        assert!(!asked.detail.contains("Domain:"), "only what the call asks");
    }

    #[test]
    fn bad_arguments_and_unknown_servers_are_refused_before_anything() {
        let mcp = server(Fake::default());

        let bad = call(
            &mcp,
            "project_remove",
            json!({ "server": "srv_1", "name": "Shop" }),
        );
        let unknown = call(&mcp, "catalog", json!({ "server": "srv_9" }));
        let tool = call(&mcp, "db_query", json!({}));

        assert!(
            bad.is_error
                && bad
                    .text
                    .starts_with("invalid arguments for project_remove: name: must match")
        );
        assert_eq!(
            unknown,
            ToolResult::refusal(
                "unknown server: srv_9. Call servers for the ids this app manages."
            )
        );
        assert_eq!(tool, ToolResult::refusal("unknown tool: db_query"));
    }

    #[test]
    fn detect_takes_a_repo_or_a_folder_but_not_both() {
        let mcp = server(Fake::default());

        let both = call(
            &mcp,
            "project_detect",
            json!({ "server": "srv_1", "repo": "r", "dir": "d" }),
        );
        let repo = call(
            &mcp,
            "project_detect",
            json!({ "server": "srv_1", "repo": "r", "branch": "main" }),
        );

        assert_eq!(
            both,
            ToolResult::refusal("name either repo (with an optional branch) or dir")
        );
        assert!(repo.text.contains("\"branch\": \"main\""));
    }

    #[test]
    fn a_forward_is_named_after_its_process_and_answers_once_it_listens() {
        let mcp = server(Fake {
            listening: true,
            ..Fake::default()
        });
        let opened = call(
            &mcp,
            "forward_open",
            json!({ "server": "srv_1", "port": 3000 }),
        );

        assert_eq!(
            serde_json::from_str::<Value>(&opened.text).ok(),
            Some(
                json!({ "address": "127.0.0.1:3000", "kept": false, "local_port": 3000, "remote_port": 3000, "server": "srv_1" })
            )
        );

        let listed: Value =
            serde_json::from_str(&call(&mcp, "forward_list", json!({})).text).unwrap_or_default();
        assert_eq!(listed[0]["label"], "shop/web");
        assert_eq!(listed[0]["server_name"], "mclovin");

        let closed = call(
            &mcp,
            "forward_close",
            json!({ "server": "srv_1", "port": 3000 }),
        );
        assert_eq!(closed.text, "1 forward(s) to port 3000 on mclovin closed.");
    }

    #[test]
    fn a_forward_that_never_listens_is_closed_unless_kept() {
        let mcp = server(Fake::default());
        let refused = call(
            &mcp,
            "forward_open",
            json!({ "server": "srv_1", "port": 5432 }),
        );

        assert!(
            refused.is_error
                && refused
                    .text
                    .contains("Call status on the pupitre-mclovin MCP server")
        );
        assert_eq!(
            mcp.deps
                .closed
                .lock()
                .map(|closed| closed.clone())
                .unwrap_or_default(),
            ["f1"]
        );

        let kept = server(Fake::default());
        call(
            &kept,
            "forward_open",
            json!({ "server": "srv_1", "port": 5432, "keep": true }),
        );
        assert!(
            kept.deps
                .closed
                .lock()
                .map(|closed| closed.is_empty())
                .unwrap_or(false)
        );
    }

    #[test]
    fn servers_lists_each_machine_with_its_entry_and_what_it_uses() {
        let listed = |fake: Fake| -> Value {
            serde_json::from_str(&call(&server(fake), "servers", json!({})).text)
                .unwrap_or_default()
        };

        assert_eq!(
            listed(Fake::default()),
            json!([{
                "id": "srv_1", "name": "mclovin", "entry": "pupitre-mclovin",
                "usage": {
                    "cores": 8, "cpu_percent": 23.4, "ram_used_mb": 6120, "ram_total_mb": 16384,
                    "disk_free_gb": 211.0, "disk_total_gb": 320.0,
                },
            }])
        );
        assert_eq!(
            listed(Fake {
                unreached: true,
                ..Fake::default()
            }),
            json!([{ "id": "srv_1", "name": "mclovin", "entry": "pupitre-mclovin" }]),
            "a machine that does not answer is still listed"
        );
    }

    #[test]
    fn secret_fields_come_from_the_catalogue_kinds() {
        let manifest: Manifest = serde_json::from_value(json!({
            "arch": ["amd64"], "category": "core", "conflicts": [], "id": "db.postgres", "mandatory": false,
            "name": "PostgreSQL", "requires": [], "resources": { "disk_mb": 1, "ram_mb": 1 }, "since": "1.0.0",
            "summary": "s",
            "fields": [
                { "key": "password", "kind": "secret", "label": "Password", "required": true },
                { "key": "name", "kind": "text", "label": "Database", "required": true }
            ]
        }))
        .expect("manifest");

        assert_eq!(
            secret_fields_of(
                std::slice::from_ref(&manifest),
                &["db.postgres".into(), "other".into()]
            ),
            BTreeMap::from([("db.postgres".to_owned(), vec!["password".to_owned()])])
        );
        assert_eq!(
            module_lines(
                &English,
                &["db.postgres".into()],
                &serde_json::from_value(json!({ "db.postgres": { "name": "shop" } }))
                    .expect("config"),
                &[manifest],
            )
            .iter()
            .map(|line| line.text.clone())
            .collect::<Vec<_>>(),
            ["PostgreSQL (db.postgres)", "Database: shop"]
        );
    }
}
