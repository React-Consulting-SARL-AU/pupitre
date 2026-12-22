//! Electron's `mcp.ts` tool deps: what the laptop's Claude and Codex reach, each call on its connection's thread.

use std::collections::BTreeMap;
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use agent_client::{AgentClient, Call, CallError};
use contract::AgentError;
use contract::schema::{
    CatalogResult, InstallCheckResult, InstallResult, PROJECT_DIR_CAPABILITY,
    PROJECT_REPO_CAPABILITY, ProjectAddParams, ProjectAddResult, ProjectDetectParams,
    ProjectListResult, ProjectRemoveResult, ProjectUpdateParams, ProjectUpdateParamsPatch,
    ProjectUpdateResult, UninstallResult,
};
use futures::FutureExt;
use futures::executor::block_on;
use gpui::AsyncApp;
use local_mcp::{
    ApprovalRequest, Approvals, CONFIRM_TIMEOUT, ForwardInfo, Machine, McpDeps, ModuleConfig,
    Opening, Say, machine_mcp_name, secret_fields_of,
};
use platform::Account;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::background::bring_back;
use crate::fleet::SharedServers;
use crate::i18n::{Locale, fill, spoken};
use crate::runtime::mcp::bridge::Bridge;
use crate::views::catalog::manifest::CatalogView;
use crate::views::forwards::store::{self as forwards, Forwards, PortForward};
use crate::views::install::managed::{self, Managed};
use crate::views::project::dns::{publish, records, release};
use crate::views::project::ports::hostnames_of;
use crate::views::scaffold::account_said;
use crate::views::settings::SettingsStore;
use crate::views::settings::ssh::names;

/// A gesture of the interface: a forward, a preference, a window to ask in.
const QUICK: Duration = Duration::from_secs(30);
const LISTEN_TIMEOUT: Duration = Duration::from_secs(8);
const LISTEN_RETRY: Duration = Duration::from_millis(150);
/// How long a request may take to reach the queue before the window is redrawn anyway.
const QUEUED: Duration = Duration::from_secs(1);

/// A window in front to show the allow dialog in, brought back from the tray when none is open.
pub(crate) fn window_for_approval(cx: &mut gpui::App) -> bool {
    if cx.windows().is_empty() {
        bring_back(cx);
    } else {
        cx.activate(true);
    }

    !cx.windows().is_empty()
}

pub struct AppDeps {
    pub bridge: Bridge,
    pub approvals: Approvals,
    pub client: Arc<AgentClient>,
    pub account: Arc<Account>,
    pub servers: SharedServers,
    pub home: PathBuf,
}

fn refusal(error: CallError) -> Box<AgentError> {
    match error {
        CallError::Agent(said) => said,
        other => Box::new(AgentError::new(other.code(), other.to_string())),
    }
}

fn gone() -> Box<AgentError> {
    Box::new(AgentError::new(
        "disconnected",
        "The Pupitre app did not answer in time.",
    ))
}

/// The model reads the contract's language: the app's own refusals reach it in English.
fn english() -> &'static crate::i18n::Strings {
    Locale::En.strings()
}

fn forward_info(forward: PortForward) -> ForwardInfo {
    ForwardInfo {
        id: forward.id,
        server_id: forward.server_id,
        label: forward.label,
        local_port: forward.local_port,
        remote_port: forward.remote_port,
        kept: forward.kept,
        reconnecting: forward.reconnecting,
    }
}

fn forward_refusal(refused: &forwards::Refused) -> Box<AgentError> {
    let (message, fix) = refused.said(english());
    let error = AgentError::new("bad_request", message);

    Box::new(match fix {
        Some(fix) => error.with_fix(fix),
        None => error,
    })
}

impl AppDeps {
    fn ask<R: DeserializeOwned>(
        &self,
        server: &str,
        cmd: &str,
        params: Value,
    ) -> Result<R, Box<AgentError>> {
        block_on(self.client.call::<R>(server, cmd, params, Call::new())).map_err(refusal)
    }

