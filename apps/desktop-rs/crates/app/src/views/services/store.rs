use std::collections::BTreeMap;
use std::time::Duration;

use agent_client::{Call, CallError};
use contract::ServiceState;
use contract::schema::{
    DbUrlResult, ModuleConfigParams, ServiceRestartResult, ServiceStopResultLogin,
    TunnelStatusResult, UninstallParams, UninstallResult,
};
use gpui::{App, AppContext, ClipboardItem, Context, Entity, Global};
use serde_json::json;

use crate::i18n::t;
use crate::runtime::Runtime;
use crate::stores::load::Load;
use crate::stores::navigation::{Navigation, View};
use crate::stores::pending::{Gestures, Pending};
use crate::stores::servers::{Servers, Switched};
use crate::stores::snapshot::Snapshot;
use crate::views::catalog::store::Catalog;
use crate::views::forwards::store::{Forwards, Opening, Refused};
use crate::views::project::dns::{publish, records};

/// A service's page as the screen holds it: credential labels only, their values never leave the answer.
#[derive(Clone, Debug, PartialEq)]
pub struct ServiceDetail {
    pub id: String,
    pub name: String,
    pub state: ServiceState,
    /// False for a module put on the machine with its questions left unanswered.
    pub configured: bool,
    pub version: Option<String>,
    pub port: Option<u16>,
    pub unit: Option<String>,
    pub credentials: Vec<String>,
    pub login: Option<ServiceStopResultLogin>,
}

impl From<ServiceRestartResult> for ServiceDetail {
    fn from(answer: ServiceRestartResult) -> Self {
        Self {
            login: answer.login,
            id: answer.id,
            name: answer.name,
            state: answer.state,
            configured: answer.configured != Some(false),
            version: answer.version,
            port: answer.port,
            unit: answer.unit,
            credentials: answer
                .credentials
                .map(|held| held.into_keys().collect())
                .unwrap_or_default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Start,
    Stop,
    Restart,
}

impl Control {
    pub fn command(self) -> &'static str {
        match self {
            Self::Start => "service.start",
            Self::Stop => "service.stop",
            Self::Restart => "service.restart",
        }
    }
}

/// The row the database's connection URL shows in, among the credentials (Electron's `CONNECTION_LABEL`).
pub const CONNECTION_LABEL: &str = "connection-url";
const COPIED_MS: u64 = 1600;
const EXPOSURE_PREFIX: &str = "exposure.";

/// A removal from its confirmation to the server's answer.
pub enum Removal {
    Idle,
    Running,
    Done { failed: Vec<String> },
    Failed(CallError),
}

/// Electron's `services` store: the open service, its controls, credentials, removal, and the add flow's switch.
pub struct ServicesStore {
    open: Option<String>,
    detail: Load<ServiceDetail>,
    adding: bool,
    problem: Option<CallError>,
    /// A value shown on the reader's demand, forgotten when hidden or when the page closes.
    revealed: BTreeMap<String, String>,
    copied: Option<String>,
    removal: Removal,
    forward_refused: Option<Refused>,
    /// Read with an exposure module's page, for the routes it serves.
    tunnel: Option<TunnelStatusResult>,
    tunnel_problem: Option<CallError>,
    pending: Pending,
}

struct Held(Entity<ServicesStore>);

impl Global for Held {}

impl Gestures for ServicesStore {
    fn pending(&mut self) -> &mut Pending {
        &mut self.pending
    }
}

impl ServicesStore {
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let servers = Servers::get(cx);
        let navigation = Navigation::get(cx);
        let store = cx.new(|cx| {
            cx.observe(&navigation, |store: &mut Self, navigation, cx| {
                if store.adding && navigation.read(cx).view() != View::Services {
                    store.adding = false;
                    cx.notify();
                }
            })
            .detach();
            cx.subscribe(&servers, |store: &mut Self, _, _: &Switched, cx| {
                store.close();
                store.adding = false;
                cx.notify();
            })
            .detach();

            Self {
                open: None,
                detail: Load::Loading,
                adding: false,
                problem: None,
                revealed: BTreeMap::new(),
                copied: None,
                removal: Removal::Idle,
                forward_refused: None,
                tunnel: None,
                tunnel_problem: None,
                pending: Pending::default(),
            }
        });

        cx.set_global(Held(store.clone()));
        store
    }

    pub fn detail(&self) -> &Load<ServiceDetail> {
        &self.detail
    }

    pub fn adding(&self) -> bool {
        self.adding
    }

    pub fn problem(&self) -> Option<&CallError> {
        self.problem.as_ref()
    }

    pub fn is_pending(&self, control: Control) -> bool {
        self.pending.is(control.command())
    }

    pub fn controlling(&self) -> bool {
        [Control::Start, Control::Stop, Control::Restart]
            .into_iter()
            .any(|control| self.is_pending(control))
    }

