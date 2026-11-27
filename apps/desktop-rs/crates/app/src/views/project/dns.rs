//! Electron's `tunnel-run.ts` records part: the app holds the Cloudflare token, so it writes the DNS records
//! for the routes the agent serves, and lets go of a name a project no longer carries. Only the records the
//! app marked as its own are ever touched.

use std::sync::Arc;

use agent_client::{AgentClient, Call, CallError};
use contract::AgentError;
use contract::schema::{TunnelSyncResult, TunnelSyncResultProvider};
use gpui::{App, AppContext, AsyncApp, Global};
use platform::{CloudflareApi, CloudflareZone, DnsRecord, Endpoints, RECORD_COMMENT};
use serde_json::json;

use crate::i18n::{Strings, fill};
use crate::runtime::{Runtime, Source};
use crate::views::install::managed::{CLOUDFLARE_EXPOSURE, provided};

const CLOUDFLARE: &str = "cloudflare";

/// The DNS records of the connected Cloudflare account; each error is the provider's own sentence.
pub trait Records: Send {
    fn zone_of(&self, domain: &str) -> Result<Option<CloudflareZone>, String>;
    fn find(&self, zone: &str, fqdn: &str) -> Result<Option<DnsRecord>, String>;
    fn create(&self, zone: &str, fqdn: &str, content: &str) -> Result<(), String>;
    fn update(&self, zone: &str, id: &str, content: &str) -> Result<(), String>;
    fn delete(&self, zone: &str, id: &str) -> Result<(), String>;
}

impl Records for CloudflareApi {
    fn zone_of(&self, domain: &str) -> Result<Option<CloudflareZone>, String> {
        CloudflareApi::zone_of(self, domain).map_err(|error| error.message)
    }

    fn find(&self, zone: &str, fqdn: &str) -> Result<Option<DnsRecord>, String> {
        self.find_record(zone, fqdn).map_err(|error| error.message)
    }

    fn create(&self, zone: &str, fqdn: &str, content: &str) -> Result<(), String> {
        self.create_record(zone, fqdn, content)
            .map_err(|error| error.message)
    }

    fn update(&self, zone: &str, id: &str, content: &str) -> Result<(), String> {
        self.update_record(zone, id, content)
            .map_err(|error| error.message)
    }

    fn delete(&self, zone: &str, id: &str) -> Result<(), String> {
        self.delete_record(zone, id).map_err(|error| error.message)
    }
}

/// Where the account's records are reached; the connections own the token, a test hands in a fake.
pub trait Reach: Send + Sync {
    fn records(&self, cx: &App) -> Option<Box<dyn Records>>;
}

/// The Cloudflare account connected on this computer, through the connections' seam.
struct Connected;

impl Reach for Connected {
    fn records(&self, cx: &App) -> Option<Box<dyn Records>> {
        let held = provided(cx)?.held(CLOUDFLARE)?;
        let account = held.account_id?;

        Some(Box::new(CloudflareApi::new(
            &Endpoints::public(),
            &held.token,
            &account,
        )))
    }
}

pub struct Reached(pub Arc<dyn Reach>);

impl Global for Reached {}

/// The demo's own Cloudflare account, in memory, already holding the recorded names.
pub const DEMO_ZONE: &str = "atelier.example";
pub const DEMO_TUNNEL: &str = "8d2f4c1e-demo";

pub fn records(cx: &mut App) -> Option<Box<dyn Records>> {
    if let Some(reached) = cx.try_global::<Reached>() {
        return reached.0.clone().records(cx);
    }

    if Runtime::get(cx).source == Source::Demo {
        let account = MemoryRecords::with_zone(DEMO_ZONE);

        for hostname in ["flyleaf-api", "api-intranet", "intranet"] {
            account.hold(
                &format!("{hostname}.{DEMO_ZONE}"),
                &format!("{DEMO_TUNNEL}.cfargotunnel.com"),
                Some(RECORD_COMMENT),
            );
        }

        cx.set_global(Reached(Arc::new(account)));

        return records(cx);
    }

    Connected.records(cx)
}

