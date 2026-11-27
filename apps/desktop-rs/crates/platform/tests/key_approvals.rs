mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{Answer, FakePlatform, Seen};
use contract::instant::format_millis;
use pupitre_platform::{
    Account, AccountDeps, AccountDevice, AccountIdentity, AccountLicense, AccountVault,
    AccountView, ApprovalSigner, BuildKind, Clock, KeyApprovalError, KeyApprovalFields,
    KeyApprovalSubmission, KeyApprovals, KeyApprovalsDeps, PlatformClient, SshKeygenSigner,
    issued_at_of, key_approval_message, public_key_fingerprint, submission_fits,
};
use serde_json::{Value, json};

const NOW_MS: i64 = 1_790_330_400_123;

fn fixtures() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../agent/internal/contract/key-approval.fixtures.json");

    serde_json::from_str(&std::fs::read_to_string(path).unwrap_or_default()).unwrap_or_default()
}

fn fields_of(approval: &Value) -> KeyApprovalFields {
    let text = |key: &str| approval[key].as_str().unwrap_or_default().to_owned();

    KeyApprovalFields {
        server_id: text("server_id"),
        public_key: text("public_key"),
        user_id: text("user_id"),
        issued_at: text("issued_at"),
    }
}

#[test]
fn the_signed_bytes_and_the_signer_are_the_agent_s() {
    let fixtures = fixtures();
    let approval = &fixtures["approvals"]["ed25519"];

    assert_eq!(
        key_approval_message(&fields_of(approval)),
        fixtures["message"]
    );
    assert_eq!(
        public_key_fingerprint(fixtures["signers"]["ed25519"].as_str().unwrap_or_default()),
        approval["signer"].as_str().map(str::to_owned)
    );
    assert_eq!(issued_at_of(NOW_MS), "2026-09-25T10:00:00Z");

    for name in ["ed25519", "ed25519_sha256", "ecdsa", "wrong_namespace"] {
        let mut submission: Value = fixtures["approvals"][name].clone();
        submission["device_id"] = "device-1".into();
        let submission: KeyApprovalSubmission =
            serde_json::from_value(submission).unwrap_or_else(|error| panic!("{name}: {error}"));

        assert!(submission_fits(&submission), "{name}");
    }
}

fn keygen(folder: &Path) -> (PathBuf, String) {
    let key = folder.join("device");
    let made = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "laptop", "-f"])
        .arg(&key)
        .status()
        .unwrap_or_else(|error| panic!("{error}"));

    assert!(made.success());

    let public = std::fs::read_to_string(key.with_extension("pub")).unwrap_or_default();

    (key, public.trim().to_owned())
}

#[test]
fn ssh_keygen_signs_in_the_approval_namespace_and_names_a_missing_key() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let (key, _) = keygen(folder.path());
    let signer = SshKeygenSigner {
        binary: PathBuf::from("ssh-keygen"),
    };

    let signature = signer
        .sign("hello\n", &key)
        .unwrap_or_else(|error| panic!("{error}"));
    let missing = signer.sign("hello\n", &folder.path().join("absent"));
    let absent = SshKeygenSigner {
        binary: PathBuf::from("pupitre-no-such-ssh-keygen"),
    }
    .sign("hello\n", &key);

    assert!(signature.starts_with("-----BEGIN SSH SIGNATURE-----\n"));
    assert!(matches!(missing, Err(KeyApprovalError::SignFailed { .. })));
    assert_eq!(absent, Err(KeyApprovalError::SshKeygenMissing));
}

struct Signed;

impl AccountVault for Signed {
    fn token(&self) -> Option<String> {
        Some("tok".to_owned())
    }

    fn keep(&self, _token: &str) {}

    fn view(&self) -> AccountView {
        AccountView {
            identity: Some(AccountIdentity {
                email: "ada@acme.test".to_owned(),
                name: "Ada".to_owned(),
                organization: None,
                organizations: Vec::new(),
                role: None,
                license: AccountLicense::Valid,
                servers: None,
                license_grant: None,
            }),
            device: Some(AccountDevice {
                id: "device-1".to_owned(),
                name: "Mac".to_owned(),
                fingerprint: "f".to_owned(),
                public_key: "k".to_owned(),
            }),
            checked_at: Some(format_millis(NOW_MS)),
        }
    }

    fn remember(&self, _view: AccountView) {}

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

fn pending(signers: &[String], fingerprint: Option<&str>) -> Value {
    let fixtures = fixtures();
    let shown = fixtures["approvals"]["ed25519"]["public_key"].clone();
    let fingerprint = fingerprint
        .map(str::to_owned)
        .or_else(|| public_key_fingerprint(shown.as_str().unwrap_or_default()));

    json!({
        "server": { "id": "cm0k2x9q80000a1b2c3d4e5f6", "name": "vps" },
        "device": { "id": "device-2", "name": "Desktop", "fingerprint": fingerprint, "public_key": shown },
        "user": { "id": "Xq3v9LmN2pR7tY5wZ8aB1cD4", "name": "Ada", "email": "ada@acme.test" },
        "signers": signers,
        "reported_at": "2026-09-25T09:00:00Z",
    })
}

fn platform(listed: Vec<Value>) -> FakePlatform {
    FakePlatform::start(move |request: &Seen| {
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/api/v1/me/key-approvals") => {
                Answer::json(200, &json!({ "data": listed }).to_string())
            }
            ("POST", "/api/v1/me/key-approvals") => {
                let sent: Value = serde_json::from_str(&request.body).unwrap_or_default();
                Answer::json(
                201,
                &json!({ "data": { "server_id": sent["server_id"], "device_id": sent["device_id"], "signer": sent["signer"], "issued_at": sent["issued_at"] } })
                    .to_string(),
            )
            }
            _ => Answer::json(
                404,
                r#"{"error":{"code":"not_found","message":"no route"}}"#,
            ),
        }
    })
}

