//! Electron's `managedValues` and `weighedValues`: what the app fills itself from an account connected on this
//! computer, merged into the configuration on its way to the agent. No field on any screen can answer them.

use std::sync::Arc;

use agent_client::{AgentClient, Call};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use contract::AgentError;
use gpui::{App, AppContext, AsyncApp, Global};
use platform::GithubRepo;
use serde_json::{Map, Value, json};

use crate::i18n::{Install as Words, fill};
use crate::views::catalog::manifest::{Kind, Module};
use crate::views::project::dns::Records;

pub const CLOUDFLARE_EXPOSURE: &str = "exposure.cloudflare";
pub const BACKUP_MODULE: &str = "core.backup";
const CLOUDFLARE: &str = "cloudflare";
const BACKUP: &str = "backup";
const NAME_TAKEN: &str = "already have a tunnel with this name";
const TUNNEL_SECRET_BYTES: usize = 32;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Managed {
    pub config: Map<String, Value>,
    pub secrets: Map<String, Value>,
}

/// One account as this computer holds it: its token, and the non-secret values kept beside it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeldConnection {
    pub token: String,
    pub account_id: Option<String>,
    pub settings: Map<String, Value>,
}

/// The tunnels of the connected Cloudflare account; each error is the provider's own sentence.
pub trait Tunnels {
    fn has(&self, id: &str) -> Result<bool, String>;
    fn find(&self, name: &str) -> Result<Option<String>, String>;
    fn delete(&self, id: &str) -> Result<(), String>;
    fn create(&self, name: &str, secret: &str) -> Result<String, String>;
}

/// The accounts connected on this computer, as the connections screen keeps them.
pub trait Connected: Send + Sync {
    fn held(&self, kind: &str) -> Option<HeldConnection>;
    /// `None` when no Cloudflare account is connected.
    fn tunnels(&self) -> Option<Box<dyn Tunnels>>;
    /// The DNS records of the connected Cloudflare account; `None` when none is connected.
    fn records(&self) -> Option<Box<dyn Records>>;
    /// The repositories `token` reads, through the provider the connections reach.
    fn repos(&self, token: &str) -> Result<Vec<GithubRepo>, String>;
}

struct Provided(Arc<dyn Connected>);

impl Global for Provided {}

/// Given once by whoever holds the connections; without it an install sends what was typed and nothing more.
pub fn provide(connected: Arc<dyn Connected>, cx: &mut App) {
    cx.set_global(Provided(connected));
}

pub fn provided(cx: &App) -> Option<Arc<dyn Connected>> {
    cx.try_global::<Provided>().map(|held| held.0.clone())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unmanaged {
    Absent {
        kind: String,
    },
    Call {
        kind: String,
        reason: String,
    },
    /// "No tunnel" and "unreadable" call opposite gestures: a second tunnel of that name deletes the live one.
    ExposureUnread {
        reason: String,
    },
}

impl Unmanaged {
    pub fn worded(&self, words: &Words) -> AgentError {
        let (message, fix) = match self {
            Self::Absent { kind } => (
                fill(words.connection_absent, &[("kind", kind)]),
                words.connection_absent_fix,
            ),
            Self::Call { kind, reason } => (
                fill(words.connection_call, &[("kind", kind), ("reason", reason)]),
                words.connection_call_fix,
            ),
            Self::ExposureUnread { reason } => (
                fill(words.exposure_unread, &[("reason", reason)]),
                words.exposure_unread_fix,
            ),
        };
        let mut error = AgentError::new("bad_request", message);

        error.fix = Some(fix.to_owned());
        error
    }
}

/// `{ ...asked[id], ...given[id] }` for every module given.
pub fn merged(mut asked: Map<String, Value>, given: &Map<String, Value>) -> Map<String, Value> {
    for (id, values) in given {
        let mut kept = asked
            .get(id)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();

        kept.extend(values.as_object().cloned().unwrap_or_default());
        asked.insert(id.clone(), Value::Object(kept));
    }

    asked
}

fn managed_keys(module: &Module, secret: bool) -> Vec<&str> {
    module
        .fields
        .iter()
        .filter(|field| field.managed)
        .filter(|field| match field.kind() {
            Kind::Secret => secret,
            Kind::Text => !secret,
            _ => false,
        })
        .map(|field| field.key.as_str())
        .collect()
}

/// A setting given beside the token fills the field of its name; otherwise a text field is the account's identifier.
fn text_of(connection: &HeldConnection, key: &str) -> Option<String> {
    connection
        .settings
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| connection.account_id.clone())
        .filter(|value| !value.is_empty())
}