/// The tunnel the server runs and the domain it publishes, as `exposure.cloudflare` stores them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerExposure {
    pub tunnel_id: String,
    pub domain: String,
}

/// A refusal is never "no tunnel": `Err` carries why the server could not say.
pub type Exposure = Result<Option<ServerExposure>, String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unsynced {
    Absent,
    Foreign { hostname: String, domain: String },
    ZoneUnknown { domain: String },
    Taken { hostname: String },
    Call { reason: String },
}

impl Unsynced {
    pub fn worded(&self, strings: &Strings) -> CallError {
        let words = &strings.project_config;
        let (message, fix) = match self {
            Self::Absent => (
                fill(strings.install.connection_absent, &[("kind", CLOUDFLARE)]),
                strings.install.connection_absent_fix.to_owned(),
            ),
            Self::Foreign { hostname, domain } => {
                let values = [("hostname", hostname.as_str()), ("domain", domain.as_str())];

                (
                    fill(words.route_foreign, &values),
                    fill(words.route_foreign_fix, &values),
                )
            }
            Self::ZoneUnknown { domain } => (
                fill(words.zone_unknown, &[("domain", domain)]),
                words.zone_unknown_fix.to_owned(),
            ),
            Self::Taken { hostname } => (
                fill(words.record_taken, &[("hostname", hostname)]),
                words.record_taken_fix.to_owned(),
            ),
            Self::Call { reason } => (
                fill(
                    strings.install.connection_call,
                    &[("kind", CLOUDFLARE), ("reason", reason)],
                ),
                strings.install.connection_call_fix.to_owned(),
            ),
        };
        let mut error = AgentError::new("bad_request", message);

        error.fix = Some(fix);
        CallError::Agent(Box::new(error))
    }
}

fn under(hostname: &str, domain: &str) -> bool {
    let host = hostname.to_lowercase();
    let zone = domain.to_lowercase();

    host == zone || host.ends_with(&format!(".{zone}"))
}

fn owned(record: &DnsRecord) -> bool {
    record.comment.as_deref() == Some(RECORD_COMMENT)
}

/// How many records were written or repointed; one already right is left alone.
pub fn sync_records(
    records: Option<&dyn Records>,
    exposure: Exposure,
    hostnames: &[String],
) -> Result<usize, Unsynced> {
    let records = records.ok_or(Unsynced::Absent)?;
    let exposure = exposure.map_err(|reason| Unsynced::Call { reason })?;
    let Some(exposure) = exposure.filter(|exposure| !exposure.tunnel_id.is_empty()) else {
        return Err(Unsynced::Absent);
    };

    // The token covers every zone of the account: a route outside the server's domain must not write there.
    if let Some(foreign) = hostnames
        .iter()
        .find(|hostname| !under(hostname, &exposure.domain))
    {
        return Err(Unsynced::Foreign {
            hostname: foreign.clone(),
            domain: exposure.domain,
        });
    }

    let call = |reason: String| Unsynced::Call { reason };
    let zone = records
        .zone_of(&exposure.domain)
        .map_err(call)?
        .ok_or_else(|| Unsynced::ZoneUnknown {
            domain: exposure.domain.clone(),
        })?;
    let target = format!("{}.cfargotunnel.com", exposure.tunnel_id);
    let mut touched = 0;

    for hostname in hostnames {
        let existing = records.find(&zone.id, hostname).map_err(call)?;

        match existing {
            Some(record) if record.content == target => continue,
            Some(record) if !owned(&record) => {
                return Err(Unsynced::Taken {
                    hostname: hostname.clone(),
                });
            }
            Some(record) => records
                .update(&zone.id, &record.id, &target)
                .map_err(call)?,
            None => records.create(&zone.id, hostname, &target).map_err(call)?,
        }

        touched += 1;
    }

    Ok(touched)
}

