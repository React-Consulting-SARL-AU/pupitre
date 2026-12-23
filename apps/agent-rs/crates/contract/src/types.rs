use std::collections::BTreeMap;

use gocompat::json::{Value, is_zero};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::FieldProblem;

// Go encodes a nil slice or map as null and an empty one as []/{}: an `Option` keeps that difference where Go can produce both.

/// The Go type has a MarshalJSON method: it escapes HTML for itself, even inside an unescaped protocol line.
macro_rules! go_marshaler {
    ($($kind:ident),*) => {
        $(impl Serialize for $kind {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                gocompat::json::marshaler(serializer, |encoder| $kind::serialize(self, encoder))
            }
        }

        impl<'de> Deserialize<'de> for $kind {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                $kind::deserialize(deserializer)
            }
        })*
    };
}

go_marshaler!(Manifest, Catalog, ModuleConfig, InstallCheck, Report);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", default)]
pub struct Manifest {
    pub id: String,
    pub category: String,
    pub name: String,
    pub summary: String,
    pub requires: Vec<String>,
    pub conflicts: Vec<String>,
    pub resources: Resources,
    pub arch: Vec<String>,
    pub fields: Vec<Field>,
    /// Only a module with a connection may carry a managed field.
    #[serde(skip_serializing_if = "is_zero")]
    pub connection: String,
    /// False for a language or a CLI: nothing on the machine to watch.
    pub runs: bool,
    pub mandatory: bool,
    pub since: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Resources {
    pub ram_mb: i64,
    pub disk_mb: i64,
}

pub const CATEGORIES: [&str; 7] = ["core", "runtime", "database", "ai", "editor", "exposure", "tool"];

pub const ARCHITECTURES: [&str; 2] = ["amd64", "arm64"];

pub const CONNECTION_CLOUDFLARE: &str = "cloudflare";
pub const CONNECTION_WRANGLER: &str = "wrangler";
pub const CONNECTION_GITHUB: &str = "github";
pub const CONNECTION_ONE_PASSWORD: &str = "1password";
pub const CONNECTION_INFISICAL: &str = "infisical";
pub const CONNECTION_NEON: &str = "neon";
pub const CONNECTION_VERCEL: &str = "vercel";
pub const CONNECTION_SUPABASE: &str = "supabase";
pub const CONNECTION_STRIPE: &str = "stripe";
pub const CONNECTION_BACKUP: &str = "backup";

pub const CONNECTIONS: [&str; 10] = [
    CONNECTION_CLOUDFLARE,
    CONNECTION_WRANGLER,
    CONNECTION_GITHUB,
    CONNECTION_ONE_PASSWORD,
    CONNECTION_INFISICAL,
    CONNECTION_NEON,
    CONNECTION_VERCEL,
    CONNECTION_SUPABASE,
    CONNECTION_STRIPE,
    CONNECTION_BACKUP,
];

pub const PATTERN_VERSION_OR_LATEST: &str = r"^(latest|[0-9]+\.[0-9]+(\.[0-9]+)?)$";
pub const PATTERN_EXTENSION_ID: &str = r"^[A-Za-z0-9][A-Za-z0-9._-]*\.[A-Za-z0-9][A-Za-z0-9._-]*$";

pub const FORMAT_PORT: &str = "port";
pub const FORMAT_HOSTNAME: &str = "hostname";
pub const FORMAT_DOMAIN: &str = "domain";
pub const FORMAT_EMAIL: &str = "email";
pub const FORMAT_IDENTIFIER: &str = "identifier";
pub const FORMAT_PATH: &str = "path";
pub const FORMAT_TIMEZONE: &str = "timezone";
pub const FORMAT_SIZE: &str = "size";
pub const FORMAT_URL: &str = "url";

pub const FIELD_TEXT: &str = "text";
pub const FIELD_NUMBER: &str = "number";
pub const FIELD_SELECT: &str = "select";
pub const FIELD_SECRET: &str = "secret";
pub const FIELD_VERSION: &str = "version";
pub const FIELD_VERSIONS: &str = "versions";
pub const FIELD_BOOLEAN: &str = "boolean";
pub const FIELD_LIST: &str = "list";

pub const ITEMS_TEXT: &str = "text";
pub const ITEMS_SECRET: &str = "secret";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Hint {
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    pub key: String,
    pub kind: String,
    pub label: String,
    pub help: String,
    pub hint_text: String,
    pub hint_url: String,
    pub format: String,
    pub pattern: String,
    pub min_length: i64,
    pub max_length: i64,
    pub required: bool,
    pub default: Option<Value>,
    pub options: Option<Vec<String>>,
    pub generate: bool,
    pub items: String,
    pub min: i64,
    pub max: i64,
    pub managed: bool,
}

/// The schema's oneOf sets additionalProperties:false per kind, so each kind serialises only its own keys, sorted as a Go map.
impl Serialize for Field {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut object: BTreeMap<&str, Value> = BTreeMap::new();
        object.insert("key", Value::from(self.key.clone()));
        object.insert("kind", Value::from(self.kind.clone()));
        object.insert("label", Value::from(self.label.clone()));

