use contract::naming::WebNames;
use contract::schema::{
    ProjectAddParamsProcessesItem, ProjectDetectResult, ProjectDetectResultProcessesItem,
    ProjectUpdateParams, ProjectUpdateParamsPatch, ProjectUpdateParamsPatchProcessesItem,
};
use contract::{Pkgmgr, Process, Project};

use crate::views::project::ports::{
    FIRST_PORT, Held, LAST_PORT, PortRow, RowProblem, first_row, follow_name, free_port, free_span,
    next_key, route_patches, route_requests, row_problem, rows_from_detection, rows_from_process,
    rows_ready, span_ports, start_command, subdomain_from_name, valid_label,
};
use crate::views::project::web_names::address;

const HOST: &str = "127.0.0.1";
const ROOT_DIR: &str = ".";
const USUAL_IDS: [&str; 5] = ["app", "api", "web", "worker", "docs"];

pub const PORT_SPAN_MAX: i64 = contract::schema::PORT_SPAN_MAX as i64;
const PORT_SPAN_DEFAULT: i64 = contract::schema::PORT_SPAN_DEFAULT as i64;

/// The ports a new process reserves: the contract's default, or one for an agent that predates spans.
pub fn new_span(spans: bool) -> i64 {
    if spans { PORT_SPAN_DEFAULT } else { 1 }
}

pub const PACKAGE_MANAGERS: [Pkgmgr; 7] = [
    Pkgmgr::Bun,
    Pkgmgr::Pnpm,
    Pkgmgr::Npm,
    Pkgmgr::Gradle,
    Pkgmgr::Uv,
    Pkgmgr::Service,
    Pkgmgr::None,
];

/// `Project` follows the project's protection; the others hold whatever the project says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Project,
    Protected,
    Public,
}

