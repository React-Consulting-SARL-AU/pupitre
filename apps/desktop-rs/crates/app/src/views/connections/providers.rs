use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use platform::{
    CheckError, CloudflareApi, CloudflareZone, ConnectionAccount, ConnectionCheck, Endpoints,
    GithubRepo, ProviderError, accounts_of_token, check_token, github_repos,
};

use crate::views::connections::descriptors::CLOUDFLARE;
use crate::views::install::managed::Tunnels;
use crate::views::project::dns::{MemoryRecords, Records};

pub type Settings = BTreeMap<String, String>;

/// The providers' own APIs, asked from this computer only; the token never reaches a server through here.
pub trait Providers: Send + Sync {
    /// `None` for a provider with nothing to ask.
    fn accounts(
        &self,
        kind: &str,
        token: &str,
        settings: &Settings,
    ) -> Result<Option<Vec<ConnectionAccount>>, ProviderError>;

    fn check(
        &self,
        kind: &str,
        token: &str,
        held: Option<&str>,
        settings: &Settings,
    ) -> Result<ConnectionCheck, CheckError>;

    fn zones(&self, token: &str, account: &str) -> Result<Vec<CloudflareZone>, ProviderError>;

    fn tunnels(&self, token: &str, account: &str) -> Box<dyn Tunnels>;

    fn records(&self, token: &str, account: &str) -> Box<dyn Records>;

    /// The provider's own sentence on a refusal, never the token.
    fn repos(&self, token: &str) -> Result<Vec<GithubRepo>, String>;
}

/// The providers on the internet, or a local fake server in a test.
pub struct Public(pub Endpoints);

impl Providers for Public {
    fn accounts(
        &self,
        kind: &str,
        token: &str,
        settings: &Settings,
    ) -> Result<Option<Vec<ConnectionAccount>>, ProviderError> {
        accounts_of_token(&self.0, kind, token, settings)
    }

    fn check(
        &self,
        kind: &str,
        token: &str,
        held: Option<&str>,
        settings: &Settings,
    ) -> Result<ConnectionCheck, CheckError> {
        check_token(&self.0, kind, token, held, settings)
    }

    fn zones(&self, token: &str, account: &str) -> Result<Vec<CloudflareZone>, ProviderError> {
        CloudflareApi::new(&self.0, token, account).zones()
    }

    fn tunnels(&self, token: &str, account: &str) -> Box<dyn Tunnels> {
        Box::new(CloudflareTunnels(CloudflareApi::new(
            &self.0, token, account,
        )))
    }

    fn records(&self, token: &str, account: &str) -> Box<dyn Records> {
        Box::new(CloudflareApi::new(&self.0, token, account))
    }

    fn repos(&self, token: &str) -> Result<Vec<GithubRepo>, String> {
        github_repos(&self.0, token).map_err(|error| error.message)
    }
}

struct CloudflareTunnels(CloudflareApi);

impl Tunnels for CloudflareTunnels {
    fn has(&self, id: &str) -> Result<bool, String> {
        self.0.has_tunnel(id).map_err(|error| error.message)
    }

    fn find(&self, name: &str) -> Result<Option<String>, String> {
        self.0.find_tunnel(name).map_err(|error| error.message)
    }

    fn delete(&self, id: &str) -> Result<(), String> {
        self.0.delete_tunnel(id).map_err(|error| error.message)
    }

    fn create(&self, name: &str, secret: &str) -> Result<String, String> {
        self.0
            .create_tunnel(name, secret)
            .map_err(|error| error.message)
    }
}

/// `--demo` answers for every provider from here, so connecting reaches nobody.
#[derive(Default)]
pub struct Demo {
    tunnels: std::sync::Arc<Mutex<BTreeSet<String>>>,
}

const DEMO_ZONES: [&str; 2] = ["atelier.example", "studio.example"];

fn account(id: &str, name: &str) -> ConnectionAccount {
    ConnectionAccount {
        id: id.to_owned(),
        name: name.to_owned(),
    }
}

impl Providers for Demo {
    fn accounts(
        &self,
        kind: &str,
        _: &str,
        settings: &Settings,
    ) -> Result<Option<Vec<ConnectionAccount>>, ProviderError> {
        Ok(match kind {
            "1password" => None,
            CLOUDFLARE | "wrangler" => Some(vec![
                account("4f1c9a07d2b8e3a6", "Atelier Studio"),
                account("9b2e6d41c07f5a18", "Personal"),
            ]),
            "infisical" => {
                let client = settings.get("client_id").cloned().unwrap_or_default();

                Some(vec![account(&client, "pupitre-atelier")])
            }
            _ => Some(vec![account(&format!("{kind}-7731"), "atelier-studio")]),
        })
    }

    fn check(
        &self,
        kind: &str,
        token: &str,
        held: Option<&str>,
        settings: &Settings,
    ) -> Result<ConnectionCheck, CheckError> {
        let Some(accounts) = self.accounts(kind, token, settings).unwrap_or_default() else {
            return Ok(ConnectionCheck::Unaskable);
        };

        accounts
            .into_iter()
            .find(|one| held.is_none_or(|held| one.id == held))
            .map(ConnectionCheck::Answered)
            .ok_or_else(|| CheckError::AccountGone {
                kind: kind.to_owned(),
                account: held.unwrap_or_default().to_owned(),
            })
    }

    fn zones(&self, _: &str, _: &str) -> Result<Vec<CloudflareZone>, ProviderError> {
        Ok(DEMO_ZONES
            .iter()
            .enumerate()
            .map(|(index, name)| CloudflareZone {
                id: format!("zone-{index}"),
                name: (*name).to_owned(),
            })
            .collect())
    }

    fn tunnels(&self, _: &str, _: &str) -> Box<dyn Tunnels> {
        Box::new(DemoTunnels(self.tunnels.clone()))
    }

    fn records(&self, _: &str, _: &str) -> Box<dyn Records> {
        Box::new(MemoryRecords::with_zone(DEMO_ZONES[0]))
    }

    fn repos(&self, _: &str) -> Result<Vec<GithubRepo>, String> {
        Ok(Vec::new())
    }
}

struct DemoTunnels(std::sync::Arc<Mutex<BTreeSet<String>>>);

impl DemoTunnels {
    fn held(&self) -> std::sync::MutexGuard<'_, BTreeSet<String>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Tunnels for DemoTunnels {
    fn has(&self, id: &str) -> Result<bool, String> {
        Ok(self.held().contains(id))
    }

    fn find(&self, name: &str) -> Result<Option<String>, String> {
        let id = format!("tunnel-{name}");

        Ok(self.held().contains(&id).then_some(id))
    }

    fn delete(&self, id: &str) -> Result<(), String> {
        self.held().remove(id);
        Ok(())
    }

    fn create(&self, name: &str, _: &str) -> Result<String, String> {
        let id = format!("tunnel-{name}");

        self.held().insert(id.clone());
        Ok(id)
    }
}