        if !self.help.is_empty() {
            object.insert("help", Value::from(self.help.clone()));
        }

        if !self.hint_text.is_empty() {
            let mut hint = serde_json::Map::new();
            hint.insert("text".into(), Value::from(self.hint_text.clone()));
            if !self.hint_url.is_empty() {
                hint.insert("url".into(), Value::from(self.hint_url.clone()));
            }

            object.insert("hint", Value::Object(hint));
        }

        if !self.format.is_empty() {
            object.insert("format", Value::from(self.format.clone()));
        }

        if !self.pattern.is_empty() {
            object.insert("pattern", Value::from(self.pattern.clone()));
        }

        if self.min_length > 0 {
            object.insert("min_length", Value::from(self.min_length));
        }

        if self.max_length > 0 {
            object.insert("max_length", Value::from(self.max_length));
        }

        if self.managed {
            object.insert("managed", Value::Bool(true));
        }

        let default = || self.default.clone().unwrap_or(Value::Null);

        match self.kind.as_str() {
            FIELD_SECRET => {
                object.insert("required", Value::Bool(self.required));
                if self.generate {
                    object.insert("generate", Value::Bool(true));
                }
            }
            FIELD_VERSION | FIELD_VERSIONS => {
                object.insert("options", Value::from(self.options.clone().unwrap_or_default()));
                object.insert("default", default());
            }
            FIELD_LIST => {
                object.insert("required", Value::Bool(self.required));
                object.insert("items", Value::from(self.items.clone()));

                if self.min > 0 {
                    object.insert("min", Value::from(self.min));
                }

                if self.max > 0 {
                    object.insert("max", Value::from(self.max));
                }
            }
            _ => {
                object.insert("required", Value::Bool(self.required));

                if self.default.as_ref().is_some_and(|value| !value.is_null()) {
                    object.insert("default", default());
                }

                if let Some(options) = &self.options {
                    object.insert("options", Value::from(options.clone()));
                }

                if self.min != 0 {
                    object.insert("min", Value::from(self.min));
                }

                if self.max != 0 {
                    object.insert("max", Value::from(self.max));
                }
            }
        }

        gocompat::json::marshaler(serializer, |encoder| {
            let mut map = encoder.serialize_map(Some(object.len()))?;
            for (key, value) in &object {
                map.serialize_entry(key, value)?;
            }

            map.end()
        })
    }
}

impl<'de> Deserialize<'de> for Field {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(default)]
        #[derive(Default)]
        struct Wire {
            key: String,
            kind: String,
            label: String,
            help: String,
            hint: Option<Hint>,
            format: String,
            pattern: String,
            min_length: i64,
            max_length: i64,
            required: bool,
            #[serde(deserialize_with = "nullable")]
            default: Option<Value>,
            options: Option<Vec<String>>,
            generate: bool,
            items: String,
            min: i64,
            max: i64,
            managed: bool,
        }

        let wire = Wire::deserialize(deserializer)?;
        let hint = wire.hint.unwrap_or_default();

        Ok(Field {
            key: wire.key,
            kind: wire.kind,
            label: wire.label,
            help: wire.help,
            hint_text: hint.text,
            hint_url: hint.url,
            format: wire.format,
            pattern: wire.pattern,
            min_length: wire.min_length,
            max_length: wire.max_length,
            required: wire.required,
            default: wire.default,
            options: wire.options,
            generate: wire.generate,
            items: wire.items,
            min: wire.min,
            max: wire.max,
            managed: wire.managed,
        })
    }
}

// Go's `any` reads a JSON null as nil: absent and null are the same default.
fn nullable<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Ok(Some(Value::deserialize(deserializer)?).filter(|value| !value.is_null()))
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub modules: Option<Vec<String>>,
    #[serde(skip_serializing_if = "is_zero")]
    pub choose_one: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", default)]