impl Access {
    pub const ALL: [Self; 3] = [Self::Project, Self::Protected, Self::Public];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Protected => "protected",
            Self::Public => "public",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|access| access.as_str() == value)
    }

    fn of(declared: Option<bool>) -> Self {
        match declared {
            None => Self::Project,
            Some(true) => Self::Protected,
            Some(false) => Self::Public,
        }
    }

    fn protection(self) -> Option<bool> {
        match self {
            Self::Project => None,
            Self::Protected => Some(true),
            Self::Public => Some(false),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessDraft {
    pub key: u64,
    pub id: String,
    /// Relative to the project's folder; empty means the root.
    pub dir: String,
    pub pkgmgr: Pkgmgr,
    /// Empty hands the install to the package manager.
    pub install: String,
    pub cmd: String,
    /// The loopback, or the `.localhost` name a start script freezes.
    pub host: String,
    pub rows: Vec<PortRow>,
    /// How many ports from the main one the process hands out itself.
    pub span: i64,
    /// Set once the reader typed `cmd`: it stops following the port.
    pub own_cmd: bool,
    /// The agent's command and the port it was written for, rewritten when the port moves.
    pub proposed_cmd: Option<String>,
    pub proposed_port: Option<i64>,
    pub access: Access,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessProblem {
    Id,
    IdTaken,
    Dir,
    Cmd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanProblem {
    Span,
    SpanTaken,
}

fn draft_of(id: &str, rows: Vec<PortRow>) -> ProcessDraft {
    ProcessDraft {
        key: next_key(),
        id: id.to_owned(),
        dir: String::new(),
        pkgmgr: Pkgmgr::Bun,
        install: String::new(),
        cmd: String::new(),
        host: HOST.to_owned(),
        rows,
        span: 1,
        own_cmd: false,
        proposed_cmd: None,
        proposed_port: None,
        access: Access::Project,
    }
}

pub fn first_process(port: i64, publish: bool) -> ProcessDraft {
    draft_of(USUAL_IDS[0], vec![first_row(port, publish)])
}

pub fn main_port(draft: &ProcessDraft) -> i64 {
    draft.rows.first().map_or(FIRST_PORT, |row| row.port)
}

/// The agent's command with its port swapped for the one the form now holds, as a whole number only.
fn proposed_command(draft: &ProcessDraft, port: i64) -> Option<String> {
    let cmd = draft.proposed_cmd.as_ref()?;
    let Some(written) = draft.proposed_port.filter(|written| *written != port) else {
        return Some(cmd.clone());
    };
    let needle = written.to_string();
    let bytes = cmd.as_bytes();
    let word = |at: usize| {
        bytes
            .get(at)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
    };

    cmd.match_indices(&needle)
        .find(|(at, _)| !(*at > 0 && word(at - 1)) && !word(at + needle.len()))
        .map(|(at, _)| format!("{}{port}{}", &cmd[..at], &cmd[at + needle.len()..]))
        .or_else(|| Some(cmd.clone()))
}

pub fn command_of(draft: &ProcessDraft) -> String {
    if draft.own_cmd {
        return draft.cmd.clone();
    }

    let port = main_port(draft);

    proposed_command(draft, port).unwrap_or_else(|| start_command(draft.pkgmgr, port))
}

/// Its span, then the lines that point outside it.
fn ports_held_by(draft: &ProcessDraft) -> Vec<i64> {
    let mut ports = span_ports(main_port(draft), draft.span);
    let outside: Vec<i64> = draft
        .rows
        .iter()
        .map(|row| row.port)
        .filter(|port| !ports.contains(port))
        .collect();

    ports.extend(outside);
    ports
}

/// The names it publishes, whole: a subdomain alone says nothing while the domain is unknown.
fn addresses(draft: &ProcessDraft, names: &WebNames) -> Vec<String> {
    draft
        .rows
        .iter()
        .filter(|row| row.publish && (row.whole || !names.domain.is_empty()))
        .filter(|row| !row.web.trim().is_empty())
        .filter_map(|row| address(names, row))
        .collect()
}

pub fn held_around(processes: &[ProcessDraft], index: Option<usize>, held: &Held) -> Held {
    let mut around = held.clone();

    for (at, other) in processes.iter().enumerate() {
        if Some(at) == index {
            continue;
        }

        around.ports.extend(ports_held_by(other));
        around.hostnames.extend(addresses(other, &held.names));
    }

    around
}

pub fn span_range(draft: &ProcessDraft) -> String {
    let first = main_port(draft);

    if draft.span > 1 {
        format!("{first} – {}", first + draft.span - 1)
    } else {
        first.to_string()
    }
}

/// The main port is the lines' to judge; the span answers for the ports after it.
pub fn span_problem(processes: &[ProcessDraft], index: usize, held: &Held) -> Option<SpanProblem> {
    let current = processes.get(index)?;
    let first = main_port(current);

    if !(1..=PORT_SPAN_MAX).contains(&current.span) || first + current.span - 1 > LAST_PORT {
        return Some(SpanProblem::Span);
    }

    let around = held_around(processes, Some(index), held).ports;

    span_ports(first, current.span)
        .iter()
        .skip(1)
        .any(|port| around.contains(port))
        .then_some(SpanProblem::SpanTaken)
}

pub fn added_process(
    processes: &[ProcessDraft],
    held: &Held,
    publish: bool,
    span: i64,
) -> ProcessDraft {
    let id = USUAL_IDS
        .iter()
        .find(|usual| !processes.iter().any(|current| current.id == **usual))
        .map_or_else(
            || format!("process-{}", processes.len() + 1),
            |usual| (*usual).to_owned(),
        );
    let taken = held_around(processes, None, held).ports;
    let from = taken
        .iter()
        .copied()
        .max()
        .unwrap_or(FIRST_PORT - 1)
        .max(FIRST_PORT - 1)
        + 1;

    ProcessDraft {
        span,
        ..draft_of(&id, vec![first_row(free_span(&taken, from, span), publish)])
    }
}

fn from_detected(detected: &ProjectDetectResultProcessesItem, publish: bool) -> ProcessDraft {
    let rows = match detected.routes.as_deref() {
        Some(routes) if !routes.is_empty() => rows_from_detection(routes, publish),
        _ => vec![first_row(
            detected.port_hint.map_or(FIRST_PORT, i64::from),
            publish,
        )],
    };

    ProcessDraft {
        dir: if detected.dir == ROOT_DIR {
            String::new()
        } else {
            detected.dir.clone()
        },
        host: detected
            .host_hint
            .clone()
            .unwrap_or_else(|| HOST.to_owned()),
        pkgmgr: detected.pkgmgr,
        proposed_cmd: detected.cmd.clone(),
        proposed_port: detected.port_hint.map(i64::from),
        ..draft_of(&detected.id, rows)
    }
}

/// Each process moved onto a block where its whole span is free, its routes inside the span moving with it.
pub fn on_free_ports(processes: &[ProcessDraft], held: &Held, span: i64) -> Vec<ProcessDraft> {
    let mut claimed = held.ports.clone();

    processes
        .iter()
        .map(|current| {
            let wanted = main_port(current);
            let span = if span > 1 {
                span.max(current.span).max(reach(current, wanted))
            } else {
                current.span
            };
            let main = free_span(&claimed, wanted, span);

            claimed.extend(span_ports(main, span));

            let rows = current
                .rows
                .iter()
                .map(|row| {
                    let port = if (wanted..wanted + span).contains(&row.port) {
                        main + row.port - wanted
                    } else {
                        let port = free_port(&claimed, row.port);

                        claimed.push(port);
                        port
                    };

                    PortRow {
                        port,
                        ..row.clone()
                    }
                })
                .collect();

            ProcessDraft {
                rows,
                span,
                ..current.clone()
            }
        })
        .collect()
}

/// How many ports from the main one the process's own routes reach, when they fit in a span.
fn reach(draft: &ProcessDraft, main: i64) -> i64 {
    draft
        .rows
        .iter()
        .map(|row| row.port - main + 1)
        .filter(|reach| (1..=PORT_SPAN_MAX).contains(reach))
        .max()
        .unwrap_or(1)
}

pub fn processes_from_detection(
    result: &ProjectDetectResult,
    publish: bool,
    held: &Held,
    span: i64,
) -> Vec<ProcessDraft> {
    let drafts: Vec<ProcessDraft> = result
        .processes
        .iter()
        .map(|detected| from_detected(detected, publish))
        .collect();

    on_free_ports(&drafts, held, span)
}

pub fn processes_from_project(processes: &[Process]) -> Vec<ProcessDraft> {
    processes
        .iter()
        .map(|declared| ProcessDraft {
            access: Access::of(declared.protected),
            cmd: declared.cmd.clone(),
            dir: if declared.dir == ROOT_DIR {
                String::new()
            } else {
                declared.dir.clone()
            },
            host: declared.host.clone(),
            install: declared.install.clone().unwrap_or_default(),
            own_cmd: true,
            pkgmgr: declared.pkgmgr,
            span: i64::from(declared.port_span.unwrap_or(1)),
            ..draft_of(&declared.id, rows_from_process(declared))
        })
        .collect()
}

pub fn follow_processes(
    processes: &[ProcessDraft],
    name: &str,
    exposure: bool,
    held: &Held,
) -> Vec<ProcessDraft> {
    let name = &held.names.naming.bare(&subdomain_from_name(name));
    let mut claimed = held.names.taken(&held.hostnames);

    claimed.extend(
        held.names.taken(
            &processes
                .iter()
                .flat_map(|process| &process.rows)
                .filter(|row| row.own_web && row.publish && !row.web.trim().is_empty())
                .filter_map(|row| address(&held.names, row))
                .collect::<Vec<_>>(),
        ),
    );

    processes
        .iter()
        .enumerate()
        .map(|(index, current)| {
            let rows = follow_name(&current.rows, name, exposure, &claimed, index == 0);

            claimed.extend(
                rows.iter()
                    .filter(|row| row.publish && !row.web.is_empty())
                    .map(|row| row.web.clone()),
            );

            let followed = ProcessDraft {
                rows,
                ..current.clone()
            };

            ProcessDraft {
                cmd: command_of(&followed),
                ..followed
            }
        })
        .collect()
}

pub fn valid_dir(dir: &str) -> bool {
    !dir.starts_with('/') && !dir.split('/').any(|part| part == "..")
}

pub fn process_problem(processes: &[ProcessDraft], index: usize) -> Option<ProcessProblem> {
    let current = processes.get(index)?;

    if !valid_label(&current.id) {
        return Some(ProcessProblem::Id);
    }

    if processes
        .iter()
        .enumerate()
        .any(|(at, other)| at != index && other.id == current.id)
    {
        return Some(ProcessProblem::IdTaken);
    }

    if !valid_dir(current.dir.trim()) {
        return Some(ProcessProblem::Dir);
    }

    current.cmd.trim().is_empty().then_some(ProcessProblem::Cmd)
}

pub fn row_problems(
    processes: &[ProcessDraft],
    index: usize,
    held: &Held,
    exposure: bool,
) -> Vec<Option<RowProblem>> {
    let Some(current) = processes.get(index) else {
        return Vec::new();
    };
    let around = held_around(processes, Some(index), held);

    (0..current.rows.len())
        .map(|at| row_problem(&current.rows, at, &around, exposure))
        .collect()
}

pub fn processes_ready(processes: &[ProcessDraft], held: &Held, exposure: bool) -> bool {
    processes.iter().enumerate().all(|(index, current)| {
        process_problem(processes, index).is_none()
            && span_problem(processes, index, held).is_none()
            && rows_ready(
                &current.rows,
                &held_around(processes, Some(index), held),
                exposure,
            )
    })
}

fn dir_of(draft: &ProcessDraft) -> String {
    let dir = draft.dir.trim();

    if dir.is_empty() {
        ROOT_DIR.to_owned()
    } else {
        dir.to_owned()
    }
}

/// Left out at one: an agent that predates spans refuses a key it does not know.
fn span_of(draft: &ProcessDraft) -> Option<u16> {
    (draft.span > 1).then(|| u16::try_from(draft.span).unwrap_or(1))
}

fn main_port_u16(draft: &ProcessDraft) -> u16 {
    u16::try_from(main_port(draft)).unwrap_or_default()
}

pub fn process_requests(
    processes: &[ProcessDraft],
    exposure: bool,
) -> Vec<ProjectAddParamsProcessesItem> {
    processes
        .iter()
        .map(|current| {
            let install = current.install.trim();

            ProjectAddParamsProcessesItem {
                cmd: current.cmd.trim().to_owned(),
                dir: Some(dir_of(current)),
                host: current.host.clone(),
                id: current.id.clone(),
                install: (!install.is_empty()).then(|| install.to_owned()),
                pkgmgr: current.pkgmgr,
                port: main_port_u16(current),
                port_span: span_of(current),
                protected: current.access.protection(),
                routes: route_requests(&current.rows, exposure),
            }
        })
        .collect()
}

/// `install` travels even when empty: empty hands the install back to the package manager.
pub fn process_patches(
    processes: &[ProcessDraft],
    exposure: bool,
) -> Vec<ProjectUpdateParamsPatchProcessesItem> {
    processes
        .iter()
        .map(|current| ProjectUpdateParamsPatchProcessesItem {
            cmd: current.cmd.trim().to_owned(),
            dir: Some(dir_of(current)),
            host: current.host.clone(),
            id: current.id.clone(),
            install: Some(current.install.trim().to_owned()),
            pkgmgr: current.pkgmgr,
            port: main_port_u16(current),
            port_span: span_of(current),
            protected: current.access.protection(),
            routes: route_patches(&current.rows, exposure),
        })
        .collect()
}

pub fn published_names(
    processes: &[ProcessDraft],
    exposure: bool,
    names: &WebNames,
) -> Vec<String> {
    processes
        .iter()
        .flat_map(|process| &process.rows)
        .filter(|row| exposure && row.publish && !row.web.trim().is_empty())
        .filter_map(|row| address(names, row))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Cloudflare,
    Caddy,
}

/// Behind Caddy the client writes their own DNS records, so the screen shows them `host`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exposure {
    pub provider: Provider,
    pub host: String,
}

pub fn exposure_of(services: &[contract::Service], host: &str) -> Option<Exposure> {
    let has = |id: &str| services.iter().any(|service| service.id == id);
    let provider = if has("exposure.cloudflare") {
        Provider::Cloudflare
    } else if has("exposure.caddy") {
        Provider::Caddy
    } else {
        return None;
    };

    Some(Exposure {
        provider,
        host: host.to_owned(),
    })
}

/// One gesture on the process list, by the keys that stay put while ids and labels are typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    Id(u64, String),
    Dir(u64, String),
    Pkgmgr(u64, Pkgmgr),
    Cmd(u64, String),
    Install(u64, String),
    Span(u64, i64),
    Access(u64, Access),
    RowLabel(u64, u64, String),
    RowPort(u64, u64, i64),
    RowPublish(u64, u64, bool),
    RowWeb(u64, u64, String),
    GenerateRowWeb(u64, u64),
    AddRow(u64),
    RemoveRow(u64, u64),
    AddProcess,
    RemoveProcess(u64),
    /// The reader says the project starts nothing, or takes it back.
    StartsNothing(bool),
}

impl Edit {
    /// A publication or a name on the web leaves the list as the agent read it; anything else makes it the reader's.
    pub fn touches_processes(&self) -> bool {
        !matches!(
            self,
            Self::RowPublish(..) | Self::RowWeb(..) | Self::GenerateRowWeb(..)
        )
    }

    fn process(&self) -> Option<u64> {
        match self {
            Self::Id(key, _)
            | Self::Dir(key, _)
            | Self::Pkgmgr(key, _)
            | Self::Cmd(key, _)
            | Self::Install(key, _)
            | Self::Span(key, _)
            | Self::Access(key, _)
            | Self::RowLabel(key, ..)
            | Self::RowPort(key, ..)
            | Self::RowPublish(key, ..)
            | Self::RowWeb(key, ..)
            | Self::GenerateRowWeb(key, _)
            | Self::AddRow(key)
            | Self::RemoveRow(key, _) => Some(*key),
            Self::AddProcess | Self::RemoveProcess(_) | Self::StartsNothing(_) => None,
        }
    }
}

fn at_row(draft: &mut ProcessDraft, row: u64, change: impl FnOnce(&mut PortRow)) {
    if let Some(found) = draft.rows.iter_mut().find(|held| held.key == row) {
        change(found);
    }
}

/// The list after `edit`; a project keeps at least one process, and a process its main port.
pub fn applied(
    processes: &[ProcessDraft],
    edit: Edit,
    held: &Held,
    publish: bool,
    span: i64,
) -> Vec<ProcessDraft> {
    let mut next = processes.to_vec();

    match edit {
        Edit::AddProcess => next.push(added_process(processes, held, publish, span)),
        Edit::RemoveProcess(key) => next.retain(|draft| draft.key != key),
        Edit::StartsNothing(true) => next.clear(),
        Edit::StartsNothing(false) if next.is_empty() => {
            next.push(added_process(processes, held, publish, span));
        }
        Edit::StartsNothing(false) => {}
        edit => {
            let Some(draft) = next
                .iter_mut()
                .find(|draft| Some(draft.key) == edit.process())
            else {
                return next;
            };

            match edit {
                Edit::Id(_, value) => draft.id = value,
                Edit::Dir(_, value) => draft.dir = value,
                Edit::Pkgmgr(_, value) => draft.pkgmgr = value,
                Edit::Cmd(_, value) => {
                    draft.cmd = value;
                    draft.own_cmd = true;
                }
                Edit::Install(_, value) => draft.install = value,
                Edit::Span(_, value) => draft.span = value,
                Edit::Access(_, value) => draft.access = value,
                Edit::RowLabel(_, row, value) => at_row(draft, row, |held| held.label = value),
                Edit::RowPort(_, row, value) => at_row(draft, row, |held| held.port = value),
                Edit::RowPublish(_, row, value) => at_row(draft, row, |held| held.publish = value),
                Edit::RowWeb(_, row, value) => at_row(draft, row, |held| {
                    held.web = value;
                    held.own_web = true;
                }),
                Edit::GenerateRowWeb(_, row) => at_row(draft, row, |held| {
                    held.own_web = false;
                    held.whole = false;
                }),
                Edit::AddRow(_) => {
                    let row = crate::views::project::ports::added_row(&draft.rows, held, publish);

                    draft.rows.push(row);
                }
                Edit::RemoveRow(_, row) => {
                    let main = draft.rows.first().map(|first| first.key);

                    if draft.rows.len() > 1 && main != Some(row) {
                        draft.rows.retain(|held| held.key != row);
                    }
                }
                Edit::AddProcess | Edit::RemoveProcess(_) | Edit::StartsNothing(_) => {}
            }
        }
    }

    next
}

/// The list a "starts nothing" ticked by mistake took away, given back when it is unticked.
#[derive(Clone, Debug, Default)]
pub struct SetAside(Vec<ProcessDraft>);

impl SetAside {
    pub fn keep(&mut self, processes: &[ProcessDraft]) {
        self.0 = processes.to_vec();
    }

    pub fn given_back(
        &mut self,
        edit: &Edit,
        processes: &[ProcessDraft],
    ) -> Option<Vec<ProcessDraft>> {
        match edit {
            Edit::StartsNothing(true) => {
                self.keep(processes);

                None
            }
            Edit::StartsNothing(false) if processes.is_empty() && !self.0.is_empty() => {
                Some(std::mem::take(&mut self.0))
            }
            _ => None,
        }
    }
}

/// A folder where the agent found no command at all: the project most likely starts nothing.
pub fn nothing_detected(result: &ProjectDetectResult) -> bool {
    result.processes.iter().all(|detected| {
        detected
            .cmd
            .as_deref()
            .is_none_or(|cmd| cmd.trim().is_empty())
    })
}

/// The same patch the configuration screen would send, with only this process's access turned over.
pub fn access_turned(project: &Project, process: &str) -> Option<ProjectUpdateParams> {
    let guarded = project
        .processes
        .iter()
        .find(|held| held.id == process)
        .and_then(|held| project.guarded(held))?;

    let access = if Some(!guarded) == project.protected {
        Access::Project
    } else if guarded {
        Access::Public
    } else {
        Access::Protected
    };

    let drafts: Vec<ProcessDraft> = processes_from_project(&project.processes)
        .into_iter()
        .map(|draft| {
            if draft.id == process {
                ProcessDraft { access, ..draft }
            } else {
                draft
            }
        })
        .collect();

    Some(ProjectUpdateParams {
        name: project.name.clone(),
        patch: ProjectUpdateParamsPatch {
            boot: None,
            branch: None,
            dir: None,
            naming: None,
            processes: Some(process_patches(&drafts, true)),
            protected: None,
            repo: None,
            runtimes: None,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::project::ports::held_by;

    fn project(json: &str) -> Project {
        serde_json::from_str(json).unwrap_or_else(|error| panic!("{error}"))
    }

    fn intranet() -> Project {
        project(
            r#"{"name":"intranet","dir":"intranet","path":"/p/i","state":"online","protected":true,"processes":[
            {"id":"server","pkgmgr":"gradle","host":"127.0.0.1","port":8081,"cmd":"./gradlew bootRun","dir":".","path":"/p/i","routes":[{"label":"api","port":8081,"hostname":"api.example.dev"}],"state":"online"},
            {"id":"client","pkgmgr":"pnpm","host":"127.0.0.1","port":3001,"cmd":"pnpm dev","dir":"client","path":"/p/i/client","routes":[{"label":"web","port":3001}],"state":"online","protected":false}]}"#,
        )
    }

    #[test]
    fn a_command_follows_the_port_until_the_reader_types_one() {
        let mut draft = first_process(3000, false);

        assert_eq!(command_of(&draft), "bun run dev --port 3000");

        draft.proposed_cmd = Some("vite --port 5173 --strictPort".into());
        draft.proposed_port = Some(5173);
        draft.rows[0].port = 3005;
        assert_eq!(command_of(&draft), "vite --port 3005 --strictPort");

        draft.own_cmd = true;
        draft.cmd = "make dev".into();
        assert_eq!(command_of(&draft), "make dev");
    }

    #[test]
    fn a_span_is_refused_out_of_range_or_over_another_port() {
        let held = Held {
            ports: vec![3002],
            ..Held::default()
        };
        let mut drafts = vec![first_process(3000, false)];

        drafts[0].span = 2;
        assert_eq!(span_problem(&drafts, 0, &held), None);
        assert_eq!(span_range(&drafts[0]), "3000 – 3001");

        drafts[0].span = 3;
        assert_eq!(
            span_problem(&drafts, 0, &held),
            Some(SpanProblem::SpanTaken)
        );

        drafts[0].span = 0;
        assert_eq!(span_problem(&drafts, 0, &held), Some(SpanProblem::Span));
    }

    #[test]
    fn a_process_names_its_fault() {
        let mut drafts = vec![first_process(3000, false), first_process(3001, false)];

        drafts[0].cmd = "bun dev".into();
        drafts[1].cmd = "bun dev".into();
        assert_eq!(process_problem(&drafts, 1), Some(ProcessProblem::IdTaken));

        drafts[1].id = "api".into();
        drafts[1].dir = "../up".into();
        assert_eq!(process_problem(&drafts, 1), Some(ProcessProblem::Dir));

        drafts[1].dir = "api".into();
        drafts[1].cmd = " ".into();
        assert_eq!(process_problem(&drafts, 1), Some(ProcessProblem::Cmd));

        drafts[1].id = "Api".into();
        assert_eq!(process_problem(&drafts, 1), Some(ProcessProblem::Id));
    }

    #[test]
    fn an_added_process_takes_a_free_id_and_port_after_the_others() {
        let drafts = vec![first_process(3000, false)];
        let held = Held {
            ports: vec![3001],
            ..Held::default()
        };
        let added = added_process(&drafts, &held, false, 1);

        assert_eq!(added.id, "api");
        assert_eq!(main_port(&added), 3002);
    }

    #[test]
    fn an_added_process_reserves_ten_ports_on_a_block_wholly_free() {
        let drafts = vec![ProcessDraft {
            span: 10,
            ..first_process(3000, false)
        }];
        let held = Held {
            ports: vec![3015],
            ..Held::default()
        };
        let added = added_process(&drafts, &held, false, new_span(true));

        assert_eq!(added.span, 10);
        assert_eq!(main_port(&added), 3016);
        assert_eq!(new_span(false), 1);
    }

    #[test]
    fn a_declared_project_reads_back_into_drafts_and_patches_unchanged() {
        let project = intranet();
        let drafts = processes_from_project(&project.processes);

        assert_eq!(drafts[1].dir, "client");
        assert_eq!(drafts[1].access, Access::Public);
        assert_eq!(drafts[0].access, Access::Project);

        let patches = process_patches(&drafts, true);

        assert_eq!(
            patches[0].routes[0].hostname.as_deref(),
            Some("api.example.dev")
        );
        assert_eq!(patches[0].dir.as_deref(), Some("."));
        assert_eq!(patches[1].protected, Some(false));
        assert_eq!(patches[0].install.as_deref(), Some(""));
        assert!(processes_ready(&drafts, &held_by(&[], None), true));
    }

    #[test]
    fn turning_access_over_touches_only_that_process() {
        let project = intranet();
        let turned = access_turned(&project, "server").unwrap_or_else(|| panic!("gated"));
        let processes = turned.patch.processes.unwrap_or_default();

        assert_eq!(processes[0].protected, Some(false));
        assert_eq!(processes[1].protected, Some(false));

        let back = access_turned(&project, "client").unwrap_or_else(|| panic!("gated"));

        assert_eq!(back.patch.processes.unwrap_or_default()[1].protected, None);

        let mut old = project;

        old.protected = None;
        assert!(access_turned(&old, "server").is_none());
    }

    #[test]
    fn detection_lays_processes_on_free_ports() {
        let result: ProjectDetectResult = serde_json::from_str(
            r#"{"processes":[{"id":"web","dir":".","pkgmgr":"pnpm","cmd":"pnpm dev --port 3000","port_hint":3000},{"id":"api","dir":"api","pkgmgr":"uv","routes":[{"label":"api","port":3000}]}]}"#,
        )
        .unwrap_or_else(|error| panic!("{error}"));
        let held = Held {
            ports: vec![3000],
            ..Held::default()
        };
        let drafts = processes_from_detection(&result, false, &held, 1);

        assert_eq!(main_port(&drafts[0]), 3001);
        assert_eq!(main_port(&drafts[1]), 3002);
        assert_eq!(command_of(&drafts[0]), "pnpm dev --port 3001");
        assert_eq!(drafts[1].dir, "api");
    }

    #[test]
    fn detected_processes_each_take_ten_free_ports_and_their_backends_move_along() {
        let result: ProjectDetectResult = serde_json::from_str(
            r#"{"processes":[{"id":"gateway","dir":".","pkgmgr":"bun","routes":[{"label":"gateway","port":3000},{"label":"auth","port":3001},{"label":"files","port":3014}]},{"id":"web","dir":"web","pkgmgr":"bun","port_hint":3000}]}"#,
        )
        .unwrap_or_else(|error| panic!("{error}"));
        let held = Held {
            ports: vec![3005],
            ..Held::default()
        };
        let drafts = processes_from_detection(&result, false, &held, new_span(true));
        let ports =
            |draft: &ProcessDraft| draft.rows.iter().map(|row| row.port).collect::<Vec<_>>();

        assert_eq!(drafts[0].span, 15);
        assert_eq!(ports(&drafts[0]), vec![3006, 3007, 3020]);
        assert_eq!(drafts[1].span, 10);
        assert_eq!(main_port(&drafts[1]), 3021);
    }

    #[test]
    fn a_project_that_starts_nothing_is_ready_and_gets_its_list_back() {
        let held = Held::default();
        let drafts = vec![first_process(3000, false)];
        let mut aside = SetAside::default();
        let ticked = Edit::StartsNothing(true);

        assert!(aside.given_back(&ticked, &drafts).is_none());

        let none = applied(&drafts, ticked, &held, false, 1);

        assert!(none.is_empty());
        assert!(processes_ready(&none, &held, false));
        assert_eq!(
            aside.given_back(&Edit::StartsNothing(false), &none),
            Some(drafts.clone())
        );

        let last = applied(&drafts, Edit::RemoveProcess(drafts[0].key), &held, false, 1);

        assert!(last.is_empty());
        assert_eq!(
            applied(&last, Edit::StartsNothing(false), &held, false, 1).len(),
            1
        );
    }
}