/// `lenient`: a machine just restored already holds what an absent connection would have given.
fn account_values(
    modules: &[String],
    manifests: &[Module],
    connected: &dyn Connected,
    lenient: bool,
) -> Result<Managed, Unmanaged> {
    let mut managed = Managed::default();
    let derived = [CLOUDFLARE_EXPOSURE, BACKUP_MODULE];

    for manifest in manifests {
        if !modules.contains(&manifest.id) || derived.contains(&manifest.id.as_str()) {
            continue;
        }

        let secret_keys = managed_keys(manifest, true);
        let text_keys = managed_keys(manifest, false);
        let kind = manifest
            .connection
            .as_deref()
            .filter(|kind| data::connections::CONNECTION_KINDS.contains(kind));

        let Some(kind) = kind.filter(|_| !secret_keys.is_empty() || !text_keys.is_empty()) else {
            continue;
        };

        let Some(connection) = connected.held(kind) else {
            if lenient {
                continue;
            }

            // Refusing now leaves the machine untouched instead of half-installed on a module that cannot work.
            return Err(Unmanaged::Absent {
                kind: kind.to_owned(),
            });
        };

        if !secret_keys.is_empty() {
            let secrets: Map<String, Value> = secret_keys
                .iter()
                .map(|key| ((*key).to_owned(), json!(connection.token)))
                .collect();

            managed
                .secrets
                .insert(manifest.id.clone(), Value::Object(secrets));
        }

        let texts: Map<String, Value> = text_keys
            .iter()
            .filter_map(|key| Some(((*key).to_owned(), json!(text_of(&connection, key)?))))
            .collect();

        if !texts.is_empty() {
            managed
                .config
                .insert(manifest.id.clone(), Value::Object(texts));
        }
    }

    Ok(managed)
}

fn backup_values(
    modules: &[String],
    connected: &dyn Connected,
    lenient: bool,
) -> Result<Managed, Unmanaged> {
    let mut managed = Managed::default();

    if !modules.iter().any(|id| id == BACKUP_MODULE) {
        return Ok(managed);
    }

    let held = connected
        .held(BACKUP)
        .filter(|held| !held.settings.is_empty());

    let Some(held) = held else {
        return if lenient {
            Ok(managed)
        } else {
            Err(Unmanaged::Absent {
                kind: BACKUP.to_owned(),
            })
        };
    };

    managed.config.insert(
        BACKUP_MODULE.to_owned(),
        Value::Object(held.settings.clone()),
    );
    managed.secrets.insert(
        BACKUP_MODULE.to_owned(),
        json!({ "secret_access_key": held.token }),
    );

    Ok(managed)
}

/// A same-named orphan is unusable (its secret is gone); the retry exists because Cloudflare's listing lags.
fn create_tunnel(server: &str, secret: &str, tunnels: &dyn Tunnels) -> Result<String, String> {
    let name = format!("pupitre-{server}");

    if let Some(orphan) = tunnels.find(&name)? {
        tunnels.delete(&orphan)?;
    }

    match tunnels.create(&name, secret) {
        Err(failure) if failure.to_lowercase().contains(NAME_TAKEN) => {
            let Some(survivor) = tunnels.find(&name)? else {
                return Err(failure);
            };

            tunnels.delete(&survivor)?;
            tunnels.create(&name, secret)
        }
        other => other,
    }
}

/// What the server said of the tunnel it runs: its id, empty when it runs none, or why it could not say.
pub type Exposure = Result<String, String>;

