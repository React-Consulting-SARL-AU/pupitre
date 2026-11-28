#![allow(clippy::unwrap_used)]

use pupitre_data::files::{JsonObject, migrate};
use pupitre_data::migrations::{
    ACCOUNT_MIGRATIONS, CONNECTIONS_MIGRATIONS, FORWARDS_MIGRATIONS, PREFERENCES_MIGRATIONS,
    SERVERS_MIGRATIONS,
};
use serde_json::{Value, json};

fn object(value: Value) -> JsonObject {
    value.as_object().cloned().unwrap()
}

fn held() -> JsonObject {
    object(json!({
        "active": "srv-1",
        "servers": [
            { "host": "203.0.113.10", "id": "srv-1", "name": "Atelier d'Été", "origin": "app" },
            { "host": "203.0.113.11", "id": "srv-2", "name": "atelier-d-ete", "origin": "app" },
            { "host": "dev-vps", "id": "srv-3", "name": "Poste", "origin": "system" },
            { "host": "203.0.113.12", "id": "srv-4", "name": "dev-vps", "origin": "app" },
            { "host": "203.0.113.13", "id": "srv-5", "name": "···", "origin": "app", "stale": 1 }
        ],
        "version": 3
    }))
}

fn slugs(document: &JsonObject) -> Vec<Option<String>> {
    document["servers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|server| {
            server
                .get("slug")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect()
}

#[test]
fn gives_each_server_the_ssh_name_it_carried_derived_from_its_name() {
    let migrated = migrate(held(), SERVERS_MIGRATIONS);

    assert_eq!(migrated.applied, vec![4]);
    assert_eq!(
        slugs(&migrated.document),
        vec![Some("atelier-d-ete".to_owned()), None, None, None, None]
    );
}

#[test]
fn carries_unnamed_fields_and_does_not_come_back_to_them() {
    let migrated = migrate(held(), SERVERS_MIGRATIONS);

    assert_eq!(migrated.document["servers"][4]["stale"], json!(1));

    let again = migrate(migrated.document.clone(), SERVERS_MIGRATIONS);

    assert!(again.applied.is_empty());
    assert_eq!(again.document, migrated.document);
}

#[test]
fn leaves_the_ssh_name_a_server_already_carries() {
    let migrated = migrate(
        object(json!({
            "servers": [{ "host": "203.0.113.10", "id": "srv-1", "name": "Atelier", "origin": "app", "slug": "prod" }],
            "version": 3
        })),
        SERVERS_MIGRATIONS,
    );

    assert_eq!(slugs(&migrated.document), vec![Some("prod".to_owned())]);
}

#[test]
fn does_not_bother_with_a_file_without_a_list() {
    let migrated = migrate(object(json!({ "active": null })), SERVERS_MIGRATIONS);

    assert_eq!(
        Value::Object(migrated.document),
        json!({ "active": null, "version": 4 })
    );
}

#[test]
fn gives_organizations_to_an_identity_written_before_they_were_read() {
    let migrated = migrate(
        object(json!({ "identity": { "email": "moi@example.com", "id": "u_1" } })),
        ACCOUNT_MIGRATIONS,
    );

    assert_eq!(migrated.document["identity"]["organizations"], json!([]));
}

#[test]
fn does_not_touch_an_identity_that_already_carries_organizations() {
    let migrated = migrate(
        object(json!({ "identity": { "id": "u_1", "organizations": [{ "id": "org_1" }] } })),
        ACCOUNT_MIGRATIONS,
    );

    assert_eq!(
        migrated.document["identity"]["organizations"],
        json!([{ "id": "org_1" }])
    );
}

#[test]
fn does_not_bother_with_a_record_without_an_identity() {
    let migrated = migrate(object(json!({ "device": null })), ACCOUNT_MIGRATIONS);

    assert!(!migrated.document.contains_key("identity"));
    assert_eq!(migrated.revision, 3);
}

#[test]
fn gives_a_null_subscription_to_an_identity_written_before_it_was_read() {
    let migrated = migrate(
        object(json!({ "identity": { "id": "u_1", "organizations": [] }, "version": 1 })),
        &ACCOUNT_MIGRATIONS[..2],
    );

    assert_eq!(migrated.applied, vec![2]);
    assert_eq!(migrated.document["identity"]["subscription"], Value::Null);
}

#[test]
fn names_the_right_of_use_a_licence_and_keeps_the_subscriptions_servers() {
    let held = object(json!({
        "identity": {
            "entitlement": "valid",
            "id": "u_1",
            "legacy": 1,
            "organizations": [],
            "subscription": {
                "current_period_end": null,
                "servers": { "limit": 1, "used": 1 },
                "status": "active",
                "trial_ends_at": null
            }
        },
        "version": 2
    }));

    let migrated = migrate(held, ACCOUNT_MIGRATIONS);

    assert_eq!(migrated.applied, vec![3]);
    assert_eq!(
        migrated.document["identity"],
        json!({
            "id": "u_1",
            "legacy": 1,
            "license": "valid",
            "licenseGrant": null,
            "organizations": [],
            "servers": { "limit": 1, "used": 1 }
        })
    );

    let again = migrate(migrated.document.clone(), ACCOUNT_MIGRATIONS);

    assert!(again.applied.is_empty());
    assert_eq!(again.document, migrated.document);
}

#[test]
fn gives_null_servers_to_an_identity_without_a_subscription() {
    let migrated = migrate(
        object(json!({
            "identity": { "entitlement": "suspended", "id": "u_1", "organizations": [], "subscription": null },
            "version": 2
        })),
        ACCOUNT_MIGRATIONS,
    );

    assert_eq!(
        migrated.document["identity"],
        json!({ "id": "u_1", "license": "suspended", "licenseGrant": null, "organizations": [], "servers": null })
    );
}

#[test]
fn carries_an_identity_of_the_very_first_shape_all_the_way_to_the_licence() {
    let migrated = migrate(
        object(json!({ "identity": { "entitlement": "grace", "id": "u_1" } })),
        ACCOUNT_MIGRATIONS,
    );

    assert_eq!(
        migrated.document["identity"],
        json!({ "id": "u_1", "license": "grace", "licenseGrant": null, "organizations": [], "servers": null })
    );
}

#[test]
fn names_id_and_name_the_account_cloudflare_wrote_as_account_id_and_account_name() {
    let migrated = migrate(
        object(json!({
            "connection": { "accountId": "acc-1", "accountName": "Atelier", "legacy": 1 },
            "settings": { "zone": "z" }
        })),
        CONNECTIONS_MIGRATIONS,
    );

    assert_eq!(
        Value::Object(migrated.document.clone()),
        json!({
            "connection": { "id": "acc-1", "legacy": 1, "name": "Atelier" },
            "settings": { "zone": "z" },
            "version": 1
        })
    );

    let mut replayed = migrated.document.clone();
    replayed.insert("version".to_owned(), json!(0));

    assert_eq!(
        migrate(replayed, CONNECTIONS_MIGRATIONS).document,
        migrated.document
    );
}

#[test]
fn leaves_a_connection_without_an_account_or_one_that_already_names_it() {
    assert_eq!(
        Value::Object(
            migrate(
                object(json!({ "connection": null })),
                CONNECTIONS_MIGRATIONS
            )
            .document
        ),
        json!({ "connection": null, "version": 1 })
    );
    assert_eq!(
        Value::Object(
            migrate(
                object(json!({ "connection": { "id": "42", "name": "ada" } })),
                CONNECTIONS_MIGRATIONS
            )
            .document
        ),
        json!({ "connection": { "id": "42", "name": "ada" }, "version": 1 })
    );
}

#[test]
fn fills_preference_and_forward_defaults_without_overriding_a_choice() {
    let preferences = migrate(
        object(json!({ "launchAtLogin": true, "version": 1 })),
        PREFERENCES_MIGRATIONS,
    );

    assert_eq!(preferences.applied, vec![2, 3, 4, 5]);
    assert_eq!(
        Value::Object(preferences.document),
        json!({ "launchAtLogin": true, "version": 5, "localAgents": false, "localAgentsUnattended": false, "zoom": 1.0 })
    );

    let forwards = migrate(object(json!({ "version": 1 })), FORWARDS_MIGRATIONS);

    assert_eq!(
        Value::Object(forwards.document),
        json!({ "version": 2, "kept": [] })
    );
}

#[test]
fn refuses_a_name_that_would_collide_with_the_reserved_prefix() {
    let migrated = migrate(
        object(json!({
            "servers": [{ "host": "h", "id": "a", "name": "Pupitre Main", "origin": "app" }],
            "version": 3
        })),
        SERVERS_MIGRATIONS,
    );

    assert_eq!(slugs(&migrated.document), vec![None]);
}
