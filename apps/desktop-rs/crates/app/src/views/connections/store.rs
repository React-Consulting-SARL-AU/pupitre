use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::SystemTime;

use data::connections::{CONNECTION_KINDS, ConnectionAccount, Connections};
use gpui::{App, AppContext, Context, Entity, Global};
use platform::{CheckError, CloudflareZone, ConnectionCheck, Endpoints, ProviderError};
use serde_json::{Map, Value};

use crate::i18n::{Strings, fill};
use crate::runtime::secrets::Secrets;
use crate::runtime::{Runtime, Source};
use crate::stores::pending::{Gestures, Pending};
use crate::views::catalog::manifest::Module;
use crate::views::catalog::store::Catalog;
use crate::views::connections::descriptors::{
    BACKUP, CLOUDFLARE, INFISICAL, INFISICAL_CLIENT_ID_MAX, Setting, descriptor_of,
};
use crate::views::connections::held::{Holder, Records};
use crate::views::connections::providers::{Demo, Public, Settings};

const UNLISTED: &str = "refusal.connection.cloudflare.unlisted";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Absent,
    Connected {
        account: Option<ConnectionAccount>,
        sealed: bool,
    },
}

/// Our own refusals, worded when drawn so a change of language reaches them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    TokenNone,
    InfisicalDomain,
    InfisicalClientId,
    Unlisted,
    Call { kind: String, reason: String },
    Revoked { kind: String, reason: String },
    AccountGone { account: String },
    Kept { reason: String },
    Absent { kind: String },
}

impl Refused {
    pub fn worded(&self, strings: &Strings) -> (String, String) {
        let words = &strings.connections;
        let pair = |message: String, fix: &str| (message, fix.to_owned());

        match self {
            Self::TokenNone => pair(
                words.refused_token_none.to_owned(),
                words.refused_token_none_fix,
            ),
            Self::InfisicalDomain => pair(
                words.refused_infisical_domain.to_owned(),
                words.refused_infisical_domain_fix,
            ),
            Self::InfisicalClientId => pair(
                words.refused_infisical_client_id.to_owned(),
                words.refused_infisical_client_id_fix,
            ),
            Self::Unlisted => pair(
                words.refused_unlisted.to_owned(),
                words.refused_unlisted_fix,
            ),
            Self::Call { kind, reason } => pair(
                fill(words.refused_call, &[("kind", kind), ("reason", reason)]),
                words.refused_call_fix,
            ),
            Self::Revoked { kind, reason } => pair(
                fill(words.refused_revoked, &[("kind", kind), ("reason", reason)]),
                words.refused_revoked_fix,
            ),
            Self::AccountGone { account } => pair(
                fill(words.refused_account_gone, &[("account", account)]),
                words.refused_account_gone_fix,
            ),
            Self::Kept { reason } => pair(
                fill(words.refused_kept, &[("reason", reason)]),
                words.refused_kept_fix,
            ),
            Self::Absent { kind } => pair(
                fill(words.refused_absent, &[("kind", kind)]),
                words.refused_absent_fix,
            ),
        }
    }

