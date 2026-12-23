use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};

use contract::naming::WebNames;
use contract::schema::{
    ProjectAddParamsProcessesItemRoutesItem, ProjectDetectResultProcessesItemRoutesItem,
    ProjectUpdateParamsPatchProcessesItemRoutesItem,
};
use contract::{Pkgmgr, Process, Project};

use crate::views::project::web_names::address;

pub const FIRST_PORT: i64 = 3000;
pub const LAST_PORT: i64 = 65_535;

const LOWEST_PORT: i64 = 1024;
const ROUTE_LABEL_MAX: usize = 63;
const SUBDOMAIN_MAX: usize = 190;
const HOSTNAME_MAX: usize = 253;
const USUAL_LABELS: [&str; 5] = ["web", "api", "docs", "admin", "worker"];

// Past that many namesakes the reader is better off naming the thing themselves.
const LAST_RANK: usize = 99;

/// One port of a process as the form holds it; `port` may be anything typed, so it is not yet a `u16`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortRow {
    pub key: u64,
    pub label: String,
    pub port: i64,
    pub publish: bool,
    pub web: String,
    /// On a route the server stored, `web` is its whole hostname rather than a subdomain.
    pub whole: bool,
    /// Set once the reader typed `web`: it stops following the project's name.
    pub own_web: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowProblem {
    Label,
    LabelTaken,
    Port,
    PortTaken,
    Web,
    WebLong,
    WebTaken,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub ports: Vec<i64>,
    pub hostnames: Vec<String>,
    pub names: WebNames,
}

static KEYS: AtomicU64 = AtomicU64::new(0);

/// Stays stable while the label or id is being typed.
pub fn next_key() -> u64 {
    KEYS.fetch_add(1, Ordering::Relaxed) + 1
}

fn dns_label(value: &str) -> bool {
    let bytes = value.as_bytes();
    let edge = |byte: &u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();

    !bytes.is_empty()
        && bytes.first().is_some_and(edge)
        && bytes.last().is_some_and(edge)
        && bytes.iter().all(|byte| edge(byte) || *byte == b'-')
}

pub fn valid_label(value: &str) -> bool {
    value.len() <= ROUTE_LABEL_MAX && dns_label(value)
}

pub fn valid_subdomain(value: &str) -> bool {
    value.len() <= SUBDOMAIN_MAX && value.split('.').all(dns_label)
}

pub fn valid_hostname(value: &str) -> bool {
    value.len() <= HOSTNAME_MAX && value.contains('.') && value.split('.').all(dns_label)
}

/// A warning, not a refusal: a universal certificate lacks it, but the client may own Advanced Certificate Manager.
pub fn spans_several_levels(value: &str) -> bool {
    value.contains('.')
}

