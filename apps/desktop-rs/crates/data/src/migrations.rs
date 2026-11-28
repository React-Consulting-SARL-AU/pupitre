use std::collections::HashSet;

use serde_json::Value;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::files::{JsonObject, StoreMigration};

pub const SERVERS_BASELINE: u64 = 3;

pub static SERVERS_MIGRATIONS: &[StoreMigration] = &[StoreMigration {
    id: 4,
    slug: "ssh-name-from-name",
    apply: ssh_name_from_name,
}];

pub const PREFERENCES_BASELINE: u64 = 1;

pub static PREFERENCES_MIGRATIONS: &[StoreMigration] = &[
    StoreMigration {
        id: 2,
        slug: "launch-at-login-default",
        apply: |document| boolean_default(document, "launchAtLogin"),
    },
    StoreMigration {
        id: 3,
        slug: "local-agents-default",
        apply: |document| boolean_default(document, "localAgents"),
    },
    StoreMigration {
        id: 4,
        slug: "local-agents-unattended-default",
        apply: |document| boolean_default(document, "localAgentsUnattended"),
    },
    StoreMigration {
        id: 5,
        slug: "zoom-default",
        apply: zoom_default,
    },
];

pub const FORWARDS_BASELINE: u64 = 1;

pub static FORWARDS_MIGRATIONS: &[StoreMigration] = &[StoreMigration {
    id: 2,
    slug: "kept-forwards-default",
    apply: kept_forwards_default,
}];

pub const ACCOUNT_BASELINE: u64 = 0;

pub static ACCOUNT_MIGRATIONS: &[StoreMigration] = &[
    StoreMigration {
        id: 1,
        slug: "organizations-listed",
        apply: listed_organizations,
    },
    StoreMigration {
        id: 2,
        slug: "subscription-carried",
        apply: carried_subscription,
    },
    StoreMigration {
        id: 3,
        slug: "license-renamed",
        apply: license_renamed,
    },
];

pub const CONNECTIONS_BASELINE: u64 = 0;

pub static CONNECTIONS_MIGRATIONS: &[StoreMigration] = &[StoreMigration {
    id: 1,
    slug: "account-id-name",
    apply: account_named,
}];

pub const TRANSFERS_BASELINE: u64 = 1;

pub static TRANSFERS_MIGRATIONS: &[StoreMigration] = &[];

pub const ACCESS_BASELINE: u64 = 0;

pub static ACCESS_MIGRATIONS: &[StoreMigration] = &[];

/// `memory.json`, the native app's own: what Electron kept in `localStorage`.
pub const MEMORY_BASELINE: u64 = 1;

pub static MEMORY_MIGRATIONS: &[StoreMigration] = &[];

fn boolean_default(mut document: JsonObject, key: &str) -> JsonObject {
    if !document.get(key).is_some_and(Value::is_boolean) {
        document.insert(key.to_owned(), Value::Bool(false));
    }

    document
}

/// The zoom arrived with the View menu's Zoom In / Zoom Out: a file from before reads at actual size.
fn zoom_default(mut document: JsonObject) -> JsonObject {
    if !document.get("zoom").is_some_and(Value::is_number) {
        document.insert("zoom".to_owned(), Value::from(1.));
    }

    document
}

fn kept_forwards_default(mut document: JsonObject) -> JsonObject {
    if !document.get("kept").is_some_and(Value::is_array) {
        document.insert("kept".to_owned(), Value::Array(Vec::new()));
    }

    document
}

fn present(value: Option<Value>) -> Option<Value> {
    value.filter(|held| !held.is_null())
}

fn with_identity(mut document: JsonObject, change: impl FnOnce(&mut JsonObject)) -> JsonObject {
    if let Some(Value::Object(identity)) = document.get_mut("identity") {
        change(identity);
    }

    document
}

/// A record written before the organizations were read back carries none.
fn listed_organizations(document: JsonObject) -> JsonObject {
    with_identity(document, |identity| {
        if !identity.get("organizations").is_some_and(Value::is_array) {
            identity.insert("organizations".to_owned(), Value::Array(Vec::new()));
        }
    })
}

