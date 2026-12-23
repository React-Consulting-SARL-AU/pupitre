use std::path::{Path, PathBuf};

use contract::naming::Naming;
use contract::schema::{ProjectAddParams, ProjectUpdateParams};
use contract::{Process, ProcessState, Project, ProjectState, Route};
use serde_json::{Value, json};

use super::{Answer, Demo, Refused};
use crate::demo::events::{line, pause};
use crate::views::install::managed::CLOUDFLARE_EXPOSURE;
use crate::views::project::dns::{DEMO_TUNNEL, DEMO_ZONE};

const PROJECTS_ROOT: &str = "/home/dev/projects";
const PROJECTS_FOLDER: &str = "projects";

const PATCH: &str = "diff --git a/src/routes/invoices.ts b/src/routes/invoices.ts
index 3b18e51..a9c1f02 100644
--- a/src/routes/invoices.ts
+++ b/src/routes/invoices.ts
@@ -12,9 +12,12 @@ export const invoices = new Elysia({ prefix: \"/invoices\" })
   .get(\"/\", async ({ query }) => {
-    const page = Number(query.page ?? 1);
+    const page = Math.max(1, Number(query.page ?? 1));
+    const size = Math.min(100, Number(query.size ?? 25));

-    return db.invoice.findMany({ skip: (page - 1) * 25, take: 25 });
+    return db.invoice.findMany({
+      skip: (page - 1) * size,
+      take: size,
+    });
   })
   .get(\"/:id\", ({ params }) => db.invoice.findUnique({ where: { id: params.id } }))
";

fn refused(code: &'static str, message: String, fix: Option<&str>) -> Answer {
    Err(Refused {
        code,
        message,
        fix: fix.map(str::to_owned),
    })
}

fn trace(state: &Path, server: &str, name: &str) -> PathBuf {
    state.join(server).join(format!("project__{name}.json"))
}

fn gone(state: &Path, server: &str, name: &str) -> PathBuf {
    state.join(server).join(format!("project__{name}.removed"))
}

fn keep(demo: &Demo, project: &Project) {
    let _ = std::fs::create_dir_all(demo.state.join(demo.server));
    let _ = std::fs::remove_file(gone(demo.state, demo.server, &project.name));
    let _ = std::fs::write(
        trace(demo.state, demo.server, &project.name),
        json!(project).to_string(),
    );
}

fn kept(state: &Path, server: &str, name: &str) -> Option<Project> {
    let text = std::fs::read_to_string(trace(state, server, name)).ok()?;

    serde_json::from_str(&text).ok()
}

/// The projects as this demo's gestures left them: the recording's, edited or removed, then the added ones.
pub fn declared(state: &Path, server: &str, recorded: &[Project]) -> Vec<Project> {
    let mut projects: Vec<Project> = recorded
        .iter()
        .filter(|project| !gone(state, server, &project.name).exists())
        .map(|project| kept(state, server, &project.name).unwrap_or_else(|| project.clone()))
        .collect();
    let added = std::fs::read_dir(state.join(server))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let file = entry.file_name().to_string_lossy().into_owned();
            let name = file
                .strip_prefix("project__")?
                .strip_suffix(".json")?
                .to_owned();

            (!recorded.iter().any(|project| project.name == name))
                .then(|| kept(state, server, &name))
                .flatten()
        });

    projects.extend(added);
    projects
}

fn recorded(demo: &Demo, name: &str) -> Option<Project> {
    declared(demo.state, demo.server, &demo.recording.snapshot.projects)
        .into_iter()
        .find(|project| project.name == name)
}

fn not_found(name: &str) -> Answer {
    refused("project_not_found", format!("no project {name}"), None)
}

fn working_tree(demo: &Demo, name: &str) -> Answer {
    let Some(git) = demo.recording.git.get(name) else {
        return not_found(name);
    };

    let files = if git.changed > 0 {
        json!([
            { "path": "src/routes/invoices.ts", "code": "M ", "stage": "staged", "added": 7, "removed": 2, "binary": false },
            { "path": "docs/pagination.md", "code": "??", "stage": "untracked", "added": 18, "removed": 0, "binary": false }
        ])
    } else {
        json!([])
    };

    Ok(json!({
        "repo": git.repo,
        "root": git.root,
        "branch": git.current,
        "upstream": git.upstream,
        "ahead": git.ahead,
        "behind": git.behind,
        "files": files,
    }))
}