fn account(platform: &FakePlatform) -> Account {
    Account::new(AccountDeps {
        platform: PlatformClient::new(&platform.url),
        vault: Box::new(Signed),
        device_key: Box::new(|| Ok(String::new())),
        device_name: "Mac".to_owned(),
        build: BuildKind::Production,
        support: "support@pupitre.test".to_owned(),
        clock: Box::new(Fixed),
        open_url: Box::new(|_| {}),
    })
}

struct Recording {
    messages: Arc<Mutex<Vec<String>>>,
    inner: SshKeygenSigner,
}

impl ApprovalSigner for Recording {
    fn sign(&self, message: &str, key_path: &Path) -> Result<String, KeyApprovalError> {
        self.messages
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(message.to_owned());
        self.inner.sign(message, key_path)
    }
}

#[test]
fn only_this_device_s_approvals_are_offered_and_one_is_signed_with_its_key() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let (key, public) = keygen(folder.path());
    let own = public_key_fingerprint(&public).unwrap_or_default();
    let platform = platform(vec![
        pending(std::slice::from_ref(&own), None),
        json!({ "server": { "id": "cm0k2x9q80000a1b2c3d4e5f7", "name": "other" }, "device": { "id": "device-3", "name": "X", "fingerprint": "SHA256:x", "public_key": "ssh-ed25519 AAAA" }, "user": { "id": "u", "name": "U", "email": "u@x.test" }, "signers": ["SHA256:someone-else"], "reported_at": "2026-09-25T09:00:00Z" }),
    ]);
    let account = account(&platform);
    let messages = Arc::new(Mutex::new(Vec::new()));
    let approvals = KeyApprovals::new(KeyApprovalsDeps {
        account: &account,
        device_public_key: Box::new(move || Some(public.clone())),
        device_key_path: key,
        signer: Box::new(Recording {
            messages: messages.clone(),
            inner: SshKeygenSigner {
                binary: PathBuf::from("ssh-keygen"),
            },
        }),
        now_ms: Box::new(|| NOW_MS),
    });

    let listed = approvals.list().unwrap_or_else(|error| panic!("{error}"));

    assert_eq!(listed.len(), 1);
    assert_eq!(
        approvals.approve("cm0k2x9q80000a1b2c3d4e5f7", "device-3"),
        Err(KeyApprovalError::Unknown)
    );

    let receipt = approvals
        .approve("cm0k2x9q80000a1b2c3d4e5f6", "device-2")
        .unwrap_or_else(|error| panic!("{error}"));
    let sent: Value = platform
        .seen()
        .into_iter()
        .find(|seen| seen.method == "POST")
        .map(|seen| serde_json::from_str(&seen.body).unwrap_or_default())
        .unwrap_or_default();

    assert_eq!(receipt.signer, own);
    assert_eq!(sent["issued_at"], "2026-09-25T10:00:00Z");
    assert_eq!(sent["device_id"], "device-2");
    assert!(
        sent["signature"]
            .as_str()
            .is_some_and(|signature| signature.starts_with("-----BEGIN SSH SIGNATURE-----"))
    );
    assert_eq!(
        messages
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_slice(),
        [fixtures()["message"].as_str().unwrap_or_default()]
    );
    assert_eq!(
        approvals.approve("cm0k2x9q80000a1b2c3d4e5f6", "device-2"),
        Err(KeyApprovalError::Unknown)
    );
}

#[test]
fn a_shown_key_that_its_fingerprint_does_not_name_is_refused_and_no_key_means_nothing_listed() {
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let (key, public) = keygen(folder.path());
    let own = public_key_fingerprint(&public).unwrap_or_default();
    let platform = platform(vec![pending(
        &[own],
        Some("SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
    )]);
    let account = account(&platform);
    let signer = || -> Box<dyn ApprovalSigner> {
        Box::new(SshKeygenSigner {
            binary: PathBuf::from("ssh-keygen"),
        })
    };
    let approvals = KeyApprovals::new(KeyApprovalsDeps {
        account: &account,
        device_public_key: Box::new(move || Some(public.clone())),
        device_key_path: key.clone(),
        signer: signer(),
        now_ms: Box::new(|| NOW_MS),
    });
    let keyless = KeyApprovals::new(KeyApprovalsDeps {
        account: &account,
        device_public_key: Box::new(|| None),
        device_key_path: key,
        signer: signer(),
        now_ms: Box::new(|| NOW_MS),
    });

    assert!(approvals.list().is_ok());
    assert_eq!(
        approvals.approve("cm0k2x9q80000a1b2c3d4e5f6", "device-2"),
        Err(KeyApprovalError::Mismatch {
            device: "Desktop".to_owned()
        })
    );
    assert_eq!(keyless.list().map(drop), Err(KeyApprovalError::NoDeviceKey));
}