/// A record written before the subscription was read back holds none.
fn carried_subscription(document: JsonObject) -> JsonObject {
    with_identity(document, |identity| {
        if !identity.contains_key("subscription") {
            identity.insert("subscription".to_owned(), Value::Null);
        }
    })
}

/// The subscription's seats meant a trial or the launch, which no licence grant carries: the next `/me` says what holds.
fn license_renamed(document: JsonObject) -> JsonObject {
    with_identity(document, |identity| {
        let entitlement = present(identity.shift_remove("entitlement"));
        let subscription = identity.shift_remove("subscription");

        let license = present(identity.get("license").cloned())
            .or(entitlement)
            .unwrap_or_else(|| Value::from("none"));
        let grant = present(identity.get("licenseGrant").cloned()).unwrap_or(Value::Null);
        let servers = present(identity.get("servers").cloned())
            .or_else(|| match subscription {
                Some(Value::Object(held)) => present(held.get("servers").cloned()),
                _ => None,
            })
            .unwrap_or(Value::Null);

        identity.insert("license".to_owned(), license);
        identity.insert("licenseGrant".to_owned(), grant);
        identity.insert("servers".to_owned(), servers);
    })
}

/// Cloudflare wrote `accountId`/`accountName` before every connection named its account `id`/`name`.
fn account_named(mut document: JsonObject) -> JsonObject {
    let Some(Value::Object(connection)) = document.get_mut("connection") else {
        return document;
    };

    if !connection.contains_key("accountId") && !connection.contains_key("accountName") {
        return document;
    }

    let account_id = connection.shift_remove("accountId");
    let account_name = connection.shift_remove("accountName");

    for (key, carried) in [("id", account_id), ("name", account_name)] {
        if let Some(value) = present(connection.get(key).cloned()).or(carried) {
            connection.insert(key.to_owned(), value);
        }
    }

    document
}

const NAME_LIMIT: usize = 63;

// Frozen copy of the rule: what the live slug does today may drift, a migration must not.
fn slug_of(name: &str) -> Option<String> {
    let lowered: String = name
        .nfd()
        .filter(|c| !is_combining_mark(*c))
        .collect::<String>()
        .to_lowercase();

    let mut dashed = String::new();
    let mut in_gap = false;

    for c in lowered.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' {
            dashed.push(c);
            in_gap = false;
        } else if !in_gap {
            dashed.push('-');
            in_gap = true;
        }
    }

    let trimmed: String = dashed.trim_matches('-').chars().take(NAME_LIMIT).collect();
    let slug = trimmed.trim_matches('-');

    (!slug.is_empty() && !slug.starts_with("pupitre-")).then(|| slug.to_owned())
}

fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(held)) => held.clone(),
        Some(Value::Null) | None => "undefined".to_owned(),
        Some(other) => other.to_string(),
    }
}

/// Each server keeps the SSH name it answered to before: its name, unless something earlier already held it.
fn ssh_name_from_name(mut document: JsonObject) -> JsonObject {
    let Some(Value::Array(listed)) = document.get("servers") else {
        return document;
    };

    let servers: Vec<JsonObject> = listed
        .iter()
        .filter_map(|server| server.as_object().cloned())
        .collect();

    let mut taken = HashSet::new();

    for server in &servers {
        let system = server.get("origin").and_then(Value::as_str) == Some("system");

        taken.insert(if system {
            text(server.get("host"))
        } else {
            format!("pupitre-{}", text(server.get("id")))
        });

        if let Some(slug) = server.get("slug").and_then(Value::as_str) {
            taken.insert(slug.to_owned());
        }
    }

    let carried = servers
        .into_iter()
        .map(|mut server| {
            let system = server.get("origin").and_then(Value::as_str) == Some("system");

            if system || server.get("slug").is_some_and(Value::is_string) {
                return Value::Object(server);
            }

            let slug = server.get("name").and_then(Value::as_str).and_then(slug_of);

            if let Some(slug) = slug.filter(|slug| !taken.contains(slug)) {
                taken.insert(slug.clone());
                server.insert("slug".to_owned(), Value::String(slug));
            }

            Value::Object(server)
        })
        .collect();

    document.insert("servers".to_owned(), Value::Array(carried));

    document
}