pub struct Catalog {
    pub modules: Vec<Manifest>,
    pub presets: Vec<Preset>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    #[default]
    Start,
    Ok,
    Skip,
    Fail,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StepEvent {
    pub module: String,
    pub step: String,
    pub status: StepStatus,
    pub ms: i64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub replay: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub message: String,
}

/// Secrets holds names only, never a value.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", default)]
pub struct ModuleConfig {
    pub id: String,
    pub values: BTreeMap<String, Value>,
    pub secrets: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", default)]
pub struct InstallCheck {
    pub problems: Vec<FieldProblem>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InstallResult {
    pub failed: Option<Vec<String>>,
    pub warned: Option<Vec<String>>,
    pub report_path: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UninstallResult {
    pub failed: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModuleStatus {
    #[default]
    Ok,
    Skip,
    Warn,
    Fail,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReportStep {
    pub step: String,
    pub status: StepStatus,
    pub ms: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub replay: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub message: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModuleReport {
    pub id: String,
    pub status: ModuleStatus,
    pub steps: Vec<ReportStep>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", default)]
pub struct Report {
    pub started_at: String,
    pub finished_at: String,
    pub agent_version: String,
    pub modules: Vec<ModuleReport>,
    pub failed: Vec<String>,
    pub warned: Vec<String>,
    pub report_path: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceState {
    Running,
    Stopped,
    Failed,
    #[default]
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoginState {
    SignedIn,
    SignedOut,
    #[default]
    Unknown,
}

/// Asked of the module's own CLI, on service.status alone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Login {
    pub state: LoginState,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub account: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fix: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServiceStatus {
    pub id: String,
    pub name: String,
    pub state: ServiceState,
    /// False for a module the client chose to configure later: installed, not yet through its own settings.
    pub configured: bool,
    /// Runs and connection copy the manifest so a status screen never has to read the catalogue.
    pub runs: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub connection: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub version: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub versions: Vec<String>,
    #[serde(skip_serializing_if = "is_zero")]
    pub port: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub unit: String,
    /// Set only when the client's side must be pointed at the module's folder, such as the backend JetBrains Gateway opens.
    #[serde(skip_serializing_if = "is_zero")]
    pub path: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub credentials: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub login: Option<Login>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessState {
    Online,
    Starting,
    Failed,
    #[default]
    Stopped,
    Down,
    External,
    Service,
}

pub const PROCESS_STATES: [ProcessState; 7] = [
    ProcessState::Online,
    ProcessState::Starting,
    ProcessState::Failed,
    ProcessState::Stopped,
    ProcessState::Down,
    ProcessState::External,
    ProcessState::Service,
];

/// Derived from the processes; partial is the one state no single process has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectState {
    Online,
    Starting,
    Failed,
    #[default]
    Stopped,
    Down,
    External,
    Service,
    Partial,
}

pub const PROJECT_STATES: [ProjectState; 8] = [
    ProjectState::Online,
    ProjectState::Starting,
    ProjectState::Failed,
    ProjectState::Stopped,
    ProjectState::Down,
    ProjectState::External,
    ProjectState::Service,
    ProjectState::Partial,
];

pub const PACKAGE_MANAGERS: [&str; 7] = ["bun", "pnpm", "npm", "gradle", "uv", "service", "none"];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Route {
    pub label: String,
    pub port: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub hostname: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectProcess {
    pub id: String,
    pub dir: String,
    pub path: String,
    pub pkgmgr: String,
    pub host: String,
    pub port: i64,
    pub routes: Option<Vec<Route>>,
    pub cmd: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub install: String,
    pub state: ProcessState,
    #[serde(skip_serializing_if = "is_zero")]
    pub url: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub pid: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub ram_mb: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub uptime_s: i64,
    /// Running with PUPITRE_* values the registry no longer gives: a restart brings the new ones.
    #[serde(skip_serializing_if = "is_zero")]
    pub env_changed: bool,
    /// None follows the project.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protected: Option<bool>,
    pub port_span: i64,
    /// Another project's window listening on this main port right now.
    #[serde(skip_serializing_if = "is_zero")]
    pub held_by: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub name: String,
    pub dir: String,
    pub path: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub repo: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub branch: String,
    pub processes: Option<Vec<ProjectProcess>>,
    pub state: ProjectState,
    #[serde(skip_serializing_if = "is_zero")]
    pub url: String,
    pub boot: bool,
    pub runtimes: Option<BTreeMap<String, String>>,
    pub protected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub naming: Option<ProjectNaming>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectNaming {
    pub prefix: String,
    pub suffix: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DetectedRoute {
    pub label: String,
    pub port: i64,
}

/// One per folder: the root, or a first-level folder carrying its own manifest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DetectedProcess {
    pub id: String,
    pub dir: String,
    pub pkgmgr: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub install: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub cmd: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub port_hint: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub host_hint: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub routes: Vec<DetectedRoute>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectDetect {
    pub processes: Option<Vec<DetectedProcess>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectStateEntry {
    pub name: String,
    pub state: ProjectState,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectActionResult {
    pub state: ProjectState,
    #[serde(skip_serializing_if = "is_zero")]
    pub projects: Vec<ProjectStateEntry>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProcessInstall {
    pub process: String,
    pub command: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectInstall {
    pub done: bool,
    pub installed: Option<Vec<ProcessInstall>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Machine {
    pub hostname: String,
    pub os: String,
    pub version: String,
    pub arch: String,
    pub cores: i64,
    pub uptime_s: i64,
    pub load: [f64; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_percent: Option<f64>,
    pub ram_total_mb: i64,
    pub ram_used_mb: i64,
    pub swap_mb: i64,
    pub disk_total_gb: f64,
    pub disk_free_gb: f64,
    pub agent_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sudo: Option<SudoState>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SudoState {
    Password,
    NopasswdAll,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub pid: i64,
    pub seconds: i64,
    pub ram_mb: i64,
    pub kind: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub project: String,
    pub command: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub machine: Machine,
    pub services: Option<Vec<ServiceStatus>>,
    pub projects: Option<Vec<Project>>,
    pub sessions: Option<Vec<Session>>,
    pub license: crate::License,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    pub services: Option<Vec<ServiceStatus>>,
    pub projects: Option<Vec<Project>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Process {
    pub pid: i64,
    pub cpu: f64,
    pub ram_mb: i64,
    pub command: String,
    pub project: String,
}

pub const FILE_KIND_FILE: &str = "file";
pub const FILE_KIND_DIR: &str = "dir";
pub const FILE_KIND_LINK: &str = "link";
pub const FILE_KIND_SPECIAL: &str = "special";

/// Mode is an octal string, `0644`: a number would read as decimal on both sides of the channel.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileEntry {
    pub name: String,
    pub kind: String,
    pub size_bytes: i64,
    pub modified_at: String,
    pub mode: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileList {
    pub path: String,
    pub entries: Option<Vec<FileEntry>>,
    pub truncated: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileStat {
    pub path: String,
    pub kind: String,
    pub size_bytes: i64,
    pub modified_at: String,
    pub mode: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub media_type: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub sha256: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileRead {
    pub path: String,
    pub media_type: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub chunks: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileWritten {
    pub path: String,
    pub size_bytes: i64,
    pub sha256: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FilePath {
    pub path: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileRemoved {
    pub path: String,
    pub removed: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectBranches {
    pub repo: bool,
    pub root: String,
    pub current: String,
    pub dirty: bool,
    pub local: Option<Vec<String>>,
    pub remote: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectCheckout {
    pub branch: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectAttach {
    pub session: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectDebug {
    pub state: ProcessState,
    pub port: i64,
    pub debug_port: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectGitStatus {
    pub repo: bool,
    pub root: String,
    pub current: String,
    pub upstream: String,
    pub behind: i64,
    pub ahead: i64,
    pub dirty: bool,
    pub changed: i64,
    pub last: i64,
    pub subject: String,
    pub problem: String,
}

pub const REMEDY_PORT_TAKEN: &str = "port_taken";
pub const REMEDY_INVALID_FIELDS: &str = "invalid_fields";

/// The fix as a value, so the app never parses a number out of a sentence.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Remedy {
    pub code: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub port_free: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub problems: Vec<FieldProblem>,
}

impl Remedy {
    pub fn port_taken(free: i64) -> Remedy {
        Remedy { code: REMEDY_PORT_TAKEN.into(), port_free: free, problems: Vec::new() }
    }

    pub fn invalid_fields(problems: Vec<FieldProblem>) -> Remedy {
        Remedy { code: REMEDY_INVALID_FIELDS.into(), port_free: 0, problems }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileStage {
    #[default]
    Staged,
    Unstaged,
    Untracked,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileChange {
    pub path: String,
    pub code: String,
    pub stage: FileStage,
    pub added: i64,
    pub removed: i64,
    pub binary: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub from: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectWorkingTree {
    pub repo: bool,
    pub root: String,
    pub branch: String,
    pub upstream: String,
    pub ahead: i64,
    pub behind: i64,
    pub files: Option<Vec<FileChange>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectDiff {
    pub path: String,
    pub patch: String,
    pub binary: bool,
    pub problem: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectPull {
    pub pulled: bool,
    pub state: ProjectState,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectSync {
    pub pulled: bool,
    pub installed: bool,
    pub state: ProjectState,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubCommand {
    pub name: String,
    pub help: String,
    pub args: Option<Vec<Vec<String>>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Completions {
    pub command: String,
    pub sub: Option<Vec<SubCommand>>,
    pub projects: Option<Vec<String>>,
    pub root: String,
    pub path: String,
    pub paths: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DoctorCheck {
    pub name: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub message: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub fix: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Diag {
    pub generated_at: String,
    pub report: String,
}

/// failed: a migration refused and the configuration was put back; ahead: written by a newer agent than this one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigState {
    #[default]
    Current,
    Pending,
    Failed,
    Ahead,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConfigRevision {
    pub revision: i64,
    pub expected: i64,
    pub state: ConfigState,
}

impl ConfigRevision {
    pub fn current(&self) -> bool {
        self.state == ConfigState::Current
    }
}

#[cfg(test)]
mod tests;