fn diff(path: &str) -> Answer {
    let patch = if path == "src/routes/invoices.ts" {
        PATCH.to_owned()
    } else {
        format!(
            "diff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,3 @@\n+# Pagination\n+\n+Pages hold 25 invoices unless `size` asks for up to 100.\n"
        )
    };

    Ok(json!({ "path": path, "patch": patch, "binary": false, "problem": "" }))
}

fn env(demo: &Demo, name: &str, force: bool) -> Answer {
    let Some(project) = recorded(demo, name) else {
        return not_found(name);
    };
    let path = format!("{}/.env.local", project.path);

    if project.repo.is_none() {
        return Ok(json!({ "path": path, "keys": [], "template": false, "written": false }));
    }

    Ok(json!({
        "path": path,
        "keys": ["DATABASE_URL", "REDIS_URL", "SESSION_SECRET", "STRIPE_KEY", "SENTRY_DSN", "PUBLIC_URL"],
        "template": true,
        "written": force,
    }))
}

fn process_of(
    project: &Project,
    patch: &contract::schema::ProjectUpdateParamsPatchProcessesItem,
    naming: &Naming,
) -> Process {
    let before = project.processes.iter().find(|held| held.id == patch.id);
    let dir = patch.dir.clone().unwrap_or_else(|| ".".to_owned());

    Process {
        cmd: patch.cmd.clone(),
        path: if dir == "." {
            project.path.clone()
        } else {
            format!("{}/{dir}", project.path)
        },
        dir,
        env_changed: None,
        held_by: None,
        host: patch.host.clone(),
        id: patch.id.clone(),
        install: patch.install.clone().filter(|install| !install.is_empty()),
        pid: before.and_then(|held| held.pid),
        pkgmgr: patch.pkgmgr,
        port: patch.port,
        port_span: patch.port_span,
        protected: patch.protected,
        ram_mb: before.and_then(|held| held.ram_mb),
        routes: patch
            .routes
            .iter()
            .map(|route| Route {
                hostname: route.hostname.clone().or_else(|| {
                    route
                        .subdomain
                        .as_ref()
                        .map(|subdomain| named(naming, subdomain))
                }),
                label: route.label.clone(),
                port: route.port,
            })
            .collect(),
        state: before.map_or(ProcessState::Stopped, |held| held.state),
        uptime_s: before.and_then(|held| held.uptime_s),
        url: None,
    }
}

/// The demo server has no affixes of its own.
fn affixes_of(project: &Project) -> Naming {
    Naming::of(project.naming.as_ref())
}

fn named(naming: &Naming, subdomain: &str) -> String {
    let name = naming.affixed(subdomain).unwrap_or(subdomain.to_owned());

    format!("{name}.{DEMO_ZONE}")
}

fn rename(project: &mut Project, previous: &Naming) {
    let naming = affixes_of(project);
    let under = format!(".{DEMO_ZONE}");

    for hostname in project
        .processes
        .iter_mut()
        .flat_map(|process| &mut process.routes)
        .filter_map(|route| route.hostname.as_mut())
    {
        if let Some(name) = hostname.strip_suffix(&under) {
            *hostname = named(&naming, &previous.bare(name));
        }
    }
}

fn update(demo: &Demo, params: &Value) -> Answer {
    let Ok(params) = serde_json::from_value::<ProjectUpdateParams>(params.clone()) else {
        return refused("bad_request", "unreadable project.update".to_owned(), None);
    };
    let Some(mut project) = recorded(demo, &params.name) else {
        return not_found(&params.name);
    };
    let patch = params.patch;

    if let Some(processes) = &patch.processes {
        // A patch that carries `naming` composes the names bare, and puts the affixes on just after.
        let naming = match patch.naming {
            Some(_) => Naming::default(),
            None => affixes_of(&project),
        };

        project.processes = processes
            .iter()
            .map(|item| process_of(&project, item, &naming))
            .collect();
    }

    if let Some(naming) = patch.naming {
        let previous = affixes_of(&project);

        project.naming = (!Naming::of(Some(&naming)).is_empty()).then_some(naming);
        rename(&mut project, &previous);
    }

    if let Some(dir) = patch.dir {
        let path = format!("{PROJECTS_ROOT}/{dir}");

        for process in &mut project.processes {
            process.path = process.path.replacen(&project.path, &path, 1);
        }

        project.dir = dir;
        project.path = path;
    }

    project.repo = patch.repo.or(project.repo);
    project.branch = patch.branch.or(project.branch);
    project.boot = patch.boot.or(project.boot);
    project.runtimes = patch.runtimes.or(project.runtimes);
    project.protected = patch.protected.or(project.protected);

    keep(demo, &project);

    Ok(json!(project))
}

