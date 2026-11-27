use contract::schema::{ProjectAddParams, ProjectUpdateParams};
use contract::{Process, ProcessState, Project, ProjectState, Route};
use serde_json::{Value, json};

use super::{Answer, Demo, Refused};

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

fn recorded(demo: &Demo, name: &str) -> Option<Project> {
    demo.recording
        .snapshot
        .projects
        .iter()
        .find(|project| project.name == name)
        .cloned()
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
                        .map(|subdomain| format!("{subdomain}.atelier.example"))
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

fn update(demo: &Demo, params: &Value) -> Answer {
    let Ok(params) = serde_json::from_value::<ProjectUpdateParams>(params.clone()) else {
        return refused("bad_request", "unreadable project.update".to_owned(), None);
    };
    let Some(mut project) = recorded(demo, &params.name) else {
        return not_found(&params.name);
    };
    let patch = params.patch;

    if let Some(processes) = &patch.processes {
        project.processes = processes
            .iter()
            .map(|item| process_of(&project, item))
            .collect();
    }

    project.branch = patch.branch.or(project.branch);
    project.boot = patch.boot.or(project.boot);
    project.runtimes = patch.runtimes.or(project.runtimes);
    project.protected = patch.protected.or(project.protected);

    Ok(json!(project))
}

fn add(params: &Value) -> Answer {
    let Ok(params) = serde_json::from_value::<ProjectAddParams>(params.clone()) else {
        return refused("bad_request", "unreadable project.add".to_owned(), None);
    };
    let path = format!("{PROJECTS_ROOT}/{}", params.dir);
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
                        .map(|subdomain| format!("{subdomain}.atelier.example")),
                    label: route.label.clone(),
                    port: route.port,
                })
                .collect(),
            state: ProcessState::Stopped,
            uptime_s: None,
            url: None,
        })
        .collect();

    Ok(json!({
        "name": params.name,
        "dir": params.dir,
        "path": path,
        "repo": params.repo,
        "branch": params.branch,
        "boot": params.boot,
        "protected": params.protected,
        "processes": processes,
        "state": ProjectState::Stopped,
    }))
}

/// What a fresh clone of a Bun site reads as: one process, its own port.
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

fn folders(path: &str) -> Answer {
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

    let entries: Vec<Value> = names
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
        "project.remove" => match recorded(demo, name) {
            Some(project) => Ok(json!({ "name": project.name, "dir": project.dir })),
            None => not_found(name),
        },
        "project.detect" => detect(params),
        "project.add" => add(params),
        "project.pull" => Ok(json!({ "pulled": true, "state": "stopped" })),
        "project.install" => Ok(json!({
            "done": true,
            "installed": [{ "process": "web", "command": "bun install" }],
        })),
        "project.url" => Ok(json!({ "url": format!("http://127.0.0.1:3000 ({name})") })),
        "completions" => Ok(json!({
            "command": "", "path": "", "paths": [], "projects": [], "root": PROJECTS_ROOT, "sub": [],
        })),
        "fs.list"
            if params["path"]
                .as_str()
                .is_some_and(|path| path.starts_with(PROJECTS_FOLDER)) =>
        {
            folders(params["path"].as_str().unwrap_or_default())
        }
        _ => return None,
    })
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
        let state = std::env::temp_dir();
        let demo = demo(&recording, &state);
        let project = recorded(&demo, "flyleaf-api").unwrap_or_else(|| panic!("no project"));
        let processes = crate::views::project::processes::process_patches(
            &crate::views::project::processes::processes_from_project(&project.processes),
            true,
        );
        let updated: contract::schema::ProjectAddResult = serde_json::from_value(answered(answer(
            &demo,
            "project.update",
            &json!({ "name": "flyleaf-api", "patch": { "processes": processes, "boot": true } }),
        )))
        .unwrap_or_else(|error| panic!("{error}"));

        assert_eq!(updated.boot, Some(true));
        assert_eq!(updated.processes[0].routes, project.processes[0].routes);
    }
}