/// A name left behind still answers, with nothing behind it; one the app did not write stays.
pub fn drop_record(
    records: Option<&dyn Records>,
    exposure: &Exposure,
    hostname: &str,
) -> Result<(), String> {
    let Some(records) = records else {
        return Ok(());
    };
    let Some(exposure) = exposure.clone()? else {
        return Ok(());
    };

    if exposure.domain.is_empty() || !under(hostname, &exposure.domain) {
        return Ok(());
    }

    let Some(zone) = records.zone_of(&exposure.domain)? else {
        return Ok(());
    };

    match records.find(&zone.id, hostname)? {
        Some(record) if owned(&record) => records.delete(&zone.id, &record.id),
        _ => Ok(()),
    }
}

async fn exposure_of(client: &AgentClient, server: &str) -> Exposure {
    let answer = client
        .request(
            server,
            "module.config",
            Some(json!({ "id": CLOUDFLARE_EXPOSURE })),
            Call::new(),
        )
        .await
        .map_err(|error| error.to_string())?;
    let text = |key: &str| {
        answer["values"][key]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };
    let (tunnel_id, domain) = (text("tunnel_id"), text("domain"));

    Ok((!tunnel_id.is_empty() || !domain.is_empty())
        .then_some(ServerExposure { tunnel_id, domain }))
}

/// `tunnel.sync`, then the records for every route it serves when the tunnel is Cloudflare's.
pub async fn publish(
    client: Arc<AgentClient>,
    server: String,
    records: Option<Box<dyn Records>>,
    strings: &'static Strings,
    cx: &AsyncApp,
) -> Result<usize, CallError> {
    let synced = client
        .call::<TunnelSyncResult>(&server, "tunnel.sync", json!({}), Call::new())
        .await?;

    if synced.provider != Some(TunnelSyncResultProvider::Cloudflare) {
        return Ok(0);
    }

    let exposure = exposure_of(&client, &server).await;
    let hostnames: Vec<String> = synced
        .routes
        .into_iter()
        .map(|route| route.hostname)
        .collect();

    cx.background_spawn(async move {
        sync_records(records.as_deref(), exposure, &hostnames)
            .map_err(|unsynced| unsynced.worded(strings))
    })
    .await
}

/// The names a project dropped or left with; a record the provider refused to delete stays, and is said in the log.
pub async fn release(
    client: Arc<AgentClient>,
    server: String,
    records: Option<Box<dyn Records>>,
    hostnames: Vec<String>,
    cx: &AsyncApp,
) {
    if hostnames.is_empty() || records.is_none() {
        return;
    }

    let exposure = exposure_of(&client, &server).await;

    cx.background_spawn(async move {
        for hostname in &hostnames {
            if let Err(reason) = drop_record(records.as_deref(), &exposure, hostname) {
                log::warn!(
                    "tunnel record-kept {hostname}: {reason} (delete the record from the Cloudflare dashboard)"
                );
            }
        }
    })
    .await;
}

pub use memory::MemoryRecords;

