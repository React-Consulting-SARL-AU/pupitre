use std::collections::BTreeMap;

use contract::naming::{Naming, WebNames};
use contract::schema::{
    Manifest, Process, Project, ProjectAddParams, ProjectAddParamsProcessesItem,
    ProjectUpdateParamsPatch, ProjectUpdateParamsPatchProcessesItem, Route,
};
use serde_json::Value;

/// The app's dialog texts, by the keys of `apps/desktop/src/main/dialogs.ts` (`mcpChanged`, `mcpRouteAdded`…).
pub trait Say {
    fn say(&self, key: &str, values: &[(&str, &str)]) -> String;
}

/// A line under a heading is drawn indented.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeLine {
    pub text: String,
    pub under: bool,
}

pub type ModuleConfig = BTreeMap<String, BTreeMap<String, Value>>;

const NO_SPAN: u16 = 1;

/// The contract's default for a process folder, which zod applied before Electron compared.
const DEFAULT_DIR: &str = ".";

fn line(text: String) -> ChangeLine {
    ChangeLine { text, under: false }
}

fn under(text: String) -> ChangeLine {
    ChangeLine { text, under: true }
}

fn changed(
    say: &dyn Say,
    field: &str,
    from: Option<&str>,
    to: Option<&str>,
    empty: &str,
) -> String {
    let none = say.say(empty, &[]);
    let from = from.filter(|value| !value.is_empty()).unwrap_or(&none);
    let to = to.filter(|value| !value.is_empty()).unwrap_or(&none);

    say.say(
        "mcpChanged",
        &[("field", &say.say(field, &[])), ("from", from), ("to", to)],
    )
}

fn runtimes_text(runtimes: Option<&BTreeMap<String, String>>) -> String {
    let mut parts: Vec<String> = runtimes
        .into_iter()
        .flatten()
        .map(|(tool, version)| format!("{tool} {version}"))
        .collect();

    parts.sort();
    parts.join(", ")
}

fn wire<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// One shape for a route the agent holds and a route a patch asks for.
struct RouteView {
    label: String,
    port: u16,
    hostname: Option<String>,
    subdomain: Option<String>,
}

impl From<&Route> for RouteView {
    fn from(route: &Route) -> Self {
        Self {
            label: route.label.clone(),
            port: route.port,
            hostname: route.hostname.clone(),
            subdomain: None,
        }
    }
}

struct ProcessView {
    id: String,
    cmd: String,
    install: Option<String>,
    port: u16,
    port_span: Option<u16>,
    host: String,
    dir: String,
    pkgmgr: String,
    protected: Option<bool>,
    routes: Vec<RouteView>,
}

impl From<&ProjectAddParamsProcessesItem> for ProcessView {
    fn from(process: &ProjectAddParamsProcessesItem) -> Self {
        Self {
            id: process.id.clone(),
            cmd: process.cmd.clone(),
            install: process.install.clone(),
            port: process.port,
            port_span: process.port_span,
            host: process.host.clone(),
            dir: process
                .dir
                .clone()
                .unwrap_or_else(|| DEFAULT_DIR.to_owned()),
            pkgmgr: wire(&process.pkgmgr),
            protected: process.protected,
            routes: process
                .routes
                .iter()
                .map(|route| RouteView {
                    label: route.label.clone(),
                    port: route.port,
                    hostname: None,
                    subdomain: route.subdomain.clone(),
                })
                .collect(),
        }
    }
}

impl From<&ProjectUpdateParamsPatchProcessesItem> for ProcessView {
    fn from(process: &ProjectUpdateParamsPatchProcessesItem) -> Self {
        Self {
            id: process.id.clone(),
            cmd: process.cmd.clone(),
            install: process.install.clone(),
            port: process.port,
            port_span: process.port_span,
            host: process.host.clone(),
            dir: process
                .dir
                .clone()
                .unwrap_or_else(|| DEFAULT_DIR.to_owned()),
            pkgmgr: wire(&process.pkgmgr),
            protected: process.protected,
            routes: process
                .routes
                .iter()
                .map(|route| RouteView {
                    label: route.label.clone(),
                    port: route.port,
                    hostname: route.hostname.clone(),
                    subdomain: route.subdomain.clone(),
                })
                .collect(),
        }
    }
}