    pub fn revealed(&self, label: &str) -> Option<&str> {
        self.revealed.get(label).map(String::as_str)
    }

    pub fn copied(&self, label: &str) -> bool {
        self.copied.as_deref() == Some(label)
    }

    pub fn is_asking(&self, label: &str) -> bool {
        self.pending.is(&format!("credential:{label}"))
    }

    pub fn removal(&self) -> &Removal {
        &self.removal
    }

    fn close(&mut self) {
        self.open = None;
        self.detail = Load::Loading;
        self.problem = None;
        self.revealed.clear();
        self.copied = None;
        self.removal = Removal::Idle;
        self.forward_refused = None;
        self.tunnel = None;
        self.tunnel_problem = None;
    }

    pub fn hide(&mut self, label: &str, cx: &mut Context<Self>) {
        self.revealed.remove(label);
        cx.notify();
    }

    /// Read again at each gesture: a value is never kept between two, only shown while the reader asks.
    pub fn reveal(&mut self, label: &str, copy: bool, cx: &mut Context<Self>) {
        let (Some(server), Some(module)) = (active(cx), self.open.clone()) else {
            return;
        };
        let client = Runtime::client(cx);
        let wanted = label.to_owned();
        let work = async move {
            if wanted == CONNECTION_LABEL {
                return client
                    .call::<DbUrlResult>(
                        &server,
                        "db.url",
                        ModuleConfigParams { id: module },
                        Call::new(),
                    )
                    .await
                    .map(|answer| Some(answer.url));
            }

            client
                .call::<ServiceRestartResult>(
                    &server,
                    "service.status",
                    ModuleConfigParams { id: module },
                    Call::new(),
                )
                .await
                .map(|answer| answer.credentials.and_then(|mut held| held.remove(&wanted)))
        };
        let label = label.to_owned();

        self.problem = None;
        self.gesture(
            format!("credential:{label}"),
            cx,
            work,
            move |store, answer, cx| {
                match answer {
                    Ok(Some(value)) if copy => {
                        cx.write_to_clipboard(ClipboardItem::new_string(value));
                        store.copied = Some(label.clone());
                        store.forget_copied(cx);
                    }
                    Ok(Some(value)) => {
                        store.revealed.insert(label.clone(), value);
                    }
                    Ok(None) => {}
                    Err(error) => store.problem = Some(error),
                }

                if label == CONNECTION_LABEL
                    && let Load::Ready(detail) = &mut store.detail
                    && !detail
                        .credentials
                        .iter()
                        .any(|held| held == CONNECTION_LABEL)
                {
                    detail.credentials.push(CONNECTION_LABEL.to_owned());
                }
            },
        );
    }

    fn forget_copied(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(COPIED_MS))
                .await;

