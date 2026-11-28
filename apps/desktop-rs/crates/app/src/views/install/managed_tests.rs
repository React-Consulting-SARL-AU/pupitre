use std::collections::HashMap;
use std::sync::Mutex;

use super::*;

const SERVER: &str = "srv_1";

#[derive(Default)]
struct Account {
    /// Tunnel ids by name, as the account lists them.
    tunnels: Mutex<HashMap<String, String>>,
    calls: Mutex<Vec<String>>,
    /// The first creations refuse the name, as Cloudflare does while its listing lags.
    name_taken: Mutex<u32>,
}

struct Reach(Arc<Account>);

impl Tunnels for Reach {
    fn has(&self, id: &str) -> Result<bool, String> {
        Ok(lock(&self.0.tunnels).values().any(|held| held == id))
    }

    fn find(&self, name: &str) -> Result<Option<String>, String> {
        Ok(lock(&self.0.tunnels).get(name).cloned())
    }

    fn delete(&self, id: &str) -> Result<(), String> {
        lock(&self.0.calls).push(format!("delete {id}"));
        lock(&self.0.tunnels).retain(|_, held| held != id);
        Ok(())
    }

    fn create(&self, name: &str, _: &str) -> Result<String, String> {
        let mut refusals = lock(&self.0.name_taken);

        if *refusals > 0 {
            *refusals -= 1;
            lock(&self.0.tunnels).insert(name.to_owned(), "tun_lagging".to_owned());

            return Err("You already have a tunnel with this name".to_owned());
        }

        lock(&self.0.calls).push(format!("create {name}"));
        lock(&self.0.tunnels).insert(name.to_owned(), "tun_new".to_owned());
        Ok("tun_new".to_owned())
    }
}

fn lock<T>(held: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    held.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Default)]
struct Computer {
    held: HashMap<String, HeldConnection>,
    account: Arc<Account>,
}

impl Connected for Computer {
    fn held(&self, kind: &str) -> Option<HeldConnection> {
        self.held.get(kind).cloned()
    }

    fn tunnels(&self) -> Option<Box<dyn Tunnels>> {
        self.held
            .contains_key(CLOUDFLARE)
            .then(|| Box::new(Reach(self.account.clone())) as Box<dyn Tunnels>)
    }

    fn records(&self) -> Option<Box<dyn crate::views::project::dns::Records>> {
        None
    }

    fn repos(&self, _: &str) -> Result<Vec<platform::GithubRepo>, String> {
        Ok(Vec::new())
    }
}

fn connection(token: &str, account: &str, settings: Value) -> HeldConnection {
    HeldConnection {
        token: token.to_owned(),
        account_id: Some(account.to_owned()),
        settings: settings.as_object().cloned().unwrap_or_default(),
    }
}

fn computer(kinds: &[(&str, HeldConnection)]) -> Computer {
    Computer {
        held: kinds
            .iter()
            .map(|(kind, held)| ((*kind).to_owned(), held.clone()))
            .collect(),
        account: Arc::default(),
    }
}

fn manifests() -> Vec<Module> {
    serde_json::from_value(json!([
        {
            "id": "tool.neon", "category": "tools", "name": "Neon", "summary": "",
            "connection": "neon",
            "fields": [
                { "key": "api_key", "kind": "secret", "label": "", "managed": true },
                { "key": "org_id", "kind": "text", "label": "", "managed": true },
                { "key": "region", "kind": "text", "label": "" }
            ]
        },
        {
            "id": "tool.infisical", "category": "tools", "name": "Infisical", "summary": "",
            "connection": "infisical",
            "fields": [
                { "key": "client_secret", "kind": "secret", "label": "", "managed": true },
                { "key": "client_id", "kind": "text", "label": "", "managed": true },
                { "key": "site_url", "kind": "text", "label": "", "managed": true }
            ]
        },
        {
            "id": "exposure.cloudflare", "category": "exposure", "name": "Cloudflare", "summary": "",
            "connection": "cloudflare",
            "fields": [
                { "key": "tunnel_id", "kind": "text", "label": "", "managed": true },
                { "key": "tunnel_secret", "kind": "secret", "label": "", "managed": true }
            ]
        }
    ]))
    .unwrap_or_else(|error| panic!("{error}"))
}

fn ids(modules: &[&str]) -> Vec<String> {
    modules.iter().map(|id| (*id).to_owned()).collect()
}

fn values(
    modules: &[&str],
    computer: &Computer,
    exposure: Option<Exposure>,
    lenient: bool,
) -> Result<Managed, Unmanaged> {
    managed_values(
        SERVER,
        &ids(modules),
        &manifests(),
        computer,
        exposure,
        "s3cret",
        lenient,
    )
}

#[test]
fn an_account_gives_its_token_to_the_secret_and_its_identifier_or_setting_to_the_texts() {
    let computer = computer(&[
        ("neon", connection("neon-token", "org_9", json!({}))),
        (
            "infisical",
            connection(
                "inf-secret",
                "acct",
                json!({ "client_id": "cid", "site_url": "https://eu.infisical.com" }),
            ),
        ),
    ]);
    let managed = values(&["tool.neon", "tool.infisical"], &computer, None, false)
        .unwrap_or_else(|refusal| panic!("{refusal:?}"));

    assert_eq!(
        managed.secrets["tool.neon"],
        json!({ "api_key": "neon-token" })
    );
    assert_eq!(managed.config["tool.neon"], json!({ "org_id": "org_9" }));
    assert_eq!(
        managed.config["tool.infisical"],
        json!({ "client_id": "cid", "site_url": "https://eu.infisical.com" })
    );
}