    /// Electron's usage guard: a change is refused while the platform does not grant this computer its right.
    fn guarded(&self) -> Result<(), Box<AgentError>> {
        self.account.guard().map(|_| ()).map_err(|error| {
            let (message, fix) = account_said(english(), &error);
            let refused = AgentError::new(error.code(), message);

            Box::new(match fix {
                Some(fix) => refused.with_fix(fix),
                None => refused,
            })
        })
    }

    /// An older agent drops a field it does not know and answers as if all was done: it is refused here instead.
    fn understood(
        &self,
        server: &str,
        patch: &ProjectUpdateParamsPatch,
    ) -> Result<(), Box<AgentError>> {
        let words = &english().project_config;
        let asked = [
            (
                patch.dir.is_some(),
                PROJECT_DIR_CAPABILITY,
                words.folder_agent_too_old,
            ),
            (
                patch.repo.is_some(),
                PROJECT_REPO_CAPABILITY,
                words.repo_agent_too_old,
            ),
        ];
        let Some(hello) = self.client.session(server) else {
            return Ok(());
        };

        for (wanted, capability, refused) in asked {
            if wanted && !hello.allows(capability) {
                return Err(Box::new(AgentError::new("bad_request", refused)));
            }
        }

        Ok(())
    }

    fn on_app<T: Send + 'static>(
        &self,
        timeout: Duration,
        job: impl FnOnce(AsyncApp) -> futures::future::LocalBoxFuture<'static, T> + Send + 'static,
    ) -> Result<T, Box<AgentError>> {
        self.bridge.run(timeout, job).ok_or_else(gone)
    }

    /// The DNS records follow the names a project carries, as the project's own pages do.
    fn records_follow(&self, server: &str, gone: Vec<String>, kept: bool) {
        let server = server.to_owned();
        let client = self.client.clone();

        let _ = self.on_app(QUICK, move |cx| {
            async move {
                let (published, released) = cx.update(|cx| (records(cx), records(cx)));

                release(client.clone(), server.clone(), released, gone, &cx).await;

                if kept && let Err(error) = publish(client, server, published, english(), &cx).await
                {
                    log::warn!("mcp records: {error}");
                }
            }
            .boxed_local()
        });
    }
}

impl Say for AppDeps {
    fn say(&self, key: &str, values: &[(&str, &str)]) -> String {
        spoken()
            .strings()
            .mcp
            .by_key(key)
            .map_or_else(|| key.to_owned(), |text| fill(text, values))
    }
}

impl McpDeps for AppDeps {
    fn machines(&self) -> Vec<Machine> {
        let servers = self
            .servers
            .read()
            .map(|held| held.clone())
            .unwrap_or_default();
        let named = names(&servers, &self.home.join(".ssh").join("config"));

        servers
            .iter()
            .map(|server| Machine {
                entry: machine_mcp_name(
                    &named
                        .get(&server.id)
                        .cloned()
                        .unwrap_or_else(|| server.ssh_name()),
                ),
                id: server.id.clone(),
                name: server.name.clone(),
            })
            .collect()
    }

    fn catalog(&self, server: &str) -> Result<CatalogResult, Box<AgentError>> {
        self.ask(server, "catalog", json!({}))
    }

    fn projects(&self, server: &str) -> Result<ProjectListResult, Box<AgentError>> {
        self.ask(server, "project.list", json!({}))
    }

    fn detect(&self, server: &str, params: &ProjectDetectParams) -> Result<Value, Box<AgentError>> {
        self.ask(server, "project.detect", json!(params))
    }

    fn secret_fields(
        &self,
        server: &str,
        modules: &[String],
    ) -> Result<BTreeMap<String, Vec<String>>, Box<AgentError>> {
        let catalog = self.catalog(server)?;

        Ok(secret_fields_of(&catalog.modules, modules))
    }