/// Runs of characters outside `keep` become one dash; then the noise at both ends goes.
fn folded(value: &str, keep: impl Fn(char) -> bool) -> String {
    let mut out = String::with_capacity(value.len());

    for character in value.to_lowercase().chars() {
        if keep(character) {
            out.push(character);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }

    out
}

fn collapse_dashes(value: &str) -> String {
    let mut out = String::with_capacity(value.len());

    for character in value.chars() {
        if !(character == '-' && out.ends_with('-')) {
            out.push(character);
        }
    }

    out
}

pub fn label_from(value: &str) -> String {
    let dashed = collapse_dashes(&folded(value, |c| {
        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'
    }));

    dashed.trim_matches('-').to_owned()
}

/// A project name may hold dots and underscores, a DNS label neither, so both fold into dashes.
pub fn subdomain_from_name(name: &str) -> String {
    let dashed = collapse_dashes(&folded(name, |c| {
        c.is_ascii_lowercase() || c.is_ascii_digit()
    }));

    dashed
        .trim_start_matches(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
        .trim_end_matches('-')
        .to_owned()
}

pub fn free_subdomain(name: &str, taken: &[String]) -> String {
    let base = subdomain_from_name(name);

    if base.is_empty() {
        return base;
    }

    let held: HashSet<&str> = taken.iter().map(String::as_str).collect();

    (1..=LAST_RANK)
        .map(|rank| {
            if rank == 1 {
                base.clone()
            } else {
                format!("{base}-{rank}")
            }
        })
        .find(|candidate| !held.contains(candidate.as_str()))
        .unwrap_or(base)
}

pub fn free_port(taken: &[i64], from: i64) -> i64 {
    free_span(taken, from, 1)
}

/// The first port from `from` on where `span` ports in a row are all free.
pub fn free_span(taken: &[i64], from: i64, span: i64) -> i64 {
    let held: HashSet<i64> = taken.iter().copied().collect();
    let span = span.max(1);

    (from.max(FIRST_PORT)..=LAST_PORT - span + 1)
        .find(|first| (*first..first + span).all(|port| !held.contains(&port)))
        .unwrap_or(FIRST_PORT)
}

pub fn start_command(pkgmgr: Pkgmgr, port: i64) -> String {
    match pkgmgr {
        Pkgmgr::Bun => format!("bun run dev --port {port}"),
        Pkgmgr::Gradle => format!("./gradlew bootRun --args='--server.port={port}'"),
        Pkgmgr::Npm => format!("npm run dev -- --port {port}"),
        Pkgmgr::Pnpm => format!("pnpm dev --port {port}"),
        Pkgmgr::Uv => format!("uv run dev --port {port}"),
        Pkgmgr::Service | Pkgmgr::None => String::new(),
    }
}

fn valid_port(port: i64) -> bool {
    (LOWEST_PORT..=LAST_PORT).contains(&port)
}

pub fn proposed_web(name: &str, label: &str, first: bool, taken: &[String]) -> String {
    let base = subdomain_from_name(name);

    if base.is_empty() {
        return base;
    }

    let label = label_from(label);
    let stem = if first || label.is_empty() {
        base
    } else {
        format!("{label}-{base}")
    };

    free_subdomain(&stem, taken)
}

fn row(label: &str, port: i64, publish: bool) -> PortRow {
    PortRow {
        key: next_key(),
        label: label.to_owned(),
        port,
        publish,
        web: String::new(),
        whole: false,
        own_web: false,
    }
}

pub fn first_row(port: i64, publish: bool) -> PortRow {
    row(USUAL_LABELS[0], port, publish)
}

pub fn added_row(rows: &[PortRow], held: &Held, publish: bool) -> PortRow {
    let label = USUAL_LABELS
        .iter()
        .find(|usual| !rows.iter().any(|current| current.label == **usual))
        .map_or_else(
            || format!("port-{}", rows.len() + 1),
            |usual| (*usual).to_owned(),
        );
    let from = rows
        .iter()
        .map(|current| current.port)
        .max()
        .unwrap_or(0)
        .max(0)
        + 1;
    let mut taken = held.ports.clone();

    taken.extend(rows.iter().map(|current| current.port));

    row(&label, free_port(&taken, from), publish)
}

pub fn rows_from_detection(
    routes: &[ProjectDetectResultProcessesItemRoutesItem],
    publish: bool,
) -> Vec<PortRow> {
    routes
        .iter()
        .map(|route| row(&route.label, i64::from(route.port), publish))
        .collect()
}

/// A stored hostname stays whole, so sending it back unchanged keeps it as it is.
pub fn rows_from_process(process: &Process) -> Vec<PortRow> {
    let mut rows: Vec<PortRow> = process
        .routes
        .iter()
        .map(|route| {
            let published = route.hostname.is_some();

            PortRow {
                web: route.hostname.clone().unwrap_or_default(),
                whole: published,
                own_web: published,
                ..row(&route.label, i64::from(route.port), published)
            }
        })
        .collect();

    if rows
        .iter()
        .all(|current| current.port != i64::from(process.port))
    {
        rows.insert(0, row("web", i64::from(process.port), false));
    }

    rows
}

/// `main`: the first row belongs to the first process and takes the bare project name.
pub fn follow_name(
    rows: &[PortRow],
    name: &str,
    exposure: bool,
    taken: &[String],
    main: bool,
) -> Vec<PortRow> {
    let mut claimed = taken.to_vec();

    rows.iter()
        .enumerate()
        .map(|(index, current)| {
            if current.own_web {
                return current.clone();
            }

            if !exposure {
                return PortRow {
                    web: String::new(),
                    ..current.clone()
                };
            }

            let web = proposed_web(name, &current.label, main && index == 0, &claimed);

            claimed.push(web.clone());

            PortRow {
                web,
                whole: false,
                ..current.clone()
            }
        })
        .collect()
}

pub fn row_problem(
    rows: &[PortRow],
    index: usize,
    held: &Held,
    exposure: bool,
) -> Option<RowProblem> {
    let current = rows.get(index)?;
    let others = || {
        rows.iter()
            .enumerate()
            .filter(move |(at, _)| *at != index)
            .map(|(_, other)| other)
    };

    if !valid_label(&current.label) {
        return Some(RowProblem::Label);
    }

    if others().any(|other| other.label == current.label) {
        return Some(RowProblem::LabelTaken);
    }

    if !valid_port(current.port) {
        return Some(RowProblem::Port);
    }

    if held.ports.contains(&current.port)
        || rows[..index].iter().any(|other| other.port == current.port)
    {
        return Some(RowProblem::PortTaken);
    }

    if !(exposure && current.publish) {
        return None;
    }

    let web = current.web.trim();
    let valid = if current.whole {
        valid_hostname(web)
    } else {
        valid_subdomain(web)
    };

    if !valid {
        return Some(RowProblem::Web);
    }

    let Some(named) = address(&held.names, current) else {
        return Some(RowProblem::WebLong);
    };

    let taken = if current.whole || !held.names.domain.is_empty() {
        held.hostnames.contains(&named)
    } else {
        held.hostnames
            .iter()
            .any(|hostname| hostname.starts_with(&format!("{named}.")))
    };

    let twice =
        others().any(|other| other.publish && address(&held.names, other).as_ref() == Some(&named));

    (taken || twice).then_some(RowProblem::WebTaken)
}

pub fn rows_ready(rows: &[PortRow], held: &Held, exposure: bool) -> bool {
    !rows.is_empty()
        && (0..rows.len()).all(|index| row_problem(rows, index, held, exposure).is_none())
}

fn port_of(row: &PortRow) -> u16 {
    u16::try_from(row.port).unwrap_or_default()
}

fn published(row: &PortRow, exposure: bool) -> Option<String> {
    let web = row.web.trim();

    (exposure && row.publish && !web.is_empty()).then(|| web.to_owned())
}

pub fn route_requests(
    rows: &[PortRow],
    exposure: bool,
) -> Vec<ProjectAddParamsProcessesItemRoutesItem> {
    rows.iter()
        .map(|current| ProjectAddParamsProcessesItemRoutesItem {
            label: current.label.clone(),
            port: port_of(current),
            subdomain: published(current, exposure),
        })
        .collect()
}

pub fn route_patches(
    rows: &[PortRow],
    exposure: bool,
) -> Vec<ProjectUpdateParamsPatchProcessesItemRoutesItem> {
    rows.iter()
        .map(|current| {
            let web = published(current, exposure);
            let (hostname, subdomain) = if current.whole {
                (web, None)
            } else {
                (None, web)
            };

            ProjectUpdateParamsPatchProcessesItemRoutesItem {
                hostname,
                label: current.label.clone(),
                port: port_of(current),
                subdomain,
            }
        })
        .collect()
}

pub fn hostnames_of(processes: &[Process]) -> Vec<String> {
    processes
        .iter()
        .flat_map(|process| {
            process
                .routes
                .iter()
                .filter_map(|route| route.hostname.clone())
        })
        .collect()
}

pub fn span_ports(port: i64, span: i64) -> Vec<i64> {
    (0..span.max(1)).map(|at| port + at).collect()
}

fn ports_of(project: &Project) -> Vec<i64> {
    project
        .processes
        .iter()
        .flat_map(|process| {
            let mut ports = span_ports(
                i64::from(process.port),
                i64::from(process.port_span.unwrap_or(1)),
            );

            ports.extend(process.routes.iter().map(|route| i64::from(route.port)));
            ports
        })
        .collect()
}

pub fn held_by(projects: &[Project], except: Option<&str>) -> Held {
    let others = || {
        projects
            .iter()
            .filter(|project| Some(project.name.as_str()) != except)
    };

    Held {
        hostnames: others()
            .flat_map(|project| hostnames_of(&project.processes))
            .collect(),
        ports: others().flat_map(ports_of).collect(),
        names: WebNames::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row_at(label: &str, port: i64) -> PortRow {
        row(label, port, true)
    }

    fn project(json: &str) -> Project {
        serde_json::from_str(json).unwrap_or_else(|error| panic!("{error}"))
    }

    fn other() -> Project {
        project(
            r#"{"name":"other","dir":"other","path":"/p/other","state":"stopped","processes":[
            {"id":"other","pkgmgr":"bun","host":"127.0.0.1","port":4000,"cmd":"bun run dev --port 4000","dir":".","path":"/p/other","routes":[{"label":"web","port":4000,"hostname":"other.example.org"}],"state":"stopped"},
            {"id":"worker","pkgmgr":"bun","host":"127.0.0.1","port":4010,"cmd":"bun run worker","dir":"worker","path":"/p/other/worker","routes":[],"state":"stopped"}]}"#,
        )
    }

    #[test]
    fn a_label_is_one_dns_label_and_a_hostname_two_at_least() {
        assert!(valid_label("web"));
        assert!(valid_label("api-v2"));
        assert!(!valid_label("Web"));
        assert!(!valid_label("web.api"));
        assert!(!valid_label(""));
        assert!(valid_hostname("shop.example.org"));
        assert!(!valid_hostname("example"));
        assert!(!valid_hostname("-shop.example.org"));
    }

    #[test]
    fn a_workspace_name_folds_into_a_label() {
        assert_eq!(label_from("@atlas/Web App"), "atlas-web-app");
        assert_eq!(label_from("--docs--"), "docs");
    }

    #[test]
    fn the_name_on_the_first_line_is_the_project_and_later_lines_are_prefixed() {
        assert_eq!(proposed_web("my.site", "web", true, &[]), "my-site");
        assert_eq!(proposed_web("my.site", "api", false, &[]), "api-my-site");
        assert_eq!(proposed_web("", "api", false, &[]), "");
        assert_eq!(
            proposed_web("shop", "web", true, &["shop".into()]),
            "shop-2"
        );
    }

    #[test]
    fn lines_follow_the_name_until_the_reader_types_one() {
        let mut rows = vec![row_at("web", 3000), row_at("api", 3001)];

        rows[1].own_web = true;
        rows[1].web = "mine".into();

        let followed = follow_name(&rows, "shop", true, &[], true);

        assert_eq!(followed[0].web, "shop");
        assert_eq!(followed[1].web, "mine");
        assert_eq!(follow_name(&rows, "shop", false, &[], true)[0].web, "");
    }

    #[test]
    fn a_line_is_added_on_a_free_port_and_label() {
        let held = Held {
            ports: vec![3001, 3002],
            ..Held::default()
        };
        let first = first_row(3000, true);
        let added = added_row(std::slice::from_ref(&first), &held, true);

        assert_eq!((first.label.as_str(), first.port), ("web", 3000));
        assert_eq!((added.label.as_str(), added.port), ("api", 3003));
    }

    #[test]
    fn the_main_port_stays_first_when_no_route_carries_it() {
        let process = &other().processes[1];
        let rows = rows_from_process(process);

        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].port, rows[0].publish), (4010, false));

        let published = rows_from_process(&other().processes[0]);

        assert!(published[0].whole && published[0].own_web);
        assert_eq!(published[0].web, "other.example.org");
    }

    #[test]
    fn what_others_hold_counts_every_port_of_a_span() {
        let mut spanning = other();

        spanning.processes[0].port_span = Some(3);

        let held = held_by(&[spanning.clone()], None);

        assert_eq!(held.ports, vec![4000, 4001, 4002, 4000, 4010]);
        assert_eq!(held.hostnames, vec!["other.example.org".to_owned()]);
        assert!(held_by(&[spanning], Some("other")).ports.is_empty());
    }

    #[test]
    fn a_line_names_its_fault() {
        let held = held_by(&[other()], None);
        let mut rows = vec![
            row_at("web", 3000),
            row_at("web", 3001),
            row_at("api", 3000),
            row_at("Bad", 3002),
            row_at("docs", 3003),
            row_at("admin", 80),
        ];

        rows[0].web = "shop".into();
        rows[4].web = "-x".into();

        assert_eq!(row_problem(&rows[..1], 0, &held, true), None);
        assert_eq!(
            row_problem(&rows, 1, &held, true),
            Some(RowProblem::LabelTaken)
        );
        assert_eq!(
            row_problem(&rows, 2, &held, true),
            Some(RowProblem::PortTaken)
        );
        assert_eq!(row_problem(&rows, 3, &held, true), Some(RowProblem::Label));
        assert_eq!(row_problem(&rows, 4, &held, true), Some(RowProblem::Web));
        assert_eq!(row_problem(&rows, 5, &held, true), Some(RowProblem::Port));
        assert_eq!(
            row_problem(&[row_at("web", 4000)], 0, &held, false),
            Some(RowProblem::PortTaken)
        );

        let mut taken = row_at("web", 3000);

        taken.web = "other".into();
        assert_eq!(
            row_problem(&[taken], 0, &held, true),
            Some(RowProblem::WebTaken)
        );
        assert!(!rows_ready(&[], &held, true));
    }

    #[test]
    fn a_kept_name_returns_whole_and_a_new_one_as_a_subdomain() {
        let mut rows = rows_from_process(&other().processes[0]);
        let mut fresh = row_at("api", 4001);

        fresh.web = "api-other".into();
        rows.push(fresh);

        let patches = route_patches(&rows, true);

        assert_eq!(patches[0].hostname.as_deref(), Some("other.example.org"));
        assert_eq!(patches[1].subdomain.as_deref(), Some("api-other"));
        assert!(
            route_requests(&rows, false)
                .iter()
                .all(|route| route.subdomain.is_none())
        );
    }

    #[test]
    fn a_free_port_and_name_skip_what_is_held() {
        assert_eq!(free_port(&[3000, 3001], 3000), 3002);
        assert_eq!(
            free_subdomain("shop", &["shop".into(), "shop-2".into()]),
            "shop-3"
        );
        assert_eq!(subdomain_from_name("_My.Site_"), "my-site");
        assert_eq!(start_command(Pkgmgr::Pnpm, 3001), "pnpm dev --port 3001");
    }
}