#[test]
fn a_module_whose_account_is_absent_refuses_the_install_unless_the_machine_was_restored() {
    let computer = computer(&[]);

    assert_eq!(
        values(&["tool.neon"], &computer, None, false),
        Err(Unmanaged::Absent {
            kind: "neon".to_owned()
        })
    );
    assert_eq!(
        values(&["tool.neon"], &computer, None, true),
        Ok(Managed::default())
    );
    assert_eq!(
        values(
            &["exposure.cloudflare"],
            &computer,
            Some(Ok(String::new())),
            true
        ),
        Ok(Managed::default())
    );
}

#[test]
fn a_tunnel_the_account_still_holds_is_kept_and_sent_no_secret() {
    let computer = computer(&[("cloudflare", connection("cf", "acc_1", json!({})))]);

    lock(&computer.account.tunnels).insert("pupitre-srv_1".to_owned(), "tun_live".to_owned());

    let managed = values(
        &["exposure.cloudflare"],
        &computer,
        Some(Ok("tun_live".to_owned())),
        false,
    )
    .unwrap_or_else(|refusal| panic!("{refusal:?}"));

    assert_eq!(
        managed.config[CLOUDFLARE_EXPOSURE],
        json!({ "account_tag": "acc_1", "tunnel_id": "tun_live" })
    );
    assert!(managed.secrets.is_empty());
    assert!(lock(&computer.account.calls).is_empty());
}

#[test]
fn a_server_without_a_tunnel_gets_a_new_one_after_the_orphan_of_its_name_is_removed() {
    let computer = computer(&[("cloudflare", connection("cf", "acc_1", json!({})))]);

    lock(&computer.account.tunnels).insert("pupitre-srv_1".to_owned(), "tun_orphan".to_owned());

    let managed = values(
        &["exposure.cloudflare"],
        &computer,
        Some(Ok(String::new())),
        false,
    )
    .unwrap_or_else(|refusal| panic!("{refusal:?}"));

    assert_eq!(
        *lock(&computer.account.calls),
        vec!["delete tun_orphan", "create pupitre-srv_1"]
    );
    assert_eq!(
        managed.config[CLOUDFLARE_EXPOSURE],
        json!({ "account_tag": "acc_1", "tunnel_id": "tun_new" })
    );
    assert_eq!(
        managed.secrets[CLOUDFLARE_EXPOSURE],
        json!({ "tunnel_secret": "s3cret" })
    );
}

#[test]
fn a_name_cloudflare_still_lists_is_freed_then_taken() {
    let computer = computer(&[("cloudflare", connection("cf", "acc_1", json!({})))]);

    *lock(&computer.account.name_taken) = 1;

    let managed = values(
        &["exposure.cloudflare"],
        &computer,
        Some(Ok(String::new())),
        false,
    );

    assert!(managed.is_ok());
    assert_eq!(
        *lock(&computer.account.calls),
        vec!["delete tun_lagging", "create pupitre-srv_1"]
    );
}

#[test]
fn a_server_that_could_not_say_its_tunnel_keeps_it() {
    let computer = computer(&[("cloudflare", connection("cf", "acc_1", json!({})))]);
    let refused = values(
        &["exposure.cloudflare"],
        &computer,
        Some(Err("timeout".to_owned())),
        false,
    );

    assert_eq!(
        refused,
        Err(Unmanaged::ExposureUnread {
            reason: "timeout".to_owned()
        })
    );
    assert!(lock(&computer.account.calls).is_empty());
}

#[test]
fn the_backup_module_takes_its_bucket_and_its_key() {
    let bucket = json!({ "bucket": "nightly", "endpoint": "https://s3.example.com" });
    let computer = computer(&[("backup", connection("s3-key", "nightly", bucket.clone()))]);
    let managed = values(&[BACKUP_MODULE], &computer, None, false)
        .unwrap_or_else(|refusal| panic!("{refusal:?}"));

    assert_eq!(managed.config[BACKUP_MODULE], bucket);
    assert_eq!(
        managed.secrets[BACKUP_MODULE],
        json!({ "secret_access_key": "s3-key" })
    );
}

#[test]
fn weighing_sends_no_secret_and_opens_no_tunnel() {
    let computer = computer(&[
        ("neon", connection("neon-token", "org_9", json!({}))),
        ("cloudflare", connection("cf", "acc_1", json!({}))),
    ]);
    let weighed = weighed_values(
        &ids(&["tool.neon", "tool.infisical", "exposure.cloudflare"]),
        &manifests(),
        &computer,
    );

    assert_eq!(
        weighed,
        merged(
            Map::new(),
            &json!({ "tool.neon": { "org_id": "org_9" } })
                .as_object()
                .cloned()
                .unwrap_or_default()
        )
    );
    assert!(lock(&computer.account.calls).is_empty());
}

#[test]
fn managed_values_join_what_was_typed_module_by_module() {
    let typed = json!({ "tool.neon": { "region": "eu" }, "db.mysql": { "engine": "mariadb" } });
    let given = json!({ "tool.neon": { "org_id": "org_9" } });
    let joined = merged(
        typed.as_object().cloned().unwrap_or_default(),
        given.as_object().unwrap_or(&Map::new()),
    );

    assert_eq!(
        Value::Object(joined),
        json!({ "tool.neon": { "region": "eu", "org_id": "org_9" }, "db.mysql": { "engine": "mariadb" } })
    );
}
