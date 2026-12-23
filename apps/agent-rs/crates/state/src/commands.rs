use std::collections::BTreeMap;
use std::sync::Arc;

use contract::{Diag, DoctorCheck, FileRead, Process, ProcessInstall, ProjectCheckout, ProjectInstall, Session};
use i18n::t;
use protocol::{Context, Fields, Server};
use registry::{LOOPBACK, Naming, ROOT_DIR, RouteRequest};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::{ProcessRequest, Reader, UpdatePatch, chunk_file};

#[derive(Serialize)]
struct ListResult {
    projects: Vec<contract::Project>,
}

#[derive(Serialize)]
struct RemoveResult {
    name: String,
    dir: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    warnings: Vec<String>,
}

#[derive(Serialize)]
struct LogsResult {
    lines: Vec<String>,
}

#[derive(Serialize)]
struct UrlResult {
    url: String,
}

#[derive(Serialize)]
struct SecretResult {
    key: String,
}

#[derive(Serialize)]
struct DoneResult {
    done: bool,
}

#[derive(Serialize)]
struct SessionsResult {
    sessions: Vec<Session>,
}

#[derive(Serialize)]
struct KilledResult {
    killed: i64,
}

#[derive(Serialize)]
struct ProcessesResult {
    processes: Vec<Process>,
}