fn route_shown(say: &dyn Say, route: &RouteView) -> String {
    route
        .hostname
        .clone()
        .or_else(|| route.subdomain.clone())
        .unwrap_or_else(|| say.say("mcpLocalRoute", &[("label", &route.label)]))
}

fn same_address(held: &RouteView, wanted: &RouteView) -> bool {
    let name = wanted.hostname.as_ref().or(wanted.subdomain.as_ref());

    match (name, &held.hostname) {
        (Some(name), Some(hostname)) => {
            hostname == name
                || wanted
                    .subdomain
                    .as_ref()
                    .is_some_and(|subdomain| hostname.starts_with(&format!("{subdomain}.")))
        }
        (None, None) => true,
        _ => false,
    }
}

fn route_added(say: &dyn Say, route: &RouteView) -> ChangeLine {
    under(say.say(
        "mcpRouteAdded",
        &[
            ("name", &route_shown(say, route)),
            ("port", &route.port.to_string()),
        ],
    ))
}

fn route_removed(say: &dyn Say, route: &RouteView) -> ChangeLine {
    under(say.say("mcpRouteRemoved", &[("name", &route_shown(say, route))]))
}

fn route_lines(say: &dyn Say, held: &[RouteView], wanted: &[RouteView]) -> Vec<ChangeLine> {
    let mut lines = Vec::new();

    for route in wanted {
        let was = held.iter().find(|one| one.label == route.label);

        if let Some(was) = was.filter(|was| same_address(was, route)) {
            if was.port != route.port {
                lines.push(under(say.say(
                    "mcpRouteMoved",
                    &[
                        ("from", &was.port.to_string()),
                        ("name", &route_shown(say, route)),
                        ("to", &route.port.to_string()),
                    ],
                )));
            }

            continue;
        }

        if let Some(was) = was {
            lines.push(route_removed(say, was));
        }

        lines.push(route_added(say, route));
    }

    for route in held {
        if !wanted.iter().any(|one| one.label == route.label) {
            lines.push(route_removed(say, route));
        }
    }

    lines
}

fn process_field_lines(say: &dyn Say, held: &Process, wanted: &ProcessView) -> Vec<ChangeLine> {
    let held_pkgmgr = wire(&held.pkgmgr);
    let fields: [(&str, Option<String>, Option<String>); 7] = [
        (
            "mcpFieldCommand",
            Some(held.cmd.clone()),
            Some(wanted.cmd.clone()),
        ),
        (
            "mcpFieldInstall",
            held.install.clone(),
            wanted.install.clone(),
        ),
        (
            "mcpFieldPort",
            Some(held.port.to_string()),
            Some(wanted.port.to_string()),
        ),
        (
            "mcpFieldSpan",
            Some(held.port_span.unwrap_or(NO_SPAN).to_string()),
            Some(wanted.port_span.unwrap_or(NO_SPAN).to_string()),
        ),
        (
            "mcpFieldHost",
            Some(held.host.clone()),
            Some(wanted.host.clone()),
        ),
        (
            "mcpFieldDir",
            Some(held.dir.clone()),
            Some(wanted.dir.clone()),
        ),
        (
            "mcpFieldPkgmgr",
            Some(held_pkgmgr),
            Some(wanted.pkgmgr.clone()),
        ),
    ];

    let mut lines: Vec<ChangeLine> = fields
        .iter()
        .filter(|(_, from, to)| {
            from.as_deref().unwrap_or_default() != to.as_deref().unwrap_or_default()
        })
        .map(|(field, from, to)| {
            let empty = if *field == "mcpFieldInstall" {
                "mcpInstallDefault"
            } else {
                "mcpNone"
            };

            under(changed(say, field, from.as_deref(), to.as_deref(), empty))
        })
        .collect();

    if let Some(protected) = wanted
        .protected
        .filter(|protected| held.protected != Some(*protected))
    {
        lines.push(under(
            say.say(if protected { "mcpProtect" } else { "mcpOpen" }, &[]),
        ));
    }

    if held.cmd != wanted.cmd {
        lines.push(under(say.say("mcpRestarts", &[])));
    }

    lines
}

