mod common;

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use agent_client::agent_binary::{AgentPayload, BinaryRefusal, sha256_hex};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use common::{Answer, FakePlatform, Seen};
use contract::instant::format_millis;
use data::servers::Server;
use data::ssh_config::Origin;
use ed25519_dalek::{Signer, SigningKey};
use pupitre_platform::{
    Account, AccountDeps, AccountDevice, AccountIdentity, AccountLicense, AccountVault,
    AccountView, BuildKind, Clock, EnrollmentDeps, EnrollmentError, PlatformClient, ReleaseRefusal,
    prepare_agent, signed_message,
};
use serde_json::{Value, json};

const NOW_MS: i64 = 1_788_516_000_000;
const BINARY: &[u8] = b"\x7fELF\t\t\t";

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct HeldVault {
    token: Option<String>,
    view: Mutex<AccountView>,
}

impl AccountVault for HeldVault {
    fn token(&self) -> Option<String> {
        self.token.clone()
    }

    fn keep(&self, _token: &str) {}

    fn view(&self) -> AccountView {
        locked(&self.view).clone()
    }

    fn remember(&self, view: AccountView) {
        *locked(&self.view) = view;
    }

    fn clear(&self) {}

    fn sealed(&self) -> bool {
        true
    }
}

struct Fixed;

impl Clock for Fixed {
    fn now_ms(&self) -> i64 {
        NOW_MS
    }

    fn wait(&self, _duration: Duration) {}
}

fn server() -> Server {
    Server {
        id: "srv-local".to_owned(),
        name: "vps".to_owned(),
        host: "vps.test".to_owned(),
        port: 22,
        user: "root".to_owned(),
        origin: Origin::App,
        slug: None,
        key_path: None,
        host_fingerprint: Some("SHA256:host".to_owned()),
        grant: None,
    }
}

fn carried() -> AgentPayload {
    AgentPayload {
        arch: "amd64".to_owned(),
        version: "0.0.0-unreleased".to_owned(),
        signature: None,
        path: "/resources/agent/pupitred-linux-amd64".to_owned(),
        sha256: "carried".to_owned(),
        content: vec![1, 2, 3],
    }
}

fn signer() -> SigningKey {
    SigningKey::from_bytes(&[9; 32])
}

fn release_key() -> String {
    STANDARD.encode(signer().verifying_key().as_bytes())
}

/// The signature binds the fingerprint to the published version and architecture, never the bytes alone.
fn release(url: &str, signed_arch: &str) -> Value {
    let sha256 = sha256_hex(BINARY);
    let signature = signer().sign(&signed_message("1.4.0", signed_arch, &sha256));

    json!({ "version": "1.4.0", "url": url, "sha256": sha256, "signature": STANDARD.encode(signature.to_bytes()), "channel": "stable" })
}

