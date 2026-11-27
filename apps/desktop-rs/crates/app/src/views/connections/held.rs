use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use data::connections::{ConnectionAccount, Connections};
use data::import::SecretId;
use platform::GithubRepo;
use serde_json::{Map, Value};

use crate::runtime::secrets::Secrets;
use crate::views::connections::descriptors::CLOUDFLARE;
use crate::views::connections::providers::{Providers, Settings};
use crate::views::install::managed::{Connected, HeldConnection, Tunnels};
use crate::views::project::dns::Records as DnsRecords;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    pub account: Option<ConnectionAccount>,
    pub settings: Map<String, Value>,
}

/// Our own folder keeps `<kind>.json` beside each token; the demo and the Electron folder keep them for the run.
pub enum Records {
    Disk(Connections),
    Run(BTreeMap<String, Record>),
}

/// The accounts connected on this computer: one per kind, its token in the vault, the rest in its record.
pub struct Holder {
    records: Mutex<Records>,
    secrets: Secrets,
    providers: Arc<dyn Providers>,
}

impl Holder {
    pub fn new(records: Records, secrets: Secrets, providers: Arc<dyn Providers>) -> Self {
        Self {
            records: Mutex::new(records),
            secrets,
            providers,
        }
    }

    fn records(&self) -> MutexGuard<'_, Records> {
        self.records.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn providers(&self) -> Arc<dyn Providers> {
        self.providers.clone()
    }

    pub fn holds(&self, kind: &str) -> bool {
        match &*self.records() {
            Records::Disk(connections) => connections.holds(kind),
            Records::Run(records) => records.contains_key(kind),
        }
    }

    pub fn record(&self, kind: &str) -> Record {
        match &*self.records() {
            Records::Disk(connections) => Record {
                account: connections.account(kind).ok().flatten(),
                settings: connections
                    .settings(kind)
                    .ok()
                    .flatten()
                    .unwrap_or_default(),
            },
            Records::Run(records) => records.get(kind).cloned().unwrap_or_default(),
        }
    }

    /// What was kept beside a token, strings only.
    pub fn settings(&self, kind: &str) -> Settings {
        self.record(kind)
            .settings
            .into_iter()
            .filter_map(|(key, value)| Some((key, value.as_str()?.to_owned())))
            .collect()
    }

    pub fn token(&self, kind: &str) -> Option<String> {
        let id = SecretId::ConnectionToken(kind.to_owned());

        self.secrets.vault().secret(&id).ok().flatten()
    }

    /// False once the keychain refused: tokens kept from then on last for the run only.
    pub fn sealed(&self) -> bool {
        self.secrets.vault().sealed()
    }

    pub fn keep(
        &self,
        kind: &str,
        token: &str,
        account: Option<&ConnectionAccount>,
        settings: Option<Map<String, Value>>,
    ) -> Result<(), String> {
        let mut vault = self.secrets.vault();

        match &mut *self.records() {
            Records::Disk(connections) => connections
                .connect(&mut vault, kind, token, account, settings)
                .map_err(|error| error.to_string()),
            Records::Run(records) => {
                vault
                    .keep(&SecretId::ConnectionToken(kind.to_owned()), token)
                    .map_err(|error| error.to_string())?;
                records.insert(
                    kind.to_owned(),
                    Record {
                        account: account.cloned(),
                        settings: settings.unwrap_or_default(),
                    },
                );

                Ok(())
            }
        }
    }

    pub fn clear(&self, kind: &str) -> Result<(), String> {
        let mut vault = self.secrets.vault();

        match &mut *self.records() {
            Records::Disk(connections) => connections
                .clear(&mut vault, kind)
                .map_err(|error| error.to_string()),
            Records::Run(records) => {
                records.remove(kind);
                vault
                    .forget(&SecretId::ConnectionToken(kind.to_owned()))
                    .map_err(|error| error.to_string())
            }
        }
    }
}

impl Connected for Holder {
    fn held(&self, kind: &str) -> Option<HeldConnection> {
        let token = self.token(kind)?;
        let record = self.record(kind);

        Some(HeldConnection {
            token,
            account_id: record.account.map(|account| account.id),
            settings: record.settings,
        })
    }

    fn tunnels(&self) -> Option<Box<dyn Tunnels>> {
        let token = self.token(CLOUDFLARE)?;
        let account = self.record(CLOUDFLARE).account?;

        Some(self.providers.tunnels(&token, &account.id))
    }

    fn records(&self) -> Option<Box<dyn DnsRecords>> {
        let token = self.token(CLOUDFLARE)?;
        let account = self.record(CLOUDFLARE).account?;

        Some(self.providers.records(&token, &account.id))
    }

    fn repos(&self, token: &str) -> Result<Vec<GithubRepo>, String> {
        self.providers.repos(token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::connections::providers::Demo;

    fn account(id: &str) -> ConnectionAccount {
        ConnectionAccount {
            id: id.to_owned(),
            name: format!("{id} name"),
        }
    }

    #[test]
    fn a_kept_token_is_held_with_its_account_and_leaves_on_clear() {
        let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let holder = Holder::new(
            Records::Disk(Connections::new(folder.path())),
            Secrets::for_tests(),
            Arc::new(Demo::default()),
        );

        holder
            .keep("github", "ghp_example", Some(&account("17")), None)
            .unwrap_or_else(|error| panic!("{error}"));

        let held = holder.held("github");
        let written = std::fs::read_to_string(folder.path().join("github.json"))
            .unwrap_or_else(|error| panic!("{error}"));

        assert_eq!(
            held.map(|held| (held.token, held.account_id)),
            Some(("ghp_example".to_owned(), Some("17".to_owned())))
        );
        assert!(!written.contains("ghp_example"));

        holder
            .clear("github")
            .unwrap_or_else(|error| panic!("{error}"));

        assert!(holder.held("github").is_none());
        assert!(!holder.holds("github"));
    }

    #[test]
    fn tunnels_need_a_cloudflare_account_with_its_identifier() {
        let holder = Holder::new(
            Records::Run(BTreeMap::new()),
            Secrets::for_tests(),
            Arc::new(Demo::default()),
        );

        assert!(holder.tunnels().is_none());

        holder
            .keep(CLOUDFLARE, "cf-token", Some(&account("acc")), None)
            .unwrap_or_else(|error| panic!("{error}"));

        let tunnels = holder.tunnels();

        assert!(tunnels.is_some_and(|tunnels| tunnels.create("pupitre-atelier", "s").is_ok()));
    }

    #[test]
    fn dns_and_github_go_through_the_providers_the_connections_reach() {
        let holder = Holder::new(
            Records::Run(BTreeMap::new()),
            Secrets::for_tests(),
            Arc::new(Demo::default()),
        );

        assert!(Connected::records(&holder).is_none());

        holder
            .keep(CLOUDFLARE, "cf-token", Some(&account("acc")), None)
            .unwrap_or_else(|error| panic!("{error}"));

        let zone = Connected::records(&holder)
            .and_then(|records| records.zone_of("api.atelier.example").ok().flatten());

        assert!(zone.is_some());
        assert_eq!(holder.repos("ghp_example"), Ok(Vec::new()));
    }
}