    /// The values the app fills itself are weighed in, or every one of them would read as missing.
    fn check(
        &self,
        server: &str,
        modules: &[String],
        config: &ModuleConfig,
    ) -> Result<InstallCheckResult, Box<AgentError>> {
        let answer = self.ask::<Value>(server, "catalog", json!({}))?;
        let view = CatalogView::read(answer)
            .map_err(|error| Box::new(AgentError::new("bad_request", error.to_string())))?;
        let asked = modules.to_vec();
        let weighed = self
            .on_app(QUICK, move |cx| {
                async move { cx.update(|cx| managed::provided(cx)) }.boxed_local()
            })?
            .map_or_else(Map::new, |connected| {
                managed::weighed_values(&asked, &view.modules, connected.as_ref())
            });
        let config = managed::merged(as_map(config), &weighed);

        self.ask(
            server,
            "install.check",
            json!({ "config": config, "modules": modules }),
        )
    }

    fn install(
        &self,
        server: &str,
        modules: &[String],
        config: &ModuleConfig,
    ) -> Result<InstallResult, Box<AgentError>> {
        self.guarded()?;

        let answer = self.ask::<Value>(server, "catalog", json!({}))?;
        let view = CatalogView::read(answer)
            .map_err(|error| Box::new(AgentError::new("bad_request", error.to_string())))?;
        let (client, target, asked) = (self.client.clone(), server.to_owned(), modules.to_vec());
        let given: Managed = self
            .on_app(QUICK, move |cx| {
                async move {
                    let Some(connected) = cx.update(|cx| managed::provided(cx)) else {
                        return Ok(Managed::default());
                    };
                    let request = managed::Request {
                        server: target,
                        modules: asked,
                        manifests: view.modules,
                        lenient: false,
                    };

                    managed::resolve(&client, request, connected, &cx)
                        .await
                        .map_err(|refused| refused.worded(&english().install))
                }
                .boxed_local()
            })?
            .map_err(Box::new)?;

        let carries = !given.secrets.is_empty();
        let params = json!({
            "config": managed::merged(as_map(config), &given.config),
            "modules": modules,
            "secrets_stdin": carries,
        });
        let mut call = Call::new();

        if carries {
            call = call.secrets(Value::Object(given.secrets));
        }

        let answer = block_on(self.client.request(server, "install", Some(params), call))
            .map_err(refusal)?;

        serde_json::from_value(answer)
            .map_err(|error| Box::new(AgentError::new("bad_request", error.to_string())))
    }

    fn uninstall(
        &self,
        server: &str,
        modules: &[String],
    ) -> Result<UninstallResult, Box<AgentError>> {
        self.guarded()?;
        self.ask(server, "uninstall", json!({ "modules": modules }))
    }

    fn add_project(
        &self,
        server: &str,
        params: &ProjectAddParams,
    ) -> Result<ProjectAddResult, Box<AgentError>> {
        self.guarded()?;

        let added: ProjectAddResult = self.ask(server, "project.add", json!(params))?;

        if !hostnames_of(&added.processes).is_empty() {
            self.records_follow(server, Vec::new(), true);
        }

        Ok(added)
    }

    fn update_project(
        &self,
        server: &str,
        params: &ProjectUpdateParams,
    ) -> Result<ProjectUpdateResult, Box<AgentError>> {
        self.guarded()?;

        let before = self
            .projects(server)
            .ok()
            .and_then(|listed| {
                listed
                    .projects
                    .into_iter()
                    .find(|project| project.name == params.name)
            })
            .map(|project| hostnames_of(&project.processes))
            .unwrap_or_default();

        self.understood(server, &params.patch)?;

        let updated: ProjectUpdateResult = self.ask(server, "project.update", json!(params))?;
        let kept = hostnames_of(&updated.processes);
        let dropped: Vec<String> = before
            .into_iter()
            .filter(|hostname| !kept.contains(hostname))
            .collect();

        if !kept.is_empty() || !dropped.is_empty() {
            self.records_follow(server, dropped, !kept.is_empty());
        }

        Ok(updated)
    }