/// Every name as the agent will write it, so the owner reads whole addresses.
fn addressed(mut process: ProcessView, names: &WebNames) -> ProcessView {
    if names.domain.is_empty() {
        return process;
    }

    for route in &mut process.routes {
        if let Some(subdomain) = &route.subdomain {
            route.hostname = names.composed(subdomain);
        } else if let Some(hostname) = &route.hostname {
            route.hostname = names.renamed(hostname);
        }
    }

    process
}

fn affix_lines(say: &dyn Say, held: &Naming, wanted: &Naming) -> Vec<ChangeLine> {
    [
        ("mcpFieldPrefix", &held.prefix, &wanted.prefix),
        ("mcpFieldSuffix", &held.suffix, &wanted.suffix),
    ]
    .into_iter()
    .filter(|(_, from, to)| from != to)
    .map(|(field, from, to)| line(changed(say, field, Some(from), Some(to), "mcpServerAffix")))
    .collect()
}

/// The addresses new affixes rename, but for those the patch drops.
fn rename_lines(
    say: &dyn Say,
    held: &Project,
    wanted: Option<&[ProcessView]>,
    names: &WebNames,
) -> Vec<ChangeLine> {
    let kept = |name: &String| {
        wanted.is_none_or(|processes| {
            processes
                .iter()
                .flat_map(|process| &process.routes)
                .any(|route| route.hostname.as_ref() == Some(name))
        })
    };

    names
        .renames(&held.processes)
        .into_iter()
        .filter(|(_, to)| kept(to))
        .map(|(from, to)| under(say.say("mcpRouteRenamed", &[("from", &from), ("to", &to)])))
        .collect()
}

fn new_process(say: &dyn Say, process: &ProcessView) -> ChangeLine {
    line(say.say(
        "mcpProcessAdded",
        &[
            ("cmd", &process.cmd),
            ("id", &process.id),
            ("port", &process.port.to_string()),
        ],
    ))
}

fn process_lines(say: &dyn Say, held: &[Process], wanted: &[ProcessView]) -> Vec<ChangeLine> {
    let mut lines = Vec::new();

    for process in wanted {
        let Some(was) = held.iter().find(|one| one.id == process.id) else {
            lines.push(new_process(say, process));
            lines.extend(route_lines(say, &[], &process.routes));
            continue;
        };

        let held_routes: Vec<RouteView> = was.routes.iter().map(RouteView::from).collect();
        let mut changes = process_field_lines(say, was, process);

        changes.extend(route_lines(say, &held_routes, &process.routes));

        if !changes.is_empty() {
            lines.push(line(say.say("mcpProcess", &[("id", &process.id)])));
            lines.extend(changes);
        }
    }

    for process in held {
        if !wanted.iter().any(|one| one.id == process.id) {
            lines.push(line(say.say("mcpProcessRemoved", &[("id", &process.id)])));
        }
    }

    if wanted.is_empty() && !held.is_empty() {
        lines.push(line(say.say("mcpStartsNothing", &[])));
    }

    lines
}