fn platform(release: Value) -> FakePlatform {
    FakePlatform::start(move |request: &Seen| {
        match (request.method.as_str(), request.path.as_str()) {
        ("POST", "/api/v1/servers/enroll") => Answer::json(
            201,
            &json!({ "server_id": "srv-platform", "enrollment_token": "enr", "release": release }).to_string(),
        ),
        ("GET", path) if path.starts_with("/api/v1/releases/agent/") => {
            Answer::with(303, "location: {url}/storage/pupitred\r\n", b"")
        }
        ("GET", "/storage/pupitred") => Answer::with(200, "", BINARY),
        _ => Answer::json(404, r#"{"error":{"code":"not_found","message":"no route"}}"#),
    }
    })
}

fn account(
    platform: &FakePlatform,
    build: BuildKind,
    signed_in: bool,
    license: AccountLicense,
) -> Account {
    let identity = AccountIdentity {
        email: "ada@acme.test".to_owned(),
        name: "Ada".to_owned(),
        organization: None,
        organizations: Vec::new(),
        role: None,
        license,
        servers: None,
        license_grant: None,
    };
    let view = if signed_in {
        AccountView {
            identity: Some(identity),
            device: Some(AccountDevice {
                id: "device-1".to_owned(),
                name: "Mac".to_owned(),
                fingerprint: "f".to_owned(),
                public_key: "k".to_owned(),
            }),
            checked_at: Some(format_millis(NOW_MS)),
        }
    } else {
        AccountView::default()
    };

    Account::new(AccountDeps {
        platform: PlatformClient::new(&platform.url),
        vault: Box::new(HeldVault {
            token: signed_in.then(|| "tok".to_owned()),
            view: Mutex::new(view),
        }),
        device_key: Box::new(|| Ok("ssh-ed25519 AAAA".to_owned())),
        device_name: "Mac".to_owned(),
        build,
        support: "support@pupitre.test".to_owned(),
        clock: Box::new(Fixed),
        open_url: Box::new(|_| {}),
    })
}

fn prepare(
    account: &Account,
    build: BuildKind,
    server: &Server,
    bound: &Arc<Mutex<Vec<(String, String)>>>,
) -> Result<pupitre_platform::PreparedAgent, EnrollmentError> {
    let key = release_key();
    let binding = bound.clone();
    let embedded = |_: &str| -> Result<AgentPayload, BinaryRefusal> { Ok(carried()) };
    let bind = move |local: &str, remote: &str| {
        locked(&binding).push((local.to_owned(), remote.to_owned()))
    };
    let fingerprint = |_: &Server| Some("SHA256:ed25519".to_owned());

    prepare_agent(
        server,
        "amd64",
        &EnrollmentDeps {
            account,
            embedded: &embedded,
            build,
            release_key: &key,
            bind: &bind,
            host_fingerprint: &fingerprint,
        },
    )
}

#[test]
fn a_signed_release_is_enrolled_downloaded_and_checked_before_anything_is_sent() {
    let platform = platform(release("https://r2.pupitre.test/pupitred", "amd64"));
    let account = account(
        &platform,
        BuildKind::Production,
        true,
        AccountLicense::Valid,
    );
    let bound = Arc::new(Mutex::new(Vec::new()));

    let prepared = prepare(&account, BuildKind::Production, &server(), &bound)
        .unwrap_or_else(|error| panic!("{error}"));
    let enrolled = platform
        .seen()
        .into_iter()
        .find(|seen| seen.path == "/api/v1/servers/enroll")
        .map(|seen| serde_json::from_str::<Value>(&seen.body).unwrap_or_default());

    assert_eq!(prepared.payload.content, BINARY);
    assert_eq!(prepared.payload.version, "1.4.0");
    assert_eq!(
        prepared.enrollment.map(|summary| summary.server_id),
        Some("srv-platform".to_owned())
    );
    assert_eq!(
        *locked(&bound),
        [("srv-local".to_owned(), "srv-platform".to_owned())]
    );
    assert_eq!(
        enrolled,
        Some(
            json!({ "device_id": "device-1", "host": "vps.test", "port": 22, "ssh_user": "root", "fingerprint": "SHA256:ed25519", "probe": { "arch": "amd64" } })
        )
    );
}

#[test]
fn a_signature_for_another_architecture_is_refused() {
    let platform = platform(release("https://r2.pupitre.test/pupitred", "arm64"));
    let account = account(
        &platform,
        BuildKind::Production,
        true,
        AccountLicense::Valid,
    );

    assert_eq!(
        prepare(&account, BuildKind::Production, &server(), &Arc::default()),
        Err(EnrollmentError::Release(ReleaseRefusal::Signature {
            version: "1.4.0".to_owned()
        }))
    );
}

#[test]
fn without_a_published_version_development_carries_its_own_and_production_has_nothing() {
    let platform = platform(release("", "amd64"));
    let development = account(
        &platform,
        BuildKind::Development,
        true,
        AccountLicense::Valid,
    );
    let production = account(
        &platform,
        BuildKind::Production,
        true,
        AccountLicense::Valid,
    );

    let carried_here = prepare(
        &development,
        BuildKind::Development,
        &server(),
        &Arc::default(),
    );

    assert_eq!(
        carried_here
            .as_ref()
            .map(|prepared| prepared.payload.sha256.as_str()),
        Ok("carried")
    );
    assert_eq!(
        carried_here.map(|prepared| prepared.enrollment.map(|summary| summary.available)),
        Ok(Some(false))
    );
    assert_eq!(
        prepare(
            &production,
            BuildKind::Production,
            &server(),
            &Arc::default()
        ),
        Err(EnrollmentError::Unpublished)
    );
}

#[test]
fn production_without_a_right_refuses_and_development_without_an_account_pushes_its_own() {
    let platform = platform(release("https://r2.pupitre.test/pupitred", "amd64"));
    let refused = account(
        &platform,
        BuildKind::Production,
        false,
        AccountLicense::None,
    );
    let alone = account(
        &platform,
        BuildKind::Development,
        false,
        AccountLicense::None,
    );

    assert_eq!(
        prepare(&refused, BuildKind::Production, &server(), &Arc::default())
            .map_err(|error| error.code().to_owned()),
        Err("license_required".to_owned())
    );
    assert_eq!(
        prepare(&alone, BuildKind::Development, &server(), &Arc::default())
            .map(|prepared| prepared.enrollment),
        Ok(None)
    );
    assert!(platform.seen().is_empty());
}