fn add(demo: &Demo, params: &Value) -> Answer {
    let Ok(params) = serde_json::from_value::<ProjectAddParams>(params.clone()) else {
        return refused("bad_request", "unreadable project.add".to_owned(), None);
    };

    if recorded(demo, &params.name).is_some() {
        return refused(
            "bad_request",
            format!("a project named {} is already declared", params.name),
            Some("Pick another name, or open the declared project."),
        );
    }

    let path = format!("{PROJECTS_ROOT}/{}", params.dir);
    let naming = Naming::of(params.naming.as_ref());
    let processes: Vec<Process> = params
        .processes
        .iter()
        .map(|item| Process {
            cmd: item.cmd.clone(),
            dir: item.dir.clone().unwrap_or_else(|| ".".to_owned()),
            env_changed: None,
            held_by: None,
            host: item.host.clone(),
            id: item.id.clone(),
            install: item.install.clone(),
            path: path.clone(),
            pid: None,
            pkgmgr: item.pkgmgr,
            port: item.port,
            port_span: item.port_span,
            protected: item.protected,
            ram_mb: None,
            routes: item
                .routes
                .iter()
                .map(|route| Route {
                    hostname: route
                        .subdomain
                        .as_ref()
                        .map(|subdomain| named(&naming, subdomain)),
                    label: route.label.clone(),
                    port: route.port,
                })
                .collect(),
            state: ProcessState::Stopped,
            uptime_s: None,
            url: None,
        })
        .collect();
    let project = Project {
        boot: params.boot,
        branch: params.branch,
        dir: params.dir,
        name: params.name,
        naming: params.naming,
        path,
        processes,
        protected: params.protected.or(Some(true)),
        repo: params.repo,
        runtimes: params.runtimes,
        state: ProjectState::Stopped,
        url: None,
    };

    keep(demo, &project);

    Ok(json!(project))
}

fn remove(demo: &Demo, name: &str) -> Answer {
    let Some(project) = recorded(demo, name) else {
        return not_found(name);
    };

    let _ = std::fs::remove_file(trace(demo.state, demo.server, name));

    if demo
        .recording
        .snapshot
        .projects
        .iter()
        .any(|held| held.name == name)
    {
        let _ = std::fs::write(gone(demo.state, demo.server, name), "");
    }

    Ok(json!({ "name": project.name, "dir": project.dir }))
}

/// A clone said as git says it, paced like one.
fn pull(demo: &Demo, name: &str) -> Answer {
    let Some(project) = recorded(demo, name) else {
        return not_found(name);
    };

    if let Some(repo) = &project.repo {
        for said in [
            format!("Cloning into '{}'...", project.path),
            format!("remote: Enumerating objects: 1284, done. ({repo})"),
            "Receiving objects: 100% (1284/1284), 2.31 MiB | 8.40 MiB/s, done.".to_owned(),
            "Resolving deltas: 100% (611/611), done.".to_owned(),
        ] {
            pause(demo.events, 450);
            line(demo.events, &said);
        }
    }

    Ok(json!({ "pulled": project.repo.is_some(), "state": "stopped" }))
}

fn install(demo: &Demo, name: &str) -> Answer {
    let Some(project) = recorded(demo, name) else {
        return not_found(name);
    };
    let installed: Vec<Value> = project
        .processes
        .iter()
        .map(|process| {
            let command = process
                .install
                .clone()
                .unwrap_or_else(|| format!("{} install", process.pkgmgr.as_str()));

            for said in [
                format!("$ {command}"),
                "Resolving dependencies".to_owned(),
                "Saved lockfile".to_owned(),
                "412 packages installed [3.84s]".to_owned(),
            ] {
                pause(demo.events, 500);
                line(demo.events, &said);
            }

            json!({ "process": process.id, "command": command })
        })
        .collect();

    Ok(json!({ "done": true, "installed": installed }))
}