/// Only what differs from the project as the agent last read it; without it, the patch as sent.
/// `server` is the domain it publishes and its own affixes.
pub fn update_lines(
    say: &dyn Say,
    held: Option<&Project>,
    patch: &ProjectUpdateParamsPatch,
    server: &WebNames,
) -> Vec<ChangeLine> {
    let own = Naming::of(held.and_then(|project| project.naming.as_ref()));
    let asked = patch.naming.as_ref().map(|naming| Naming::of(Some(naming)));
    let names = WebNames {
        domain: server.domain.clone(),
        naming: asked.as_ref().unwrap_or(&own).or(&server.naming),
        previous: asked.as_ref().map(|_| own.or(&server.naming)),
    };
    let wanted: Option<Vec<ProcessView>> = patch.processes.as_ref().map(|processes| {
        processes
            .iter()
            .map(|process| addressed(ProcessView::from(process), &names))
            .collect()
    });
    let mut lines = Vec::new();
    let held_dir = held.map(|project| project.dir.as_str());
    let held_repo = held.and_then(|project| project.repo.as_deref());
    let held_branch = held.and_then(|project| project.branch.as_deref());

    if let Some(dir) = patch.dir.as_deref().filter(|dir| Some(*dir) != held_dir) {
        lines.push(line(changed(
            say,
            "mcpFieldDir",
            held_dir,
            Some(dir),
            "mcpNone",
        )));
        lines.push(line(say.say("mcpMoves", &[])));
    }

    if let Some(repo) = patch
        .repo
        .as_deref()
        .filter(|repo| Some(*repo) != held_repo)
    {
        lines.push(line(changed(
            say,
            "mcpFieldRepo",
            held_repo,
            Some(repo),
            "mcpNone",
        )));
    }

    if let Some(branch) = patch
        .branch
        .as_deref()
        .filter(|branch| Some(*branch) != held_branch)
    {
        lines.push(line(changed(
            say,
            "mcpFieldBranch",
            held_branch,
            Some(branch),
            "mcpNone",
        )));
    }

    if let Some(boot) = patch
        .boot
        .filter(|boot| held.and_then(|project| project.boot) != Some(*boot))
    {
        lines.push(line(
            say.say(if boot { "mcpBootOn" } else { "mcpBootOff" }, &[]),
        ));
    }

    if let Some(protected) = patch
        .protected
        .filter(|protected| held.and_then(|project| project.protected) != Some(*protected))
    {
        lines.push(line(
            say.say(if protected { "mcpProtect" } else { "mcpOpen" }, &[]),
        ));
    }

    if let Some(runtimes) = &patch.runtimes {
        let from = runtimes_text(held.and_then(|project| project.runtimes.as_ref()));
        let to = runtimes_text(Some(runtimes));

        if from != to {
            lines.push(line(changed(
                say,
                "mcpFieldRuntimes",
                Some(&from),
                Some(&to),
                "mcpNone",
            )));
        }
    }

    if let Some(asked) = &asked {
        lines.extend(affix_lines(say, &own, asked));
        lines.extend(
            held.map(|project| rename_lines(say, project, wanted.as_deref(), &names))
                .unwrap_or_default(),
        );
    }

    if let Some(wanted) = &wanted {
        let mut held_processes = held
            .map(|project| project.processes.clone())
            .unwrap_or_default();

        for route in held_processes
            .iter_mut()
            .flat_map(|process| &mut process.routes)
        {
            route.hostname = route
                .hostname
                .take()
                .map(|name| names.renamed(&name).unwrap_or(name));
        }

        lines.extend(process_lines(say, &held_processes, wanted));
    }

    if lines.is_empty() {
        lines.push(line(say.say("mcpNoChange", &[])));
    }

    lines
}

pub fn add_lines(say: &dyn Say, project: &ProjectAddParams, server: &WebNames) -> Vec<ChangeLine> {
    let own = Naming::of(project.naming.as_ref());
    let names = WebNames {
        naming: own.or(&server.naming),
        ..server.clone()
    };
    let set = |field: &str, value: &str| {
        line(say.say(
            "mcpSet",
            &[("field", &say.say(field, &[])), ("value", value)],
        ))
    };
    let mut lines = Vec::new();

    if let Some(repo) = &project.repo {
        let value = match &project.branch {
            Some(branch) => format!("{repo} ({branch})"),
            None => repo.clone(),
        };

        lines.push(set("mcpFieldRepo", &value));
    }

    if project.repo.is_none() || project.dir != project.name {
        lines.push(set("mcpFieldDir", &project.dir));
    }

    for (field, affix) in [
        ("mcpFieldPrefix", &own.prefix),
        ("mcpFieldSuffix", &own.suffix),
    ] {
        if !affix.is_empty() {
            lines.push(set(field, affix));
        }
    }

    for process in &project.processes {
        let process = addressed(ProcessView::from(process), &names);

        lines.push(new_process(say, &process));
        lines.extend(process.routes.iter().map(|route| route_added(say, route)));
    }

    if project.processes.is_empty() {
        lines.push(line(say.say("mcpStartsNothing", &[])));

        return lines;
    }

    if project.boot == Some(true) {
        lines.push(line(say.say("mcpBootOn", &[])));
    }

    if project.protected != Some(true) {
        lines.push(line(say.say("mcpOpen", &[])));
    }

    lines
}

