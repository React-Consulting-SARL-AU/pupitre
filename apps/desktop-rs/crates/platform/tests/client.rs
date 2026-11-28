mod common;

use std::net::TcpListener;
use std::time::{Duration, Instant};

use common::{Answer, FakePlatform, Stall, stalling};
use pupitre_platform::{DeviceFlowPoll, PlatformClient, PlatformError};
use serde_json::{Value, json};

fn serve(answers: Vec<(u16, &str)>) -> FakePlatform {
    FakePlatform::script(
        answers
            .into_iter()
            .map(|(status, body)| Answer::json(status, body))
            .collect(),
    )
}

fn serve_with(answers: Vec<(u16, &str, &[u8])>) -> FakePlatform {
    FakePlatform::script(
        answers
            .into_iter()
            .map(|(status, headers, body)| Answer::with(status, headers, body))
            .collect(),
    )
}

#[test]
fn the_device_flow_starts_then_polls_until_authorized() {
    let platform = serve(vec![
        (
            200,
            r#"{"device_code":"dc","user_code":"ABCD-EFGH","verification_uri":"http://x/device","verification_uri_complete":"http://x/device?user_code=ABCD-EFGH","expires_in":900,"interval":5}"#,
        ),
        (400, r#"{"error":"authorization_pending"}"#),
        (400, r#"{"error":"slow_down"}"#),
        (
            200,
            r#"{"access_token":"tok","token_type":"Bearer","expires_in":3600}"#,
        ),
    ]);
    let client = PlatformClient::new(&platform.url);

    let start = client
        .device_code()
        .unwrap_or_else(|error| panic!("{error}"));

    assert_eq!(start.user_code, "ABCD-EFGH");
    assert_eq!(
        client.device_token("dc", &|| false),
        Ok(DeviceFlowPoll::Pending)
    );
    assert_eq!(
        client.device_token("dc", &|| false),
        Ok(DeviceFlowPoll::SlowDown)
    );
    assert_eq!(
        client.device_token("dc", &|| false),
        Ok(DeviceFlowPoll::Authorized {
            token: "tok".to_owned(),
            expires_in: 3600
        })
    );

    let seen = platform.seen();
    let poll: Value = serde_json::from_str(&seen[1].body).unwrap_or_default();

    assert_eq!(seen[0].path, "/api/auth/device/code");
    assert_eq!(
        serde_json::from_str::<Value>(&seen[0].body).ok(),
        Some(json!({ "client_id": "pupitre-desktop" }))
    );
    assert_eq!(seen[1].path, "/api/auth/device/token");
    assert_eq!(
        poll["grant_type"],
        "urn:ietf:params:oauth:grant-type:device_code"
    );
    assert_eq!(poll["device_code"], "dc");
}

#[test]
fn an_expired_or_denied_flow_is_named_and_another_refusal_is_carried() {
    let platform = serve(vec![
        (400, r#"{"error":"expired_token"}"#),
        (400, r#"{"error":"access_denied"}"#),
        (
            400,
            r#"{"error":"invalid_grant","error_description":"bad code"}"#,
        ),
        (500, "not json"),
    ]);
    let client = PlatformClient::new(&platform.url);

    assert_eq!(
        client.device_token("dc", &|| false),
        Ok(DeviceFlowPoll::Expired)
    );
    assert_eq!(
        client.device_token("dc", &|| false),
        Ok(DeviceFlowPoll::Denied)
    );
    assert_eq!(
        client.device_token("dc", &|| false),
        Err(PlatformError::DeviceFlow {
            code: "invalid_grant".to_owned(),
            message: "bad code".to_owned()
        })
    );
    assert_eq!(
        client
            .device_token("dc", &|| false)
            .map_err(|error| error.code().to_owned()),
        Err("unexpected_answer".to_owned())
    );
}

#[test]
fn api_calls_carry_the_bearer_and_read_the_console_envelope() {
    let platform = serve(vec![
        (200, r#"{"user":{"email":"a@b.test"}}"#),
        (
            403,
            r#"{"error":{"code":"license_required","message":"Licence required","fix":"Ask an admin"}}"#,
        ),
        (
            403,
            r#"{"error":{"code":"consent_required","message":"consent"}}"#,
        ),
        (401, "{}"),
        (200, r#"[1,2]"#),
    ]);
    let client = PlatformClient::new(&platform.url);

    let me = client.call("tok", "GET", "/me", None);
    let refused = client.call(
        "tok",
        "PATCH",
        "/me",
        Some(&json!({ "organization_id": "o" })),
    );
    let consent = client.call("tok", "GET", "/servers", None);
    let unauthenticated = client.call("tok", "GET", "/servers", None);
    let unreadable = client.read::<Vec<String>>("tok", "/servers?x=1");

    assert_eq!(me, Ok(json!({ "user": { "email": "a@b.test" } })));
    assert_eq!(
        refused,
        Err(PlatformError::Refused {
            status: 403,
            code: "license_required".to_owned(),
            message: "Licence required".to_owned(),
            fix: Some("Ask an admin".to_owned())
        })
    );
    assert_eq!(
        consent,
        Err(PlatformError::ConsentRequired {
            console: format!("{}/auth/consent", platform.url)
        })
    );
    assert_eq!(
        unauthenticated.map_err(|error| error.code().to_owned()),
        Err("unauthenticated".to_owned())
    );
    assert_eq!(
        unreadable,
        Err(PlatformError::Unreadable {
            path: "/servers".to_owned()
        })
    );

    let seen = platform.seen();

    assert_eq!(seen[0].path, "/api/v1/me");
    assert_eq!(seen[0].authorization.as_deref(), Some("Bearer tok"));
    assert_eq!(seen[1].method, "PATCH");
    assert_eq!(seen[1].body, r#"{"organization_id":"o"}"#);
}

#[test]
fn a_silent_local_platform_is_offline_and_says_it_is_local() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|error| panic!("{error}"));
    let url = format!(
        "http://{}",
        listener
            .local_addr()
            .unwrap_or_else(|error| panic!("{error}"))
    );
    let client = PlatformClient::with_timeout(&url, Duration::from_millis(300));

    let answer = client.call("tok", "GET", "/me", None);

    assert!(matches!(
        answer,
        Err(PlatformError::Offline { local: true, .. })
    ));
    drop(listener);
}

#[test]
fn a_platform_that_stalls_before_or_after_its_headers_is_offline_on_time() {
    let limit = Duration::from_millis(300);

    for stall in [Stall::BeforeHeaders, Stall::AfterHeaders] {
        let client = PlatformClient::with_timeout(stalling(stall), limit);
        let started = Instant::now();

        let me = client.me("tok");
        let poll = client.device_token("dc", &|| false);

        assert!(
            matches!(me, Err(PlatformError::Offline { .. })),
            "{stall:?}: {me:?}"
        );
        assert!(
            matches!(poll, Err(PlatformError::Offline { .. })),
            "{stall:?}: {poll:?}"
        );
        assert!(started.elapsed() < limit * 6, "{stall:?}");
    }
}

#[test]
fn a_stopped_poll_is_abandoned_in_flight() {
    let client =
        PlatformClient::with_timeout(stalling(Stall::AfterHeaders), Duration::from_secs(30));
    let started = Instant::now();
    let stop_at = started + Duration::from_millis(200);

    let poll = client.device_token("dc", &|| Instant::now() >= stop_at);

    assert!(matches!(poll, Err(PlatformError::Offline { .. })));
    assert!(started.elapsed() < Duration::from_secs(2));
}

const ME: &str = r#"{"user":{"id":"u1","email":"a@b.test","name":"Ada","image":null,"locale":"fr","created_at":"2026-09-01T10:00:00Z"},"organizations":[{"id":"o1","name":"Acme","slug":"acme","state":"active","role":"owner"}],"active_organization":{"id":"o1","name":"Acme","slug":"acme","state":"active","reason":null},"role":"owner","platform_role":null,"license":"valid","servers":{"used":2,"limit":3},"license_grant":null,"entitlement":"valid","subscription":null}"#;

#[test]
fn the_account_reads_as_typed_records() {
    let platform = serve(vec![
        (200, ME),
        (
            200,
            r#"{"data":[{"id":"s1","name":"web","host":"203.0.113.4","port":22,"user":"dev","host_fingerprint":null,"status":"active","key_ready":true,"organization":{"id":"o1","name":"Acme"}}]}"#,
        ),
        (
            200,
            r#"{"data":{"id":"d1","name":"Mac","public_key":"ssh-ed25519 AAAA","fingerprint":"SHA256:x","last_used_at":null,"created_at":"2026-09-01T10:00:00Z"}}"#,
        ),
        (200, "{}"),
        (200, r#"{"data":[{"oops":true}]}"#),
    ]);
    let client = PlatformClient::new(&platform.url);

    let me = client.me("tok").unwrap_or_else(|error| panic!("{error}"));
    let servers = client
        .servers("tok")
        .unwrap_or_else(|error| panic!("{error}"));
    let device = client.add_device("tok", "Mac", "ssh-ed25519 AAAA");
    let removed = client.remove_device("tok", "d/1");
    let devices = client.devices("tok");

    assert!(me.license.is_licensed());
    assert_eq!(me.servers.map(|servers| servers.limit), Some(3));
    assert!(!me.platform_can_act);
    assert_eq!(me.data_consent, None);
    assert_eq!(servers[0].port, 22);
    assert_eq!(device.map(|device| device.id), Ok("d1".to_owned()));
    assert_eq!(removed, Ok(()));
    assert_eq!(
        devices,
        Err(PlatformError::Unreadable {
            path: "/me/devices".to_owned()
        })
    );

    let seen = platform.seen();

    assert_eq!(seen[1].path, "/api/v1/me/servers");
    assert_eq!(seen[3].method, "DELETE");
    assert_eq!(seen[3].path, "/api/v1/me/devices/d%2F1");
}

#[test]
fn a_release_is_fetched_through_the_303_without_the_bearer() {
    let platform = serve_with(vec![
        (
            303,
            "location: {url}/storage/pupitred\r\nx-pupitre-release-storage: r2\r\n",
            b"",
        ),
        (200, "", b"\x7fELF binary"),
    ]);
    let client = PlatformClient::new(&platform.url);

    let download = client.download_release("tok", "2.7.0", "amd64");

    assert_eq!(
        download.map(|download| download.bytes),
        Ok(b"\x7fELF binary".to_vec())
    );

    let seen = platform.seen();

    assert_eq!(seen[0].path, "/api/v1/releases/agent/2.7.0?arch=amd64");
    assert_eq!(seen[0].authorization.as_deref(), Some("Bearer tok"));
    assert_eq!(seen[1].path, "/storage/pupitred");
    assert_eq!(seen[1].authorization, None);
}

#[test]
fn an_unpublished_or_refused_release_is_named() {
    let platform = serve_with(vec![
        (
            303,
            "x-pupitre-release-storage: github\r\nlocation: {url}/x\r\n",
            b"",
        ),
        (303, "location: {url}/storage/pupitred\r\n", b""),
        (
            403,
            "",
            b"<Error><Code>AccessDenied</Code><Message>Expired</Message></Error>",
        ),
        (
            404,
            "",
            br#"{"error":{"code":"release_not_found","message":"No 9.9.9"}}"#,
        ),
    ]);
    let client = PlatformClient::new(&platform.url);

    assert_eq!(
        client.download_release("tok", "2.7.0", "amd64"),
        Err(PlatformError::Unpublished {
            version: "2.7.0".to_owned()
        })
    );
    assert_eq!(
        client.download_release("tok", "2.7.0", "amd64"),
        Err(PlatformError::Storage {
            version: "2.7.0".to_owned(),
            status: 403,
            detail: "AccessDenied: Expired".to_owned()
        })
    );
    assert_eq!(
        client
            .download_release("tok", "9.9.9", "amd64")
            .map_err(|error| error.code().to_owned()),
        Err("release_not_found".to_owned())
    );
}

fn backup() -> Value {
    json!({
        "agent_version": "1.2.3", "bytes": 133, "config_revision": 3,
        "counts": { "databases": 1, "home": true, "paths": 0, "projects": 1, "setup": true },
        "created_at": "2026-09-19T03:15:00.000Z", "id": "20260919T031500Z-7f3a2c",
        "kdf_salt": format!("{}==", "A".repeat(22)),
        "location": { "bucket": "backups", "endpoint": "https://s3.example.org", "key": "pupitre/srv-1/20260919T031500Z-7f3a2c", "path_style": false, "region": "auto", "sha256": "a".repeat(64) },
        "recipient": format!("{}=", "A".repeat(43)),
        "server_id": "srv-1", "server_name": "vps", "trigger": "schedule",
    })
}

#[test]
fn backups_are_listed_for_the_organization_or_one_server_and_a_restore_is_reported() {
    let listed = json!({ "data": [backup()] }).to_string();
    let platform = FakePlatform::script(vec![
        Answer::json(200, &listed),
        Answer::json(200, &listed),
        Answer::json(200, r#"{"data":[{"id":"b-1"}]}"#),
        Answer::with(204, "", b""),
    ]);
    let client = PlatformClient::new(&platform.url);

    let all = client
        .backups("tok", None)
        .unwrap_or_else(|error| panic!("{error}"));
    let one = client.backups("tok", Some("srv-1"));
    let unreadable = client.backups("tok", None);
    let restored = client.backup_restored("tok", "20260919T031500Z-7f3a2c", "srv-1");

    assert_eq!(
        serde_json::to_value(&all).unwrap_or_default(),
        json!([backup()])
    );
    assert_eq!(one.map(|backups| backups.len()), Ok(1));
    assert_eq!(
        unreadable,
        Err(PlatformError::Unreadable {
            path: "/backups".to_owned()
        })
    );
    assert_eq!(restored, Ok(()));

    let seen = platform.seen();

    assert_eq!(seen[0].path, "/api/v1/backups");
    assert_eq!(seen[1].path, "/api/v1/servers/srv-1/backups");
    assert_eq!(
        seen[3].path,
        "/api/v1/backups/20260919T031500Z-7f3a2c/restored"
    );
    assert_eq!(seen[3].body, r#"{"server_id":"srv-1"}"#);
}