/// The routes the tunnel serves: every published name of every declared project.
fn tunnel(demo: &Demo) -> Answer {
    let routes: Vec<Value> = declared(demo.state, demo.server, &demo.recording.snapshot.projects)
        .iter()
        .flat_map(|project| {
            project.processes.iter().flat_map(move |process| {
                process.routes.iter().filter_map(move |route| {
                    Some(json!({
                        "hostname": route.hostname.clone()?,
                        "service": format!("http://127.0.0.1:{}", route.port),
                        "project": project.name,
                        "protected": project.protected != Some(false),
                    }))
                })
            })
        })
        .collect();

    pause(demo.events, 600);

    Ok(json!({
        "installed": true,
        "provider": "cloudflare",
        "routes": routes,
        "state": "running",
    }))
}

/// What a fresh clone of a Bun site reads as: one process, its own port. A component kit has nothing to start.
fn detect(params: &Value) -> Answer {
    let source = params["repo"]
        .as_str()
        .or_else(|| params["dir"].as_str())
        .unwrap_or_default();

    if source.contains("missing") {
        return refused(
            "bad_request",
            format!("git clone {source}: repository not found"),
            Some("Check the address, or connect the account that can read it."),
        );
    }

    if source.contains("kit") {
        return Ok(json!({
            "processes": [{ "id": "kit", "dir": ".", "pkgmgr": "bun", "cmd": "" }]
        }));
    }

    Ok(json!({
        "processes": [{
            "id": "web",
            "dir": ".",
            "pkgmgr": "bun",
            "cmd": "bun run dev --port 3000",
            "port_hint": 3000,
        }]
    }))
}

fn folders(demo: &Demo, path: &str) -> Answer {
    let inside = path
        .strip_prefix(PROJECTS_FOLDER)
        .map(|rest| rest.trim_start_matches('/'));

    let names: &[&str] = match inside {
        Some("") => &[
            "flyleaf",
            "intranet",
            "billing-worker",
            "vite-starter",
            "sandbox",
        ],
        Some("flyleaf") => &["api", "site"],
        Some(_) => &[],
        None => return refused("not_found", format!("{path}: no such folder"), None),
    };

    // A folder made from the browser lands in the files area's home: it is listed beside the recorded ones.
    let made = std::fs::read_dir(demo.state.join(demo.server).join("home").join(path))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned());
    let mut listed: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();

    for name in made {
        if !listed.contains(&name) {
            listed.push(name);
        }
    }

    let entries: Vec<Value> = listed
        .iter()
        .map(|name| {
            json!({ "name": name, "kind": "dir", "mode": "drwxr-xr-x", "modified_at": "2026-11-20T09:12:00Z", "size_bytes": 4096 })
        })
        .collect();

    Ok(json!({ "path": path, "entries": entries, "truncated": false }))
}

pub fn answer(demo: &Demo, cmd: &str, params: &Value) -> Option<Answer> {
    let name = params["name"].as_str().unwrap_or_default();

    Some(match cmd {
        "project.working_tree" => working_tree(demo, name),
        "project.diff" => diff(params["path"].as_str().unwrap_or_default()),
        "project.env" => env(demo, name, params["force"] == true),
        "project.checkout" => Ok(json!({ "branch": params["branch"] })),
        "project.update" => update(demo, params),
        "project.remove" => remove(demo, name),
        "project.detect" => detect(params),
        "project.add" => add(demo, params),
        "project.pull" => pull(demo, name),
        "project.install" => install(demo, name),
        "project.url" => address(demo, name),
        "tunnel.status" | "tunnel.sync" => tunnel(demo),
        "module.config" if params["id"] == CLOUDFLARE_EXPOSURE => Ok(json!({
            "id": CLOUDFLARE_EXPOSURE,
            "values": { "tunnel_id": DEMO_TUNNEL, "domain": DEMO_ZONE },
            "secrets": ["tunnel_secret"],
        })),
        "completions" => Ok(json!({
            "command": "", "path": "", "paths": [], "projects": [], "root": PROJECTS_ROOT, "sub": [],
        })),
        "fs.list"
            if params["path"]
                .as_str()
                .is_some_and(|path| path.starts_with(PROJECTS_FOLDER)) =>
        {
            folders(demo, params["path"].as_str().unwrap_or_default())
        }
        _ => return None,
    })
}