mod memory {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex, PoisonError};

    use super::*;

    #[derive(Default)]
    pub struct Account {
        pub zones: Vec<CloudflareZone>,
        pub records: BTreeMap<String, DnsRecord>,
        pub calls: Vec<String>,
    }

    /// One Cloudflare account in memory, for the demo and the tests; clones share it.
    #[derive(Clone, Default)]
    pub struct MemoryRecords(pub Arc<Mutex<Account>>);

    impl MemoryRecords {
        pub fn with_zone(name: &str) -> Self {
            let fake = Self::default();

            fake.account().zones.push(CloudflareZone {
                id: "zone-1234".into(),
                name: name.into(),
            });
            fake
        }

        pub fn account(&self) -> std::sync::MutexGuard<'_, Account> {
            self.0.lock().unwrap_or_else(PoisonError::into_inner)
        }

        pub fn hold(&self, fqdn: &str, content: &str, comment: Option<&str>) {
            let mut account = self.account();
            let id = format!("r-{}", account.records.len() + 1);

            account.records.insert(
                fqdn.into(),
                DnsRecord {
                    id,
                    content: content.into(),
                    comment: comment.map(str::to_owned),
                },
            );
        }
    }

    impl Records for MemoryRecords {
        fn zone_of(&self, domain: &str) -> Result<Option<CloudflareZone>, String> {
            let wanted = domain.to_lowercase();

            Ok(self
                .account()
                .zones
                .iter()
                .find(|zone| wanted == zone.name || wanted.ends_with(&format!(".{}", zone.name)))
                .cloned())
        }

        fn find(&self, _: &str, fqdn: &str) -> Result<Option<DnsRecord>, String> {
            Ok(self.account().records.get(fqdn).cloned())
        }

        fn create(&self, zone: &str, fqdn: &str, content: &str) -> Result<(), String> {
            let mut account = self.account();
            let id = format!("r-{}", account.records.len() + 1);

            account.calls.push(format!("createRecord {zone} {fqdn}"));
            account.records.insert(
                fqdn.into(),
                DnsRecord {
                    id,
                    content: content.into(),
                    comment: Some(RECORD_COMMENT.into()),
                },
            );
            Ok(())
        }

        fn update(&self, zone: &str, id: &str, content: &str) -> Result<(), String> {
            let mut account = self.account();

            account.calls.push(format!("updateRecord {zone} {id}"));

            for record in account.records.values_mut() {
                if record.id == id {
                    record.content = content.into();
                }
            }

            Ok(())
        }

        fn delete(&self, zone: &str, id: &str) -> Result<(), String> {
            let mut account = self.account();

            account.calls.push(format!("deleteRecord {zone} {id}"));
            account.records.retain(|_, record| record.id != id);
            Ok(())
        }
    }

    impl Reach for MemoryRecords {
        fn records(&self, _: &App) -> Option<Box<dyn Records>> {
            Some(Box::new(self.clone()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::MemoryRecords as FakeRecords;
    use super::*;

    fn exposure(domain: &str, tunnel: &str) -> Exposure {
        Ok(Some(ServerExposure {
            tunnel_id: tunnel.into(),
            domain: domain.into(),
        }))
    }

    fn names(hostnames: &[&str]) -> Vec<String> {
        hostnames.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn records_stay_under_the_domain_the_server_publishes() {
        let fake = FakeRecords::with_zone("flyleaf.dev");

        let refused = sync_records(
            Some(&fake),
            exposure("flyleaf.dev", "t-1"),
            &names(&["app.flyleaf.dev", "app.flyleaf.dev.evil.test"]),
        );

        assert_eq!(
            refused,
            Err(Unsynced::Foreign {
                hostname: "app.flyleaf.dev.evil.test".into(),
                domain: "flyleaf.dev".into(),
            })
        );
        assert!(fake.account().records.is_empty());
        assert!(fake.account().calls.is_empty());
    }

    #[test]
    fn records_point_at_the_tunnel_in_the_zone_of_the_domain() {
        let fake = FakeRecords::with_zone("flyleaf.dev");

        let written = sync_records(
            Some(&fake),
            exposure("dev.flyleaf.dev", "t-1"),
            &names(&["app.dev.flyleaf.dev"]),
        );

        assert_eq!(written, Ok(1));
        assert_eq!(
            fake.account().records["app.dev.flyleaf.dev"].content,
            "t-1.cfargotunnel.com"
        );
    }

    #[test]
    fn a_record_on_a_vanished_tunnel_is_repointed_and_a_right_one_left_alone() {
        let fake = FakeRecords::with_zone("flyleaf.dev");

        fake.hold("app.flyleaf.dev", "t-old.cfargotunnel.com", Some("pupitre"));

        assert_eq!(
            sync_records(
                Some(&fake),
                exposure("flyleaf.dev", "t-new"),
                &names(&["app.flyleaf.dev"])
            ),
            Ok(1)
        );
        assert!(
            fake.account()
                .calls
                .contains(&"updateRecord zone-1234 r-1".to_owned())
        );
        assert_eq!(
            sync_records(
                Some(&fake),
                exposure("flyleaf.dev", "t-new"),
                &names(&["app.flyleaf.dev"])
            ),
            Ok(0)
        );
    }

    #[test]
    fn a_name_held_by_a_record_pupitre_did_not_write_is_refused_untouched() {
        let fake = FakeRecords::with_zone("flyleaf.dev");

        fake.hold("app.flyleaf.dev", "203.0.113.10", None);

        assert_eq!(
            sync_records(
                Some(&fake),
                exposure("flyleaf.dev", "t-1"),
                &names(&["app.flyleaf.dev"])
            ),
            Err(Unsynced::Taken {
                hostname: "app.flyleaf.dev".into()
            })
        );
        assert!(fake.account().calls.is_empty());
        assert_eq!(
            fake.account().records["app.flyleaf.dev"].content,
            "203.0.113.10"
        );
    }

    #[test]
    fn a_domain_outside_the_account_a_missing_tunnel_or_account_are_refused() {
        let fake = FakeRecords::with_zone("flyleaf.dev");
        let hostnames = names(&["app.ailleurs.example"]);

        assert_eq!(
            sync_records(Some(&fake), exposure("ailleurs.example", "t-1"), &hostnames),
            Err(Unsynced::ZoneUnknown {
                domain: "ailleurs.example".into()
            })
        );
        assert_eq!(
            sync_records(Some(&fake), Ok(None), &hostnames),
            Err(Unsynced::Absent)
        );
        assert_eq!(
            sync_records(None, exposure("flyleaf.dev", "t-1"), &hostnames),
            Err(Unsynced::Absent)
        );
        assert_eq!(
            sync_records(Some(&fake), Err("channel closed".into()), &hostnames),
            Err(Unsynced::Call {
                reason: "channel closed".into()
            })
        );
    }

    #[test]
    fn a_dropped_name_goes_and_a_foreign_or_outside_one_stays() {
        let fake = FakeRecords::with_zone("flyleaf.dev");
        let held = exposure("flyleaf.dev", "t-1");

        fake.hold("app.flyleaf.dev", "t-1.cfargotunnel.com", Some("pupitre"));
        fake.hold(
            "api-app.flyleaf.dev",
            "t-1.cfargotunnel.com",
            Some("pupitre"),
        );
        fake.hold("dev.flyleaf.dev", "203.0.113.10", None);

        assert_eq!(
            drop_record(Some(&fake), &held, "api-app.flyleaf.dev"),
            Ok(())
        );
        assert_eq!(drop_record(Some(&fake), &held, "dev.flyleaf.dev"), Ok(()));
        assert_eq!(drop_record(Some(&fake), &held, "app.elsewhere.org"), Ok(()));

        let kept: Vec<String> = fake.account().records.keys().cloned().collect();

        assert_eq!(kept, ["app.flyleaf.dev", "dev.flyleaf.dev"]);
        assert_eq!(fake.account().calls, ["deleteRecord zone-1234 r-2"]);
    }

    #[test]
    fn every_refusal_reads_in_the_screens_words() {
        let strings = crate::i18n::Locale::En.strings();
        let CallError::Agent(said) = (Unsynced::Taken {
            hostname: "app.flyleaf.dev".into(),
        })
        .worded(strings) else {
            panic!("not an agent error");
        };

        assert_eq!(
            said.message,
            "app.flyleaf.dev is already held by a DNS record Pupitre did not write."
        );
        assert!(
            said.fix
                .is_some_and(|fix| fix.contains("another subdomain"))
        );
    }
}