            let _ = this.update(cx, |store, cx| {
                store.copied = None;
                cx.notify();
            });
        })
        .detach();
    }

    /// The agent's `uninstall` of this one service; the page then says what came of it.
    pub fn remove(&mut self, cx: &mut Context<Self>) {
        let (Some(server), Some(module)) = (active(cx), self.open.clone()) else {
            return;
        };
        let client = Runtime::client(cx);
        let params = UninstallParams {
            modules: vec![module],
        };
        let work = async move {
            client
                .call::<UninstallResult>(&server, "uninstall", params, Call::new())
                .await
        };

        self.removal = Removal::Running;
        self.gesture("uninstall", cx, work, |store, answer, cx| {
            store.removal = match answer {
                Ok(answer) => Removal::Done {
                    failed: answer.failed,
                },
                Err(error) => Removal::Failed(error),
            };

            Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.reread(cx));
        });
    }

    pub fn set_adding(&mut self, adding: bool, cx: &mut Context<Self>) {
        self.adding = adding;
        cx.notify();
    }

    /// Read once when the page opens on a module, and again on Refresh.
    pub fn show(&mut self, module: &str, cx: &mut Context<Self>) {
        if self.open.as_deref() != Some(module) {
            self.read(module, cx);
        }
    }

    pub fn read(&mut self, module: &str, cx: &mut Context<Self>) {
        let Some(server) = active(cx) else {
            return;
        };

        load_catalog(&server, cx);

        let client = Runtime::client(cx);
        let params = ModuleConfigParams {
            id: module.to_owned(),
        };
        let work = async move {
            client
                .call::<ServiceRestartResult>(&server, "service.status", params, Call::new())
                .await
        };

        self.close();
        self.open = Some(module.to_owned());
        self.gesture("service.status", cx, work, |store, answer, _| {
            store.detail = Load::from_answer(answer.map(ServiceDetail::from));
        });

        if module.starts_with(EXPOSURE_PREFIX) {
            self.read_tunnel(cx);
        }
    }

    fn read_tunnel(&mut self, cx: &mut Context<Self>) {
        let Some(server) = active(cx) else {
            return;
        };
        let client = Runtime::client(cx);
        let work = async move {
            client
                .call::<TunnelStatusResult>(&server, "tunnel.status", json!({}), Call::new())
                .await
        };

        self.gesture("tunnel.status", cx, work, |store, answer, _| match answer {
            Ok(tunnel) => store.tunnel = Some(tunnel),
            Err(error) => store.tunnel_problem = Some(error),
        });
    }

    pub fn exposure(&self) -> Option<&TunnelStatusResult> {
        exposure_of(self.open.as_deref(), self.tunnel.as_ref())
    }

    pub fn tunnel_problem(&self) -> Option<&CallError> {
        self.tunnel_problem.as_ref()
    }

    pub fn syncing(&self) -> bool {
        self.pending.is("tunnel.sync")
    }

    /// Electron's `tunnel.sync`: the agent rewrites its routes, then the app writes their Cloudflare records.
    pub fn sync_routes(&mut self, cx: &mut Context<Self>) {
        let Some(server) = active(cx) else {
            return;
        };
        let client = Runtime::client(cx);
        let records = records(cx);
        let strings = t(cx);
        let async_cx = cx.to_async();
        let work = async move {
            let written =
                publish(client.clone(), server.clone(), records, strings, &async_cx).await;
            let read = client
                .call::<TunnelStatusResult>(&server, "tunnel.status", json!({}), Call::new())
                .await;

            (written, read)
        };

        self.tunnel_problem = None;
        self.gesture("tunnel.sync", cx, work, |store, (written, read), _| {
            match read {
                Ok(tunnel) => store.tunnel = Some(tunnel),
                Err(error) => store.tunnel_problem = Some(error),
            }

            if let Err(error) = written {
                store.tunnel_problem = Some(error);
            }
        });
    }

    pub fn control(&mut self, control: Control, cx: &mut Context<Self>) {
        let (Some(server), Some(module)) = (active(cx), self.open.clone()) else {
            return;
        };

        if self.controlling() {
            return;
        }

        let client = Runtime::client(cx);
        let params = ModuleConfigParams { id: module };
        let work = async move {
            client
                .call::<ServiceRestartResult>(&server, control.command(), params, Call::new())
                .await
        };

        self.problem = None;
        self.gesture(control.command(), cx, work, |store, answer, cx| {
            match answer {
                Ok(answer) => store.detail = Load::Ready(answer.into()),
                Err(error) => store.problem = Some(error),
            }

            Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.reread(cx));
        });
    }

    pub fn forward_refused(&self) -> Option<&Refused> {
        self.forward_refused.as_ref()
    }

    /// Electron's `tunnel.forward`: the module's port on this computer, under the server's own number when free here.
    pub fn forward(&mut self, port: u16, cx: &mut Context<Self>) {
        let (Some(server), Some(module)) = (active(cx), self.open.clone()) else {
            return;
        };
        let opening = Opening {
            prefer_remote: true,
            ..Opening::default()
        };
        let opened = Forwards::get(cx).update(cx, |forwards, cx| {
            forwards.open(&server, i64::from(port), Some(&module), opening, cx)
        });

        self.forward_refused = opened.err();
        cx.notify();
    }

    pub fn dismiss_forward(&mut self, cx: &mut Context<Self>) {
        self.forward_refused = None;
        cx.notify();
    }

    #[cfg(test)]
    pub fn open_module(&self) -> Option<&str> {
        self.open.as_deref()
    }
}

/// The manifests say what a removal costs; read when a page opens, never from a draw, so a refused read cannot loop.
fn load_catalog(server: &str, cx: &mut App) {
    let catalog = Catalog::get(cx);

    if catalog.read(cx).holds(server) {
        return;
    }

    let installed: Vec<String> = Snapshot::get(cx)
        .read(cx)
        .of(Some(server))
        .map(|snapshot| {
            snapshot
                .services
                .iter()
                .map(|service| service.id.clone())
                .collect()
        })
        .unwrap_or_default();

    catalog.update(cx, |catalog, cx| catalog.load(server, installed, None, cx));
}

/// The tunnel the open page is the module of, once read: another provider's routes are not this page's.
pub fn exposure_of<'a>(
    open: Option<&str>,
    tunnel: Option<&'a TunnelStatusResult>,
) -> Option<&'a TunnelStatusResult> {
    let provider = open?.strip_prefix(EXPOSURE_PREFIX)?;

    tunnel.filter(|tunnel| {
        tunnel.installed
            && tunnel
                .provider
                .is_some_and(|held| held.as_str() == provider)
    })
}

fn active(cx: &App) -> Option<String> {
    Servers::get(cx).read(cx).active().map(str::to_owned)
}