    fn of_call(kind: &str, error: ProviderError, revoked: bool) -> Self {
        if error.refusal == Some(UNLISTED) {
            return Self::Unlisted;
        }

        let (kind, reason) = (kind.to_owned(), error.message);

        if revoked {
            Self::Revoked { kind, reason }
        } else {
            Self::Call { kind, reason }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Health {
    Checking,
    Answered { account: String, at: SystemTime },
    Unaskable,
    Refused(Refused),
}

/// What forgetting an account touches on the server shown; `known` is false while its catalogue is unread.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scope {
    pub known: bool,
    pub modules: Vec<String>,
}

pub fn forget_scope(kind: &str, installed: &[String], manifests: Option<&[Module]>) -> Scope {
    let Some(manifests) = manifests else {
        return Scope::default();
    };
    let declaring: BTreeSet<&str> = manifests
        .iter()
        .filter(|manifest| manifest.connection.as_deref() == Some(kind))
        .map(|manifest| manifest.id.as_str())
        .collect();

    Scope {
        known: true,
        modules: installed
            .iter()
            .filter(|id| declaring.contains(id.as_str()))
            .cloned()
            .collect(),
    }
}

/// Only Infisical takes settings: an instance address and a client id, checked before anything is asked.
pub fn checked_settings(kind: &str, given: &Settings) -> Result<Settings, Refused> {
    if kind != INFISICAL {
        return Ok(Settings::new());
    }

    let text = |setting: Setting| {
        given
            .get(setting.key())
            .map(|value| value.trim().to_owned())
            .unwrap_or_default()
    };
    let domain = text(Setting::Domain).trim_end_matches('/').to_owned();
    let client_id = text(Setting::ClientId);
    let fit_id = !client_id.is_empty()
        && client_id.len() <= INFISICAL_CLIENT_ID_MAX
        && client_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-');

    if !contract::fields::matches_format("url", &domain) {
        return Err(Refused::InfisicalDomain);
    }

    if !fit_id {
        return Err(Refused::InfisicalClientId);
    }

    Ok(Settings::from([
        (Setting::Domain.key().to_owned(), domain),
        (Setting::ClientId.key().to_owned(), client_id),
    ]))
}

enum Outcome {
    Choose(Vec<ConnectionAccount>),
    Connected,
}

fn data_account(account: &platform::ConnectionAccount) -> ConnectionAccount {
    ConnectionAccount {
        id: account.id.clone(),
        name: account.name.clone(),
    }
}

/// Electron's `connect`: a provider the laptop cannot ask is held unnamed; several accounts are asked for.
fn connect_on(
    holder: &Holder,
    kind: &str,
    token: &str,
    wanted: Option<&str>,
    settings: &Settings,
) -> Result<Outcome, Refused> {
    let accounts = holder
        .providers()
        .accounts(kind, token, settings)
        .map_err(|error| Refused::of_call(kind, error, false))?;
    let account = accounts
        .as_deref()
        .and_then(|accounts| platform::chosen_account(accounts, wanted));

    if let (Some(accounts), None) = (&accounts, account) {
        return match wanted {
            Some(wanted) => Err(Refused::AccountGone {
                account: wanted.to_owned(),
            }),
            None => Ok(Outcome::Choose(accounts.iter().map(data_account).collect())),
        };
    }

    let kept: Option<Map<String, Value>> = (!settings.is_empty()).then(|| {
        settings
            .iter()
            .map(|(key, value)| (key.clone(), Value::from(value.clone())))
            .collect()
    });

    holder
        .keep(kind, token, account.map(data_account).as_ref(), kept)
        .map_err(|reason| Refused::Kept { reason })?;

    Ok(Outcome::Connected)
}

fn verify_on(holder: &Holder, kind: &str) -> Health {
    let Some(token) = holder.token(kind) else {
        return Health::Refused(Refused::Absent {
            kind: kind.to_owned(),
        });
    };
    let record = holder.record(kind);
    let held = record.account.as_ref().map(|account| account.id.as_str());
    let checked = holder
        .providers()
        .check(kind, &token, held, &holder.settings(kind));

    match checked {
        Ok(ConnectionCheck::Unaskable) => Health::Unaskable,
        Ok(ConnectionCheck::Answered(account)) => {
            let kept = (!record.settings.is_empty()).then_some(record.settings);
            let named = data_account(&account);

            if let Err(reason) = holder.keep(kind, &token, Some(&named), kept) {
                return Health::Refused(Refused::Kept { reason });
            }

            Health::Answered {
                account: account.name,
                at: SystemTime::now(),
            }
        }
        Err(CheckError::Revoked { error, .. }) => {
            Health::Refused(Refused::of_call(kind, error, true))
        }
        Err(CheckError::AccountGone { account, .. }) => {
            Health::Refused(Refused::AccountGone { account })
        }
    }
}

/// Electron's `stores/connections.ts` over `main/connections.ts`: no token ever comes back out of here.
pub struct ConnectionsStore {
    holder: Arc<Holder>,
    pub state: BTreeMap<String, Status>,
    pub busy: Option<String>,
    pub problems: BTreeMap<String, Refused>,
    /// Set when a token opens several accounts: the card asks which one before keeping it.
    pub choices: BTreeMap<String, Vec<ConnectionAccount>>,
    pub zones: Vec<CloudflareZone>,
    zones_for: Option<String>,
    pub health: BTreeMap<String, Health>,
    pending: Pending,
}

impl Gestures for ConnectionsStore {
    fn pending(&mut self) -> &mut Pending {
        &mut self.pending
    }
}

struct Held(Entity<ConnectionsStore>);

impl Global for Held {}

/// Our own folder writes records and the keychain; the demo answers every provider itself.
fn holder_for(source: &Source, secrets: Secrets) -> Holder {
    match source {
        Source::Own(folder) => Holder::new(
            Records::Disk(Connections::new(folder)),
            secrets,
            Arc::new(Public(Endpoints::public())),
        ),
        Source::Electron(_) => Holder::new(
            Records::Run(BTreeMap::new()),
            secrets,
            Arc::new(Public(Endpoints::public())),
        ),
        Source::Demo => Holder::new(
            Records::Run(BTreeMap::new()),
            secrets,
            Arc::new(Demo::default()),
        ),
    }
}

impl ConnectionsStore {
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let secrets = Secrets::get(cx);
        let holder = holder_for(&Runtime::get(cx).source, secrets);

        Self::with(holder, cx)
    }

    /// For a draw that only reads: `None` until something made the store.
    pub fn existing(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<Held>().map(|held| held.0.clone())
    }

    pub fn with(holder: Holder, cx: &mut App) -> Entity<Self> {
        let store = cx.new(|_| {
            let mut store = Self {
                holder: Arc::new(holder),
                state: BTreeMap::new(),
                busy: None,
                problems: BTreeMap::new(),
                choices: BTreeMap::new(),
                zones: Vec::new(),
                zones_for: None,
                health: BTreeMap::new(),
                pending: Pending::default(),
            };

            store.state = store.read_state();
            store
        });

        cx.set_global(Held(store.clone()));
        store
    }

    pub fn holder(&self) -> Arc<Holder> {
        self.holder.clone()
    }

    fn read_state(&self) -> BTreeMap<String, Status> {
        CONNECTION_KINDS
            .iter()
            .map(|kind| {
                let status = if self.holder.holds(kind) {
                    Status::Connected {
                        account: self.holder.record(kind).account,
                        sealed: self.holder.sealed(),
                    }
                } else {
                    Status::Absent
                };

                ((*kind).to_owned(), status)
            })
            .collect()
    }

    pub fn status(&self, kind: &str) -> Status {
        self.state.get(kind).cloned().unwrap_or(Status::Absent)
    }

    pub fn holds(&self, kind: &str) -> bool {
        matches!(self.status(kind), Status::Connected { .. })
    }

    pub fn connected_kinds(&self) -> BTreeSet<String> {
        self.state
            .iter()
            .filter(|(_, status)| matches!(status, Status::Connected { .. }))
            .map(|(kind, _)| kind.clone())
            .collect()
    }

    /// The bucket connects through the backups' own form, never as one token.
    pub fn connect(
        &mut self,
        kind: &str,
        token: &str,
        account: Option<String>,
        given: Settings,
        cx: &mut Context<Self>,
    ) {
        if descriptor_of(kind).is_none() || kind == BACKUP {
            return;
        }

        self.problems.remove(kind);

        let token = token.trim().to_owned();
        let checked = if token.is_empty() {
            Err(Refused::TokenNone)
        } else {
            checked_settings(kind, &given)
        };
        let settings = match checked {
            Ok(settings) => settings,
            Err(refused) => {
                self.problems.insert(kind.to_owned(), refused);
                cx.notify();
                return;
            }
        };
        let holder = self.holder.clone();
        let owned = kind.to_owned();
        let work = cx.background_spawn(async move {
            connect_on(&holder, &owned, &token, account.as_deref(), &settings)
        });
        let kind = kind.to_owned();

        self.busy = Some(kind.clone());
        self.gesture(
            format!("connect:{kind}"),
            cx,
            work,
            move |this, outcome, cx| {
                this.busy = None;

                match outcome {
                    Err(refused) => {
                        this.problems.insert(kind, refused);
                    }
                    Ok(Outcome::Choose(accounts)) => {
                        this.choices.insert(kind, accounts);
                    }
                    Ok(Outcome::Connected) => {
                        this.choices.remove(&kind);
                        this.zones_for = None;
                        this.changed(cx);
                        this.load_zones(cx);
                    }
                }
            },
        );
    }

    pub fn drop_choice(&mut self, kind: &str, cx: &mut Context<Self>) {
        if self.choices.remove(kind).is_some() {
            cx.notify();
        }
    }

    pub fn forget(&mut self, kind: &str, cx: &mut Context<Self>) {
        self.problems.remove(kind);

        if let Err(reason) = self.holder.clear(kind) {
            self.problems
                .insert(kind.to_owned(), Refused::Kept { reason });
        }

        self.health.remove(kind);
        self.zones.clear();
        self.zones_for = None;
        self.changed(cx);
    }

    pub fn verify(&mut self, kind: &str, cx: &mut Context<Self>) {
        let holder = self.holder.clone();
        let owned = kind.to_owned();
        let work = cx.background_spawn(async move { verify_on(&holder, &owned) });
        let kind = kind.to_owned();

        self.health.insert(kind.clone(), Health::Checking);
        self.gesture(
            format!("verify:{kind}"),
            cx,
            work,
            move |this, health, cx| {
                this.health.insert(kind, health);
                this.state = this.read_state();
                cx.notify();
            },
        );
    }

    /// The zones of the connected Cloudflare account, read once per account.
    pub fn load_zones(&mut self, cx: &mut Context<Self>) {
        let Status::Connected {
            account: Some(account),
            ..
        } = self.status(CLOUDFLARE)
        else {
            return;
        };

        if self.zones_for.as_deref() == Some(account.id.as_str()) {
            return;
        }

        let Some(token) = self.holder.token(CLOUDFLARE) else {
            return;
        };
        let providers = self.holder.providers();
        let id = account.id.clone();
        let work = cx.background_spawn(async move { providers.zones(&token, &id) });

        // Marked before the answer: a refused read is not asked again on every frame that draws the zones.
        self.zones_for = Some(account.id);
        self.gesture("zones", cx, work, move |this, zones, _| {
            this.zones = zones.unwrap_or_default();
        });
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.state = self.read_state();

        let kinds = self.connected_kinds();

        Catalog::get(cx).update(cx, |catalog, cx| catalog.set_connected(kinds, cx));
        cx.notify();
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