/// The first published name when there is one, the main port on the server otherwise.
fn address(demo: &Demo, name: &str) -> Answer {
    let Some(project) = recorded(demo, name) else {
        return not_found(name);
    };
    let published = project
        .processes
        .iter()
        .flat_map(|process| &process.routes)
        .find_map(|route| route.hostname.clone());
    let url = published.map_or_else(
        || {
            format!(
                "http://127.0.0.1:{}",
                project.processes.first().map_or(0, |process| process.port)
            )
        },
        |hostname| format!("https://{hostname}"),
    );

    Ok(json!({ "url": url }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::agent::recording;
    use crate::demo::events::Silent;

    fn demo<'a>(
        recording: &'a crate::demo::agent::Recording,
        state: &'a std::path::Path,
    ) -> Demo<'a> {
        Demo {
            server: "demo-atelier",
            recording,
            state,
            events: &Silent,
        }
    }

    fn answered(answer: Option<Answer>) -> Value {
        match answer {
            Some(Ok(value)) => value,
            Some(Err(refused)) => panic!("refused: {}", refused.message),
            None => panic!("not answered"),
        }
    }

    #[test]
    fn the_project_commands_answer_as_the_contract_says() {
        let recording = recording("demo-atelier").unwrap_or_else(|| panic!("no recording"));
        let state = std::env::temp_dir();
        let demo = demo(&recording, &state);

        let tree: contract::schema::ProjectWorkingTreeResult =
            serde_json::from_value(answered(answer(
                &demo,
                "project.working_tree",
                &json!({ "name": "flyleaf-api" }),
            )))
            .unwrap_or_else(|error| panic!("{error}"));
        let diff: contract::schema::ProjectDiffResult = serde_json::from_value(answered(answer(
            &demo,
            "project.diff",
            &json!({ "name": "flyleaf-api", "path": "src/routes/invoices.ts" }),
        )))
        .unwrap_or_else(|error| panic!("{error}"));
        let env: contract::schema::ProjectEnvResult = serde_json::from_value(answered(answer(
            &demo,
            "project.env",
            &json!({ "name": "flyleaf-api" }),
        )))
        .unwrap_or_else(|error| panic!("{error}"));
        let listed: contract::schema::FsListResult = serde_json::from_value(answered(answer(
            &demo,
            "fs.list",
            &json!({ "path": "projects/flyleaf" }),
        )))
        .unwrap_or_else(|error| panic!("{error}"));

        assert_eq!(tree.files.len(), 2);
        assert!(diff.patch.contains("@@ -12,9 +12,12 @@"));
        assert!(env.template && env.keys.len() > 4);
        assert_eq!(listed.entries.len(), 2);
        assert!(answer(&demo, "fs.list", &json!({ "path": ".ssh" })).is_none());
    }

    #[test]
    fn an_update_returns_the_project_as_patched() {
        let recording = recording("demo-atelier").unwrap_or_else(|| panic!("no recording"));
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let demo = demo(&recording, folder.path());
        let project = recorded(&demo, "flyleaf-api").unwrap_or_else(|| panic!("no project"));
        let processes = crate::views::project::processes::process_patches(
            &crate::views::project::processes::processes_from_project(&project.processes),
            true,
        );
        let updated: contract::schema::ProjectAddResult = serde_json::from_value(answered(answer(
            &demo,
            "project.update",
            &json!({ "name": "flyleaf-api", "patch": { "processes": processes, "boot": true, "repo": "git@gitlab.com:flyleaf/api.git", "dir": "clients/api" } }),
        )))
        .unwrap_or_else(|error| panic!("{error}"));

        assert_eq!(updated.boot, Some(true));
        assert_eq!(
            updated.repo.as_deref(),
            Some("git@gitlab.com:flyleaf/api.git")
        );
        assert_eq!(updated.dir, "clients/api");
        assert_eq!(updated.path, "/home/dev/projects/clients/api");
        assert_eq!(updated.processes[0].path, updated.path);
        assert_eq!(updated.processes[0].routes, project.processes[0].routes);
        assert_eq!(
            recorded(&demo, "flyleaf-api").and_then(|project| project.boot),
            Some(true),
            "the edit stays for the next read"
        );
    }

    #[test]
    fn affixes_go_around_new_names_and_rename_the_ones_in_place() {
        let recording = recording("demo-atelier").unwrap_or_else(|| panic!("no recording"));
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let demo = demo(&recording, folder.path());
        let hostname = |answer: &Value| answer["processes"][0]["routes"][0]["hostname"].clone();
        let added = answered(answer(
            &demo,
            "project.add",
            &json!({
                "name": "shop", "dir": "shop", "naming": { "suffix": "dev" },
                "processes": [{
                    "id": "web", "pkgmgr": "bun", "host": "127.0.0.1", "cmd": "bun dev", "port": 3300,
                    "routes": [{ "label": "web", "port": 3300, "subdomain": "shop" }],
                }],
            }),
        ));

        assert_eq!(hostname(&added), "shop-dev.atelier.example");

        let renamed = answered(answer(
            &demo,
            "project.update",
            &json!({ "name": "shop", "patch": { "naming": { "prefix": "qa", "suffix": "" } } }),
        ));

        assert_eq!(hostname(&renamed), "qa-shop.atelier.example");
    }

    #[test]
    fn an_added_project_is_declared_published_and_removed_by_the_demo() {
        let recording = recording("demo-atelier").unwrap_or_else(|| panic!("no recording"));
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let demo = demo(&recording, folder.path());
        let params = json!({
            "name": "shop", "dir": "shop", "repo": "https://github.com/flyleaf/shop.git",
            "processes": [{
                "id": "web", "pkgmgr": "bun", "host": "127.0.0.1", "cmd": "bun run dev --port 3300", "port": 3300,
                "routes": [{ "label": "web", "port": 3300, "subdomain": "shop" }],
            }],
        });

        answered(answer(&demo, "project.add", &params));

        let held = declared(folder.path(), "demo-atelier", &recording.snapshot.projects);
        let synced: contract::schema::TunnelSyncResult =
            serde_json::from_value(answered(answer(&demo, "tunnel.sync", &json!({}))))
                .unwrap_or_else(|error| panic!("{error}"));
        let exposure = answered(answer(
            &demo,
            "module.config",
            &json!({ "id": "exposure.cloudflare" }),
        ));

        assert_eq!(held.len(), recording.snapshot.projects.len() + 1);
        assert!(
            synced
                .routes
                .iter()
                .any(|route| route.hostname == "shop.atelier.example")
        );
        assert_eq!(exposure["values"]["domain"], DEMO_ZONE);
        assert_eq!(
            answered(answer(&demo, "project.url", &json!({ "name": "shop" })))["url"],
            "https://shop.atelier.example"
        );
        assert!(answer(&demo, "project.add", &params).is_some_and(|said| said.is_err()));

        answered(answer(&demo, "project.remove", &json!({ "name": "shop" })));
        answered(answer(
            &demo,
            "project.remove",
            &json!({ "name": "vite-starter" }),
        ));

        assert_eq!(
            declared(folder.path(), "demo-atelier", &recording.snapshot.projects).len(),
            recording.snapshot.projects.len() - 1
        );
    }

    #[test]
    fn a_folder_made_from_the_browser_is_listed() {
        let recording = recording("demo-atelier").unwrap_or_else(|| panic!("no recording"));
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let demo = demo(&recording, folder.path());

        std::fs::create_dir_all(folder.path().join("demo-atelier/home/projects/new-site"))
            .unwrap_or_else(|error| panic!("{error}"));

        let listed = answered(answer(&demo, "fs.list", &json!({ "path": "projects" })));
        let names: Vec<&str> = listed["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| entry["name"].as_str())
            .collect();

        assert!(
            names.contains(&"flyleaf") && names.contains(&"new-site"),
            "{names:?}"
        );
    }
}