/// A kept tunnel gets no secret: Cloudflare never returns one, and the agent keeps a secret it was not sent.
fn tunnel_values(
    server: &str,
    connected: &dyn Connected,
    exposure: Exposure,
    secret: &str,
) -> Result<Managed, Unmanaged> {
    let absent = || Unmanaged::Absent {
        kind: CLOUDFLARE.to_owned(),
    };
    let call = |reason: String| Unmanaged::Call {
        kind: CLOUDFLARE.to_owned(),
        reason,
    };
    let account = connected
        .held(CLOUDFLARE)
        .and_then(|held| held.account_id)
        .ok_or_else(absent)?;
    let tunnels = connected.tunnels().ok_or_else(absent)?;
    let held = exposure.map_err(|reason| Unmanaged::ExposureUnread { reason })?;
    let mut managed = Managed::default();

    // cloudflared refuses to run a tunnel the account no longer holds.
    let kept = !held.is_empty() && tunnels.has(&held).map_err(call)?;
    let tunnel = if kept {
        held
    } else {
        let made = create_tunnel(server, secret, tunnels.as_ref()).map_err(call)?;

        managed.secrets.insert(
            CLOUDFLARE_EXPOSURE.to_owned(),
            json!({ "tunnel_secret": secret }),
        );
        made
    };

    managed.config.insert(
        CLOUDFLARE_EXPOSURE.to_owned(),
        json!({ "account_tag": account, "tunnel_id": tunnel }),
    );

    Ok(managed)
}

/// What an install carries beside what was typed. `exposure` is read only when the tunnel module is asked.
pub fn managed_values(
    server: &str,
    modules: &[String],
    manifests: &[Module],
    connected: &dyn Connected,
    exposure: Option<Exposure>,
    secret: &str,
    lenient: bool,
) -> Result<Managed, Unmanaged> {
    let accounts = account_values(modules, manifests, connected, lenient)?;
    let bucket = backup_values(modules, connected, lenient)?;
    let skipped = lenient && connected.held(CLOUDFLARE).is_none();
    let tunnel = match exposure.filter(|_| !skipped) {
        Some(exposure) if modules.iter().any(|id| id == CLOUDFLARE_EXPOSURE) => {
            tunnel_values(server, connected, exposure, secret)?
        }
        _ => Managed::default(),
    };

    Ok(Managed {
        config: merged(merged(accounts.config, &bucket.config), &tunnel.config),
        secrets: merged(merged(accounts.secrets, &bucket.secrets), &tunnel.secrets),
    })
}

/// One install's ask: the modules that are configured now, on which server, as the agent declares them.
pub struct Request {
    pub server: String,
    pub modules: Vec<String>,
    pub manifests: Vec<Module>,
    pub lenient: bool,
}

fn tunnel_secret() -> String {
    let mut bytes = [0u8; TUNNEL_SECRET_BYTES];

    getrandom::fill(&mut bytes).unwrap_or_else(|error| panic!("no system randomness: {error}"));
    STANDARD.encode(bytes)
}

/// A refusal is never "no tunnel": read as absence, a second tunnel of that name deleted the live one.
async fn exposure_of(client: &AgentClient, server: &str) -> Exposure {
    let params = json!({ "id": CLOUDFLARE_EXPOSURE });
    let answer = client
        .request(server, "module.config", Some(params), Call::new())
        .await
        .map_err(|error| error.to_string())?;

    Ok(answer["values"]["tunnel_id"]
        .as_str()
        .unwrap_or_default()
        .to_owned())
}

/// The provider's calls leave the main thread; the server is asked for its tunnel only when one is wanted.
pub async fn resolve(
    client: &AgentClient,
    request: Request,
    connected: Arc<dyn Connected>,
    cx: &AsyncApp,
) -> Result<Managed, Unmanaged> {
    let exposure = if request.modules.iter().any(|id| id == CLOUDFLARE_EXPOSURE) {
        Some(exposure_of(client, &request.server).await)
    } else {
        None
    };

    cx.background_spawn(async move {
        managed_values(
            &request.server,
            &request.modules,
            &request.manifests,
            connected.as_ref(),
            exposure,
            &tunnel_secret(),
            request.lenient,
        )
    })
    .await
}

/// No secret leaves and no tunnel is opened: a missing connection adds nothing, the install refuses later.
pub fn weighed_values(
    modules: &[String],
    manifests: &[Module],
    connected: &dyn Connected,
) -> Map<String, Value> {
    let accounts = account_values(modules, manifests, connected, true).unwrap_or_default();
    let bucket = backup_values(modules, connected, true).unwrap_or_default();

    merged(accounts.config, &bucket.config)
}

#[cfg(test)]
#[path = "managed_tests.rs"]
mod tests;