    fn remove_project(
        &self,
        server: &str,
        name: &str,
    ) -> Result<ProjectRemoveResult, Box<AgentError>> {
        self.guarded()?;

        let hostnames = self
            .projects(server)
            .ok()
            .and_then(|listed| {
                listed
                    .projects
                    .into_iter()
                    .find(|project| project.name == name)
            })
            .map(|project| hostnames_of(&project.processes))
            .unwrap_or_default();
        let removed: ProjectRemoveResult =
            self.ask(server, "project.remove", json!({ "name": name }))?;

        if !hostnames.is_empty() {
            self.records_follow(server, hostnames, false);
        }

        Ok(removed)
    }

    fn forwards(&self) -> Vec<ForwardInfo> {
        self.on_app(QUICK, |cx| {
            async move {
                cx.update(|cx| {
                    Forwards::get(cx)
                        .read(cx)
                        .list()
                        .into_iter()
                        .map(forward_info)
                        .collect::<Vec<_>>()
                })
            }
            .boxed_local()
        })
        .unwrap_or_default()
    }

    fn open_forward(
        &self,
        server: &str,
        port: u16,
        opening: Opening,
        label: &str,
    ) -> Result<ForwardInfo, Box<AgentError>> {
        let (server, label) = (server.to_owned(), label.to_owned());

        self.on_app(QUICK, move |cx| {
            async move {
                cx.update(|cx| {
                    let opening = forwards::Opening {
                        local_port: opening.local_port,
                        prefer_remote: opening.prefer_remote,
                        keep: opening.keep,
                    };

                    Forwards::get(cx).update(cx, |forwards, cx| {
                        forwards.open(&server, i64::from(port), Some(&label), opening, cx)
                    })
                })
                .map(forward_info)
                .map_err(|refused| forward_refusal(&refused))
            }
            .boxed_local()
        })?
    }

    fn close_forward(&self, id: &str) {
        let id = id.to_owned();

        self.bridge.post(move |cx| {
            Forwards::get(cx).update(cx, |forwards, cx| forwards.close(&id, cx));
        });
    }

    fn listening(&self, port: u16) -> bool {
        let address = SocketAddr::from(([127, 0, 0, 1], port));
        let deadline = Instant::now() + LISTEN_TIMEOUT;

        while Instant::now() < deadline {
            if TcpStream::connect_timeout(&address, LISTEN_RETRY).is_ok() {
                return true;
            }

            std::thread::sleep(LISTEN_RETRY);
        }

        false
    }

    /// As Electron does, the dialog is shown even from the tray: a window comes back to ask in. Only a window that
    /// cannot be opened is a refusal, so a change never runs behind the owner's back.
    fn confirm(&self, request: &ApprovalRequest) -> bool {
        let shown = self
            .on_app(QUICK, |cx| {
                async move { cx.update(window_for_approval) }.boxed_local()
            })
            .unwrap_or(false);

        if !shown {
            return false;
        }

        let approvals = &self.approvals;
        let refresh = || self.bridge.post(|cx| cx.refresh_windows());
        let asked = std::thread::scope(|scope| {
            let waiting = scope.spawn(|| approvals.ask(request.clone(), CONFIRM_TIMEOUT));
            let queued = Instant::now() + QUEUED;

            while approvals.current().is_none() && Instant::now() < queued {
                std::thread::sleep(LISTEN_RETRY);
            }

            refresh();
            waiting.join().unwrap_or(false)
        });

        refresh();
        asked
    }

    fn unattended(&self) -> bool {
        self.on_app(QUICK, |cx| {
            async move {
                cx.update(|cx| {
                    SettingsStore::get(cx)
                        .read(cx)
                        .preferences()
                        .local_agents_unattended
                })
            }
            .boxed_local()
        })
        .unwrap_or(false)
    }
}

fn as_map(config: &ModuleConfig) -> Map<String, Value> {
    config
        .iter()
        .map(|(module, fields)| {
            (
                module.clone(),
                Value::Object(
                    fields
                        .iter()
                        .map(|(key, value)| (key.clone(), value.clone()))
                        .collect(),
                ),
            )
        })
        .collect()
}