pub fn remove_lines(say: &dyn Say, held: Option<&Project>) -> Vec<ChangeLine> {
    let stops = if held.is_some_and(Project::is_bare) {
        "mcpRemoveBare"
    } else {
        "mcpRemoveStops"
    };
    let mut lines = vec![line(say.say(stops, &[]))];

    if let Some(project) = held {
        lines.push(line(say.say("mcpRemoveKeeps", &[("dir", &project.path)])));
    }

    lines
}

/// What the database holds, as just read on the server, then what the change does to it.
pub fn database_lines(say: &dyn Say, figures: &str, outcome: &str) -> Vec<ChangeLine> {
    let holds = (!figures.is_empty()).then(|| line(say.say("mcpDbHolds", &[("figures", figures)])));

    holds
        .into_iter()
        .chain([line(say.say(outcome, &[]))])
        .collect()
}

fn value_text(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

fn field_label(manifest: &Manifest, key: &str) -> Option<String> {
    manifest
        .fields
        .iter()
        .filter_map(|field| serde_json::to_value(field).ok())
        .find(|field| field["key"] == key)
        .and_then(|field| field["label"].as_str().map(str::to_owned))
}

/// The catalogue's names and labels, when it answered; the ids the model sent otherwise.
pub fn module_lines(
    say: &dyn Say,
    modules: &[String],
    config: &ModuleConfig,
    manifests: &[Manifest],
) -> Vec<ChangeLine> {
    modules
        .iter()
        .flat_map(|id| {
            let manifest = manifests.iter().find(|one| &one.id == id);
            let heading = match manifest {
                Some(manifest) => format!("{} ({id})", manifest.name),
                None => id.clone(),
            };
            let fields = config
                .get(id)
                .into_iter()
                .flatten()
                .map(move |(key, value)| {
                    let label = manifest
                        .and_then(|manifest| field_label(manifest, key))
                        .unwrap_or_else(|| key.clone());

                    under(say.say(
                        "mcpSet",
                        &[("field", &label), ("value", &value_text(value))],
                    ))
                });

            std::iter::once(line(heading))
                .chain(fields)
                .collect::<Vec<_>>()
        })
        .collect()
}

pub fn reboot_lines(say: &impl Say) -> Vec<ChangeLine> {
    vec![line(say.say("mcpRebootStops", &[]))]
}

pub fn module_subject(modules: &[String], manifests: &[Manifest]) -> String {
    modules
        .iter()
        .map(|id| {
            manifests
                .iter()
                .find(|one| &one.id == id)
                .map_or_else(|| id.clone(), |manifest| manifest.name.clone())
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn detail_text(lines: &[ChangeLine], footer: &str) -> String {
    let body: Vec<String> = lines
        .iter()
        .map(|one| {
            if one.under {
                format!("    {}", one.text)
            } else {
                format!("•  {}", one.text)
            }
        })
        .collect();

    format!("{}\n\n{footer}", body.join("\n"))
}

#[cfg(test)]
pub(crate) mod tests {
    use serde_json::json;

    use super::*;

    /// The English texts of `dialogs.ts`, for tests only: the app words them in the reader's language.
    pub(crate) struct English;

    impl Say for English {
        fn say(&self, key: &str, values: &[(&str, &str)]) -> String {
            let template = match key {
                "mcpAskedBy" => "Asked by an AI agent on this computer.",
                "mcpBootOff" => "No longer starts with the server",
                "mcpBootOn" => "Starts with the server",
                "mcpChanged" => "{field}: {from} → {to}",
                "mcpDbCopied" => {
                    "Its copy stays in a file on the server. The database does not change."
                }
                "mcpDbDrop" => "Delete the database {subject} from {server}?",
                "mcpDbExport" => "Export the database {subject} on {server}?",
                "mcpDbHolds" => "It holds {figures}.",
                "mcpDbLost" => "All of it is lost, with no way back.",
                "mcpFieldBranch" => "Branch",
                "mcpFieldCommand" => "Command",
                "mcpFieldDir" => "Folder",
                "mcpFieldHost" => "Host",
                "mcpFieldInstall" => "Install command",
                "mcpFieldPkgmgr" => "Package manager",
                "mcpFieldPort" => "Port",
                "mcpFieldPrefix" => "Subdomain prefix",
                "mcpFieldRepo" => "Repository",
                "mcpFieldRuntimes" => "Versions",
                "mcpFieldSpan" => "Ports held",
                "mcpFieldSuffix" => "Subdomain suffix",
                "mcpInstallDefault" => "the package manager's own",
                "mcpLocalRoute" => "{label}, on the server only",
                "mcpModuleInstall" => "Install or reconfigure {subject} on {server}?",
                "mcpModuleUninstall" => "Uninstall {subject} from {server}?",
                "mcpMoves" => "What runs in it stops, then starts again in the new folder",
                "mcpNoChange" => "Nothing changes: the project already reads this way.",
                "mcpNone" => "none",
                "mcpOpen" => "Its addresses open to anyone, without an access key",
                "mcpProcess" => "Process {id}",
                "mcpProcessAdded" => "New process {id}: {cmd}, port {port}",
                "mcpProcessRemoved" => "Process {id} stops and goes",
                "mcpStartsNothing" => "It starts nothing",
                "mcpRemoveBare" => "It leaves the server's list",
                "mcpProjectAdd" => "Declare the project {subject} on {server}?",
                "mcpProjectRemove" => "Remove the project {subject} from {server}?",
                "mcpProjectUpdate" => "Change the project {subject} on {server}?",
                "mcpProtect" => "Its addresses ask for an access key",
                "mcpRebootStops" => "Everything that runs on it stops for a few minutes.",
                "mcpRemoveKeeps" => "The folder {dir} stays on the server.",
                "mcpRemoveStops" => "Its processes stop and its addresses go.",
                "mcpRestarts" => "Restarts with its new command",
                "mcpRouteAdded" => "New address {name} → port {port}",
                "mcpRouteMoved" => "Address {name}: port {from} → {to}",
                "mcpRouteRemoved" => "Address {name} goes",
                "mcpRouteRenamed" => "Address {from} becomes {to}",
                "mcpServerAffix" => "the server's",
                "mcpServerReboot" => "Restart the server {server}?",
                "mcpSet" => "{field}: {value}",
                other => other,
            };

            values
                .iter()
                .fold(template.to_owned(), |text, (name, value)| {
                    text.replace(&format!("{{{name}}}"), value)
                })
        }
    }

    pub(crate) fn project() -> Project {
        serde_json::from_value(json!({
            "name": "shop", "dir": "shop", "path": "/home/dev/projects/shop", "branch": "main",
            "repo": "https://github.com/o/shop.git", "protected": true, "state": "online",
            "processes": [{
                "id": "web", "cmd": "bun dev", "dir": ".", "host": "127.0.0.1", "path": "/home/dev/projects/shop",
                "pkgmgr": "bun", "port": 3000, "state": "online",
                "routes": [{ "label": "web", "port": 3000, "hostname": "shop.example.com" }]
            }]
        }))
        .expect("project")
    }

    fn texts(lines: &[ChangeLine]) -> Vec<String> {
        lines
            .iter()
            .map(|one| {
                if one.under {
                    format!("  {}", one.text)
                } else {
                    one.text.clone()
                }
            })
            .collect()
    }

    fn patch(value: Value) -> ProjectUpdateParamsPatch {
        serde_json::from_value(value).expect("patch")
    }

    #[test]
    fn an_update_says_only_what_differs() {
        let lines = update_lines(
            &English,
            Some(&project()),
            &patch(json!({
                "branch": "next", "boot": true, "protected": true,
                "processes": [{
                    "id": "web", "cmd": "bun start", "host": "127.0.0.1", "pkgmgr": "bun", "port": 3001,
                    "routes": [{ "label": "web", "port": 3001, "subdomain": "shop" }]
                }, {
                    "id": "worker", "cmd": "bun worker", "host": "127.0.0.1", "pkgmgr": "bun", "port": 4000, "routes": []
                }]
            })),
            &WebNames::default(),
        );

        assert_eq!(
            texts(&lines),
            [
                "Branch: main → next",
                "Starts with the server",
                "Process web",
                "  Command: bun dev → bun start",
                "  Port: 3000 → 3001",
                "  Restarts with its new command",
                "  Address shop: port 3000 → 3001",
                "New process worker: bun worker, port 4000",
            ]
        );
    }

    fn server() -> WebNames {
        WebNames {
            domain: "example.com".into(),
            naming: Naming::new("", "dev"),
            previous: None,
        }
    }

    #[test]
    fn a_name_is_said_whole_with_the_affixes_the_agent_adds() {
        let params: ProjectAddParams = serde_json::from_value(json!({
            "name": "blog", "dir": "blog", "protected": true, "naming": { "prefix": "lab" },
            "repo": "https://github.com/o/blog.git",
            "processes": [{ "id": "web", "cmd": "bun dev", "host": "127.0.0.1", "pkgmgr": "bun", "port": 3100,
                "routes": [{ "label": "web", "port": 3100, "subdomain": "blog-dev" }] }]
        }))
        .expect("params");

        assert_eq!(
            texts(&add_lines(&English, &params, &server())),
            [
                "Repository: https://github.com/o/blog.git",
                "Subdomain prefix: lab",
                "New process web: bun dev, port 3100",
                "  New address lab-blog-dev.example.com → port 3100",
            ]
        );
    }

    #[test]
    fn new_affixes_say_which_addresses_they_rename() {
        let lines = |patched: Value| {
            texts(&update_lines(
                &English,
                Some(&project()),
                &patch(patched),
                &server(),
            ))
        };

        assert_eq!(
            lines(json!({ "naming": { "suffix": "qa" } })),
            [
                "Subdomain suffix: the server's → qa",
                "  Address shop.example.com becomes shop-qa.example.com",
            ]
        );
        assert_eq!(
            lines(json!({ "naming": { "suffix": "qa" }, "processes": [{
                "id": "web", "cmd": "bun dev", "dir": ".", "host": "127.0.0.1", "pkgmgr": "bun", "port": 3000,
                "routes": [
                    { "label": "web", "port": 3000, "hostname": "shop.example.com" },
                    { "label": "api", "port": 3001, "subdomain": "api-shop" }
                ]
            }] })),
            [
                "Subdomain suffix: the server's → qa",
                "  Address shop.example.com becomes shop-qa.example.com",
                "Process web",
                "  New address api-shop-qa.example.com → port 3001",
            ]
        );
    }

    #[test]
    fn a_move_and_another_repository_are_said() {
        let lines = update_lines(
            &English,
            Some(&project()),
            &patch(json!({ "dir": "acme/shop", "repo": "https://github.com/acme/shop.git" })),
            &WebNames::default(),
        );

        assert_eq!(
            texts(&lines),
            [
                "Folder: shop → acme/shop",
                "What runs in it stops, then starts again in the new folder",
                "Repository: https://github.com/o/shop.git → https://github.com/acme/shop.git",
            ]
        );
    }

    #[test]
    fn a_clone_sorted_in_a_folder_says_where_it_goes() {
        let params: ProjectAddParams = serde_json::from_value(json!({
            "name": "blog", "dir": "acme/blog", "repo": "https://github.com/o/blog.git", "protected": true, "processes": []
        }))
        .expect("params");

        assert_eq!(
            texts(&add_lines(&English, &params, &WebNames::default())),
            [
                "Repository: https://github.com/o/blog.git",
                "Folder: acme/blog",
                "It starts nothing",
            ]
        );
    }

    #[test]
    fn an_unchanged_patch_says_so() {
        let lines = update_lines(
            &English,
            Some(&project()),
            &patch(json!({ "branch": "main", "protected": true })),
            &WebNames::default(),
        );

        assert_eq!(
            texts(&lines),
            ["Nothing changes: the project already reads this way."]
        );
    }

    #[test]
    fn a_process_left_out_and_a_route_renamed_are_said() {
        let lines = update_lines(
            &English,
            Some(&project()),
            &patch(json!({ "processes": [{
                "id": "web", "cmd": "bun dev", "dir": ".", "host": "127.0.0.1", "pkgmgr": "bun", "port": 3000,
                "routes": [{ "label": "web", "port": 3000, "hostname": "store.example.com" }]
            }] })),
            &WebNames::default(),
        );

        assert_eq!(
            texts(&lines),
            [
                "Process web",
                "  Address shop.example.com goes",
                "  New address store.example.com → port 3000",
            ]
        );
        assert_eq!(
            texts(&update_lines(
                &English,
                Some(&project()),
                &patch(json!({ "processes": [] })),
                &WebNames::default(),
            )),
            ["Process web stops and goes", "It starts nothing"]
        );
    }

    #[test]
    fn a_new_project_lists_its_source_processes_and_openness() {
        let params: ProjectAddParams = serde_json::from_value(json!({
            "name": "blog", "dir": "blog", "repo": "https://github.com/o/blog.git", "branch": "main",
            "processes": [{ "id": "web", "cmd": "bun dev", "host": "127.0.0.1", "pkgmgr": "bun", "port": 3100,
                "routes": [{ "label": "web", "port": 3100 }] }]
        }))
        .expect("params");

        assert_eq!(
            texts(&add_lines(&English, &params, &WebNames::default())),
            [
                "Repository: https://github.com/o/blog.git (main)",
                "New process web: bun dev, port 3100",
                "  New address web, on the server only → port 3100",
                "Its addresses open to anyone, without an access key",
            ]
        );
    }

    #[test]
    fn a_project_that_starts_nothing_says_so_when_added_emptied_and_removed() {
        let added = serde_json::from_value::<ProjectAddParams>(serde_json::json!({
            "name": "kit", "dir": "kit", "repo": "https://github.com/o/kit.git", "processes": [],
        }))
        .unwrap_or_else(|error| panic!("{error}"));
        let emptied = serde_json::from_value::<ProjectUpdateParamsPatch>(
            serde_json::json!({ "processes": [] }),
        )
        .unwrap_or_else(|error| panic!("{error}"));
        let bare = Project {
            processes: Vec::new(),
            ..project()
        };

        assert_eq!(
            texts(&add_lines(&English, &added, &WebNames::default())),
            [
                "Repository: https://github.com/o/kit.git",
                "It starts nothing"
            ]
        );
        assert_eq!(
            texts(&update_lines(
                &English,
                Some(&project()),
                &emptied,
                &WebNames::default()
            ))
            .last()
            .map(String::as_str),
            Some("It starts nothing")
        );
        assert_eq!(
            texts(&update_lines(
                &English,
                Some(&bare),
                &emptied,
                &WebNames::default()
            )),
            ["Nothing changes: the project already reads this way."]
        );
        assert_eq!(
            texts(&remove_lines(&English, Some(&bare)))[0],
            "It leaves the server's list"
        );
    }

    #[test]
    fn a_removal_says_the_folder_stays() {
        assert_eq!(
            texts(&remove_lines(&English, Some(&project()))),
            [
                "Its processes stop and its addresses go.",
                "The folder /home/dev/projects/shop stays on the server.",
            ]
        );
    }

    #[test]
    fn modules_use_the_catalogue_names_when_known() {
        let config: ModuleConfig =
            serde_json::from_value(json!({ "db.postgres": { "version": 17, "name": "shop" } }))
                .expect("config");

        assert_eq!(
            texts(&module_lines(
                &English,
                &["db.postgres".into()],
                &config,
                &[]
            )),
            ["db.postgres", "  name: shop", "  version: 17"]
        );
        assert_eq!(
            module_subject(&["db.postgres".into(), "x".into()], &[]),
            "db.postgres, x"
        );
    }

    #[test]
    fn the_detail_indents_lines_under_their_heading() {
        let lines = vec![line("Process web".into()), under("Port: 1 → 2".into())];

        assert_eq!(
            detail_text(&lines, "Asked."),
            "•  Process web\n    Port: 1 → 2\n\nAsked."
        );
    }
}
