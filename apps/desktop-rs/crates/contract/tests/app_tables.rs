use std::path::PathBuf;

use pupitre_contract::schema::*;
use serde_json::{Map, Value, json};

fn read(dir: &str, file: &str) -> Value {
    let path = PathBuf::from(dir).join(file);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{} unreadable: {error}", path.display()));

    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{file}: {error}"))
}

fn app(name: &str) -> Value {
    read(APP_CONTRACT_DIR, "app.json")["$defs"][name]["const"].clone()
}

fn schema(pointer: &str) -> Value {
    read(AGENT_CONTRACT_DIR, "schema.json")
        .pointer(pointer)
        .cloned()
        .unwrap_or_else(|| panic!("schema.json has no {pointer}"))
}

fn numbers(pairs: &[(&str, u64)]) -> Value {
    Value::Object(
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), json!(value)))
            .collect(),
    )
}

#[test]
fn command_timeouts_equal_app_json() {
    assert_eq!(
        json!({
            "default_ms": DEFAULT_TIMEOUT_MS,
            "follow_ms": FOLLOW_TIMEOUT_MS,
            "commands": numbers(COMMAND_TIMEOUTS_MS)
        }),
        app("CommandTimeouts")
    );
}

#[test]
fn privilege_escalations_equal_app_json() {
    let mut escalations = Map::new();

    for (command, path) in PRIVILEGE_UNPROTECTS {
        escalations.insert((*command).to_owned(), json!({ "unprotects": path }));
    }
    for (command, path) in PRIVILEGE_FLAGS {
        escalations.insert((*command).to_owned(), json!({ "flag": path }));
    }

    assert_eq!(Value::Object(escalations), app("PrivilegeEscalations"));
}

#[test]
fn channels_equal_app_json() {
    assert_eq!(
        json!({
            "follow": FOLLOW_COMMANDS,
            "files": FILES_COMMANDS,
            "removal": REMOVAL_COMMANDS,
            "work": WORK_COMMANDS,
            "work_above_ms": WORK_ABOVE_MS,
            "resumable": RESUMABLE_COMMANDS,
            "credential": CREDENTIAL_COMMANDS,
        }),
        app("Channels")
    );
}

#[test]
fn connection_kinds_equal_app_json() {
    assert_eq!(json!(CONNECTION_KINDS), app("ConnectionKinds"));
}

#[test]
fn platform_equals_app_json() {
    assert_eq!(
        json!({
            "origins": {
                "site": ORIGIN_SITE,
                "app": ORIGIN_APP,
                "downloads": ORIGIN_DOWNLOADS,
                "dev_tunnel": ORIGIN_DEV_TUNNEL,
                "dev_console": ORIGIN_DEV_CONSOLE,
            },
            "api_path": PLATFORM_API_PATH,
            "support_contact": SUPPORT_CONTACT,
            "desktop_client_id": DESKTOP_CLIENT_ID,
            "free_servers": FREE_SERVERS,
        }),
        app("Platform")
    );
}

#[test]
fn releases_equal_app_json() {
    assert_eq!(
        json!({
            "public_key": RELEASE_PUBLIC_KEY,
            "semver_pattern": SEMVER_PATTERN,
            "channels": RELEASE_CHANNELS,
            "systems": RELEASE_SYSTEMS,
            "architectures": RELEASE_ARCHITECTURES,
            "update_formats": UPDATE_FORMATS,
            "update_manifest": UPDATE_MANIFEST,
        }),
        app("Releases")
    );
}

#[test]
fn the_update_manifest_rules_share_the_release_tables() {
    let definitions = read(APP_CONTRACT_DIR, "app.json")["$defs"].clone();
    let build = &definitions["AppUpdateBuild"]["properties"];

    assert_eq!(
        definitions["AppUpdateManifest"]["properties"]["version"]["pattern"],
        json!(SEMVER_PATTERN)
    );
    assert_eq!(build["os"]["enum"], json!(RELEASE_SYSTEMS));
    assert_eq!(build["arch"]["enum"], json!(RELEASE_ARCHITECTURES));
    assert_eq!(build["format"]["enum"], json!(UPDATE_FORMATS));
}

#[test]
fn key_approvals_equal_app_json() {
    assert_eq!(
        json!({ "namespace": KEY_APPROVAL_NAMESPACE, "header": KEY_APPROVAL_HEADER }),
        app("KeyApprovals")
    );
}

#[test]
fn backup_constants_equal_schema_json() {
    let backup = schema("/$defs/Backup/const");

    assert_eq!(
        backup["kdf"],
        json!({
            "alg": BACKUP_KDF_ALG,
            "iterations": BACKUP_KDF_ITERATIONS,
            "saltBytes": BACKUP_KDF_SALT_BYTES,
            "keyBytes": BACKUP_KDF_KEY_BYTES,
        })
    );
    assert_eq!(
        backup["container"],
        json!({
            "magic": BACKUP_MAGIC,
            "headerBytes": BACKUP_HEADER_BYTES,
            "chunkBytes": BACKUP_CHUNK_BYTES,
            "minChunkBytes": BACKUP_MIN_CHUNK_BYTES,
            "maxChunkBytes": BACKUP_MAX_CHUNK_BYTES,
            "tagBytes": BACKUP_TAG_BYTES,
            "info": BACKUP_INFO,
        })
    );
    assert_eq!(backup["name_max"], json!(BACKUP_NAME_MAX));
    assert_eq!(backup["name_pattern"], json!(BACKUP_NAME_PATTERN));
}

#[test]
fn key_approval_rules_equal_schema_json() {
    let rules = schema("/$defs/KeyApprovalRules/const");
    let approval = schema("/$defs/KeyApproval/properties");

    assert_eq!(
        json!({
            "key_pattern": rules["key_pattern"],
            "fingerprint_pattern": rules["fingerprint_pattern"],
            "server_id_pattern": rules["server_id_pattern"],
            "user_id": approval["user_id"]["pattern"],
            "issued_at": approval["issued_at"]["pattern"],
            "signature": approval["signature"]["pattern"],
            "key_max": approval["public_key"]["maxLength"],
            "signature_max": approval["signature"]["maxLength"],
        }),
        json!({
            "key_pattern": KEY_APPROVAL_KEY_PATTERN,
            "fingerprint_pattern": KEY_APPROVAL_FINGERPRINT_PATTERN,
            "server_id_pattern": KEY_APPROVAL_SERVER_ID_PATTERN,
            "user_id": KEY_APPROVAL_USER_ID_PATTERN,
            "issued_at": KEY_APPROVAL_ISSUED_AT_PATTERN,
            "signature": KEY_APPROVAL_SIGNATURE_PATTERN,
            "key_max": KEY_APPROVAL_KEY_MAX,
            "signature_max": KEY_APPROVAL_SIGNATURE_MAX,
        })
    );
}