#[derive(Serialize)]
struct DoctorResult {
    checks: Vec<DoctorCheck>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RouteParams {
    label: String,
    port: i64,
    subdomain: String,
    hostname: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ProcessParams {
    id: String,
    dir: String,
    pkgmgr: String,
    host: String,
    port: i64,
    port_span: i64,
    cmd: String,
    install: String,
    routes: Vec<RouteParams>,
    protected: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct NamingParams {
    prefix: String,
    suffix: String,
}

impl From<NamingParams> for Naming {
    fn from(params: NamingParams) -> Naming {
        Naming::new(&params.prefix, &params.suffix)
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct AddParams {
    name: String,
    dir: String,
    repo: String,
    branch: String,
    boot: bool,
    runtimes: Option<BTreeMap<String, String>>,
    protected: Option<bool>,
    naming: Option<NamingParams>,
    processes: Vec<ProcessParams>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct PatchParams {
    repo: Option<String>,
    dir: Option<String>,
    branch: Option<String>,
    boot: Option<bool>,
    runtimes: Option<BTreeMap<String, String>>,
    protected: Option<bool>,
    naming: Option<NamingParams>,
    processes: Option<Vec<ProcessParams>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct UpdateParams {
    name: String,
    patch: PatchParams,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Params {
    id: String,
    key: String,
    name: String,
    process: String,
    lines: i64,
    follow: bool,
    path: String,
    to: String,
    hash: bool,
    content: String,
    sha256: String,
    recursive: bool,
    repo: String,
    dir: String,
    branch: String,
    kind: String,
    project: String,
    pid: i64,
    force: bool,
}

fn processes(requests: Vec<ProcessParams>) -> Vec<ProcessRequest> {
    requests
        .into_iter()
        .map(|request| ProcessRequest {
            id: request.id,
            dir: if request.dir.is_empty() { ROOT_DIR.to_string() } else { request.dir },
            pkgmgr: request.pkgmgr,
            host: if request.host.is_empty() { LOOPBACK.to_string() } else { request.host },
            port: request.port,
            port_span: request.port_span.max(1),
            cmd: request.cmd,
            install: request.install,
            routes: request
                .routes
                .into_iter()
                .map(|route| RouteRequest { label: route.label, port: route.port, subdomain: route.subdomain, hostname: route.hostname })
                .collect(),
            protected: request.protected,
        })
        .collect()
}

fn decode<T: DeserializeOwned>(raw: &str) -> Result<T, protocol::Error> {
    gocompat::json::unmarshal(raw.as_bytes())
        .map_err(|error| protocol::Error::bad_request(t!("command.params.unreadable", error.to_string())))
}

fn line(ctx: &Context) -> impl FnMut(&str) + '_ {
    |line: &str| ctx.emit("log", Fields::new().with("line", line))
}

fn handle<T: Serialize, P: DeserializeOwned>(
    server: &mut Server,
    cmd: &str,
    reader: &Arc<Reader>,
    run: impl Fn(&Reader, &Context, P) -> crate::Result<T> + Send + Sync + 'static,
) {
    let reader = reader.clone();

    server.register(cmd, move |ctx, raw| run(&reader, ctx, decode(raw)?).map_err(modules::refusal));
}

pub fn register_commands(server: &mut Server, reader: Arc<Reader>) {
    let reader = &reader;

    handle(server, "snapshot", reader, |reader, _, _: Params| Ok(reader.snapshot()));
    handle(server, "status", reader, |reader, _, _: Params| Ok(reader.status()));
    handle(server, "service.status", reader, |reader, _, params: Params| reader.service_status(&params.id));

    handle(server, "service.secret", reader, |reader, ctx, params: Params| {
        let value = reader.service_secret(&params.id, &params.key)?;

        ctx.emit("secret", Fields::new().with("key", &params.key).with("value", &value));

        Ok(SecretResult { key: params.key })
    });

    handle(server, "service.start", reader, |reader, _, params: Params| reader.start_service(&params.id));
    handle(server, "service.stop", reader, |reader, _, params: Params| reader.stop_service(&params.id));
    handle(server, "service.restart", reader, |reader, _, params: Params| reader.restart_service(&params.id));

    handle(server, "service.logs", reader, |reader, ctx, params: Params| {
        if !params.follow {
            return Ok(LogsResult { lines: reader.service_logs(&params.id, params.lines)? });
        }

        reader.follow_service(ctx.channel(), &params.id, params.lines, &mut line(ctx))?;

        Ok(LogsResult { lines: Vec::new() })
    });

    handle(server, "completions", reader, |reader, _, params: Params| reader.completions(&params.path));
    handle(server, "project.list", reader, |reader, _, _: Params| Ok(ListResult { projects: reader.declared_projects()? }));

    handle(server, "project.add", reader, |reader, _, params: AddParams| {
        let project = registry::Project {
            name: params.name,
            dir: params.dir,
            repo: params.repo,
            branch: params.branch,
            boot: params.boot,
            runtimes: params.runtimes,
            protected: params.protected.unwrap_or(true),
            naming: params.naming.map(Naming::from),
            ..registry::Project::default()
        };

        reader.add(project, &processes(params.processes))
    });

    handle(server, "project.update", reader, |reader, _, params: UpdateParams| {
        let patch = UpdatePatch {
            repo: params.patch.repo,
            dir: params.patch.dir,
            branch: params.patch.branch,
            boot: params.patch.boot,
            runtimes: params.patch.runtimes,
            protected: params.patch.protected,
            processes: params.patch.processes.map(processes),
            naming: params.patch.naming.map(Naming::from),
        };

        reader.update(&params.name, patch)
    });

    handle(server, "project.detect", reader, |reader, _, params: Params| reader.detect(&params.repo, &params.dir, &params.branch));

    handle(server, "project.remove", reader, |reader, _, params: Params| {
        let removed = reader.remove(&params.name)?;

        Ok(RemoveResult { name: removed.project.name, dir: removed.project.dir, warnings: removed.warnings })
    });

    handle(server, "project.up", reader, |reader, _, params: Params| reader.up(&params.name, &params.process));
    handle(server, "project.down", reader, |reader, _, params: Params| reader.down(&params.name, &params.process));
    handle(server, "project.restart", reader, |reader, _, params: Params| reader.restart(&params.name, &params.process));

    handle(server, "project.logs", reader, |reader, ctx, params: Params| {
        if !params.follow {
            return Ok(LogsResult { lines: reader.logs(&params.name, &params.process, params.lines)? });
        }

        reader.follow(ctx.channel(), &params.name, &params.process, params.lines, &mut line(ctx))?;

        Ok(LogsResult { lines: Vec::new() })
    });

    handle(server, "project.install", reader, |reader, ctx, params: Params| {
        let installed: Vec<ProcessInstall> = reader.install(ctx.channel(), &params.name, &params.process, &mut line(ctx))?;

        Ok(ProjectInstall { done: true, installed: Some(installed) })
    });

    handle(server, "project.url", reader, |reader, _, params: Params| Ok(UrlResult { url: reader.url(&params.name)? }));
    handle(server, "project.debug", reader, |reader, _, params: Params| reader.debug(&params.name, &params.process));
    handle(server, "project.attach", reader, |reader, _, params: Params| reader.attach(&params.name, &params.process));
    handle(server, "project.pull", reader, |reader, _, params: Params| reader.pull(&params.name));
    handle(server, "project.sync", reader, |reader, ctx, params: Params| reader.sync(ctx.channel(), &params.name, &mut line(ctx)));
    handle(server, "project.branches", reader, |reader, _, params: Params| reader.branches(&params.name));
    handle(server, "project.git_status", reader, |reader, _, params: Params| reader.git_status(&params.name));
    handle(server, "project.working_tree", reader, |reader, _, params: Params| reader.working_tree(&params.name));

    handle(server, "project.checkout", reader, |reader, _, params: Params| {
        Ok(ProjectCheckout { branch: reader.checkout(&params.name, &params.branch)? })
    });

    handle(server, "project.diff", reader, |reader, _, params: Params| reader.diff(&params.name, &params.path));
    handle(server, "agent.open", reader, |reader, _, params: Params| reader.open_agent(&params.kind, &params.project));
    handle(server, "sessions.list", reader, |reader, _, _: Params| Ok(SessionsResult { sessions: reader.sessions_list() }));
    handle(server, "sessions.clean", reader, |reader, _, _: Params| Ok(KilledResult { killed: reader.clean_sessions() }));
    handle(server, "processes.list", reader, |reader, _, _: Params| Ok(ProcessesResult { processes: reader.processes_list() }));

    handle(server, "process.kill", reader, |reader, _, params: Params| {
        reader.kill(params.pid, params.force)?;

        Ok(DoneResult { done: true })
    });

    handle(server, "fs.list", reader, |reader, _, params: Params| reader.list_files(&params.path));
    handle(server, "fs.stat", reader, |reader, _, params: Params| reader.stat_file(&params.path, params.hash));

    handle(server, "fs.read", reader, |reader, ctx, params: Params| {
        let content = reader.read_file(&params.path)?;
        let chunks = chunk_file(&content.bytes);

        for (seq, encoded) in chunks.iter().enumerate() {
            ctx.emit("file", Fields::new().with("seq", &seq).with("bytes", encoded));
        }

        Ok(FileRead {
            path: content.path,
            media_type: content.media_type,
            size_bytes: content.size_bytes,
            sha256: content.digest,
            chunks: chunks.len() as i64,
        })
    });

    handle(server, "fs.write", reader, |reader, _, params: Params| reader.write_file(&params.path, &params.content, &params.sha256));
    handle(server, "fs.mkdir", reader, |reader, _, params: Params| reader.make_folder(&params.path));
    handle(server, "fs.rename", reader, |reader, _, params: Params| reader.move_file(&params.path, &params.to));
    handle(server, "fs.remove", reader, |reader, _, params: Params| reader.remove_file(&params.path, params.recursive));

    handle(server, "reboot", reader, |reader, _, _: Params| {
        reader.reboot()?;

        Ok(DoneResult { done: true })
    });

    handle(server, "doctor", reader, |reader, _, _: Params| Ok(DoctorResult { checks: reader.doctor() }));
    handle(server, "diag", reader, |reader, _, _: Params| -> crate::Result<Diag> { Ok(reader.diag()) });
}
