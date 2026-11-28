mod common;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use common::{Answer, FakePlatform, Seen};
use pupitre_platform::{
    Account, AccountDeps, AccountError, AccountVault, AccountView, BuildKind, Clock, EnrollInput,
    EnrollProbe, PlatformClient, RightSource, SignInProgress, TOLERANCE_MS, UsageRight,
};
use serde_json::{Value, json};

const DAY_MS: i64 = 86_400_000;
const START_MS: i64 = 1_788_516_000_000;
const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFake laptop";
const TOKEN: &str = "tok-secret";

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct World {
    polls: VecDeque<&'static str>,
    me: Answer,
    devices: Vec<Value>,
    add_device: Option<Answer>,
    deletes: VecDeque<Answer>,
}

fn me(license: &str, servers: Value, organization: &str, role: &str) -> String {
    json!({
        "user": { "id": "u1", "email": "ada@acme.test", "name": "Ada", "image": null, "locale": "fr", "created_at": "2026-09-01T10:00:00Z" },
        "organizations": [
            { "id": "o1", "name": "Acme", "slug": "acme", "state": "active", "role": "owner" },
            { "id": "o2", "name": "Beta", "slug": "beta", "state": "active", "role": "member" },
        ],
        "active_organization": { "id": organization, "name": organization, "slug": organization, "state": "active", "reason": null },
        "role": role,
        "platform_role": null,
        "license": license,
        "servers": servers,
        "license_grant": null,
        "entitlement": license,
        "subscription": null,
    })
    .to_string()
}

fn device(id: &str, key: &str) -> Value {
    json!({ "id": id, "name": "MacBook", "public_key": key, "fingerprint": "SHA256:fp", "last_used_at": null, "created_at": "2026-09-01T10:00:00Z" })
}

fn route(world: &Mutex<World>, request: &Seen) -> Answer {
    let mut world = locked(world);
    let path = request.path.split('?').next().unwrap_or_default();

    match (request.method.as_str(), path) {
        ("POST", "/api/auth/device/code") => Answer::json(
            200,
            r#"{"device_code":"dc","user_code":"WDJB-MJHT","verification_uri":"https://console.test/device","verification_uri_complete":"https://console.test/device?user_code=WDJB-MJHT","expires_in":900,"interval":5}"#,
        ),
        ("POST", "/api/auth/device/token") => match world.polls.pop_front() {
            Some("authorized") | None => Answer::json(
                200,
                &json!({ "access_token": TOKEN, "token_type": "Bearer", "expires_in": 3600 })
                    .to_string(),
            ),
            Some(error) => Answer::json(400, &json!({ "error": error }).to_string()),
        },
        ("GET", "/api/v1/me") => Answer::with(world.me.status, "", &world.me.body),
        ("PATCH", "/api/v1/me") => {
            let organization: Value = serde_json::from_str(&request.body).unwrap_or_default();
            let chosen = organization["organization_id"].as_str().unwrap_or_default();
            Answer::json(
                200,
                &me("valid", json!({ "used": 1, "limit": 3 }), chosen, "member"),
            )
        }
        ("GET", "/api/v1/me/devices") => {
            Answer::json(200, &json!({ "data": world.devices }).to_string())
        }
        ("POST", "/api/v1/me/devices") => {
            if let Some(answer) = world.add_device.take() {
                return answer;
            }
            let created = device("d-new", KEY);
            world.devices.push(created.clone());
            Answer::json(201, &json!({ "data": created }).to_string())
        }
        ("POST", "/api/v1/servers/enroll") => Answer::json(
            201,
            r#"{"server_id":"srv-1","enrollment_token":"enr-secret","release":{"version":"2.7.0","url":"https://dl.test/pupitred","sha256":"aa","signature":"sig","channel":"stable"}}"#,
        ),
        ("DELETE", _) if path.starts_with("/api/v1/servers/") => world
            .deletes
            .pop_front()
            .unwrap_or_else(|| Answer::json(200, "{}")),
        ("DELETE", _) => Answer::json(200, "{}"),
        _ => Answer::json(
            404,
            r#"{"error":{"code":"not_found","message":"no route"}}"#,
        ),
    }
}

#[derive(Default)]
struct MemoryVault {
    token: Mutex<Option<String>>,
    view: Mutex<AccountView>,
}

impl AccountVault for MemoryVault {
    fn token(&self) -> Option<String> {
        locked(&self.token).clone()
    }

    fn keep(&self, token: &str) {
        *locked(&self.token) = Some(token.to_owned());
    }

    fn view(&self) -> AccountView {
        locked(&self.view).clone()
    }

    fn remember(&self, view: AccountView) {
        *locked(&self.view) = view;
    }

    fn clear(&self) {
        *locked(&self.token) = None;
        *locked(&self.view) = AccountView::default();
    }

    fn sealed(&self) -> bool {
        true
    }
}

type WaitHook = Arc<Mutex<Box<dyn FnMut() + Send>>>;

struct FakeClock {
    now: Arc<AtomicI64>,
    on_wait: WaitHook,
}

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }

    fn wait(&self, duration: Duration) {
        self.now
            .fetch_add(duration.as_millis() as i64, Ordering::SeqCst);
        (locked(&self.on_wait))();
    }
}

struct Harness {
    account: Arc<Account>,
    platform: FakePlatform,
    world: Arc<Mutex<World>>,
    vault: Arc<MemoryVault>,
    now: Arc<AtomicI64>,
    opened: Arc<Mutex<Vec<String>>>,
    on_wait: WaitHook,
}

fn harness(build: BuildKind) -> Harness {
    let world = Arc::new(Mutex::new(World {
        polls: VecDeque::from(["authorization_pending", "authorized"]),
        me: Answer::json(
            200,
            &me("valid", json!({ "used": 1, "limit": 3 }), "o1", "owner"),
        ),
        devices: Vec::new(),
        add_device: None,
        deletes: VecDeque::new(),
    }));
    let routed = world.clone();
    let platform = FakePlatform::start(move |request| route(&routed, request));
    let vault = Arc::new(MemoryVault::default());
    let now = Arc::new(AtomicI64::new(START_MS));
    let opened = Arc::new(Mutex::new(Vec::new()));
    let seen_urls = opened.clone();
    let on_wait: WaitHook = Arc::new(Mutex::new(Box::new(|| {})));
    let account = Arc::new(Account::new(AccountDeps {
        platform: PlatformClient::new(&platform.url),
        vault: Box::new(vault.clone()),
        device_key: Box::new(|| Ok(KEY.to_owned())),
        device_name: "MacBook".to_owned(),
        build,
        support: "support@pupitre.test".to_owned(),
        clock: Box::new(FakeClock {
            now: now.clone(),
            on_wait: on_wait.clone(),
        }),
        open_url: Box::new(move |url| locked(&seen_urls).push(url.to_owned())),
    }));

    Harness {
        account,
        platform,
        world,
        vault,
        now,
        opened,
        on_wait,
    }
}

fn sign_in(
    harness: &Harness,
) -> (
    Result<pupitre_platform::AccountState, AccountError>,
    Vec<SignInProgress>,
) {
    let mut seen = Vec::new();
    let answer = harness.account.sign_in(&mut |progress| seen.push(progress));

    (answer, seen)
}

#[test]
fn signing_in_shows_the_code_opens_the_browser_and_registers_the_device_once() {
    let harness = harness(BuildKind::Production);

    let (answer, progress) = sign_in(&harness);
    let state = answer.unwrap_or_else(|error| panic!("{error}"));

    assert_eq!(progress[0], SignInProgress::Starting);
    assert!(
        matches!(&progress[1], SignInProgress::Code { user_code, .. } if user_code == "WDJB-MJHT")
    );
    assert_eq!(progress[2], SignInProgress::Waiting);
    assert_eq!(
        *locked(&harness.opened),
        ["https://console.test/device?user_code=WDJB-MJHT"]
    );
    assert_eq!(
        state.view.device.map(|device| device.id),
        Some("d-new".to_owned())
    );
    assert_eq!(
        state
            .view
            .identity
            .map(|identity| identity.organizations.len()),
        Some(2)
    );
    assert_eq!(harness.vault.token().as_deref(), Some(TOKEN));

    let posts = harness
        .platform
        .seen()
        .iter()
        .filter(|seen| seen.method == "POST" && seen.path == "/api/v1/me/devices")
        .count();

    assert_eq!(posts, 1);
}

#[test]
fn a_device_the_platform_already_knows_is_reused() {
    let harness = harness(BuildKind::Production);

    locked(&harness.world).devices.push(device(
        "d-old",
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFake other-comment",
    ));

    let (answer, _) = sign_in(&harness);

    assert_eq!(
        answer
            .ok()
            .and_then(|state| state.view.device)
            .map(|device| device.id),
        Some("d-old".to_owned())
    );
    assert!(
        harness
            .platform
            .seen()
            .iter()
            .all(|seen| seen.method != "POST" || seen.path != "/api/v1/me/devices")
    );
}

#[test]
fn a_refused_expired_or_too_old_sign_in_keeps_no_session() {
    let denied = harness(BuildKind::Production);
    locked(&denied.world).polls = VecDeque::from(["access_denied"]);

    assert_eq!(sign_in(&denied).0.map(drop), Err(AccountError::Denied));

    let expired = harness(BuildKind::Production);
    locked(&expired.world).polls = VecDeque::from(["expired_token"]);

    assert_eq!(sign_in(&expired).0.map(drop), Err(AccountError::Expired));

    let stale = harness(BuildKind::Production);
    locked(&stale.world).add_device = Some(Answer::json(
        403,
        r#"{"error":{"code":"reauthentication_required","message":"sign in again"}}"#,
    ));

    assert_eq!(
        sign_in(&stale).0.map(drop),
        Err(AccountError::Reauthenticate)
    );

    for harness in [denied, expired, stale] {
        assert_eq!(harness.vault.token(), None);
    }
}

#[test]
fn a_cancelled_sign_in_stops_and_the_next_one_starts_afresh() {
    let harness = harness(BuildKind::Production);
    let cancelling = Arc::new(AtomicI64::new(1));
    let (account, flag) = (harness.account.clone(), cancelling.clone());

    locked(&harness.world).polls = VecDeque::from([
        "authorization_pending",
        "authorization_pending",
        "authorized",
    ]);
    *locked(&harness.on_wait) = Box::new(move || {
        if flag.load(Ordering::SeqCst) == 1 {
            account.cancel_sign_in();
        }
    });

    assert_eq!(sign_in(&harness).0.map(drop), Err(AccountError::Cancelled));
    assert_eq!(harness.account.state().view.identity, None);

    cancelling.store(0, Ordering::SeqCst);

    assert!(sign_in(&harness).0.is_ok());
}

#[test]
fn a_sign_in_cancelled_while_a_poll_stalls_ends_at_once() {
    let harness = harness(BuildKind::Production);
    let (world, account) = (harness.world.clone(), harness.account.clone());
    let polled = Arc::new(Mutex::new(None::<Instant>));
    let noted = polled.clone();

    harness.platform.answer_with(move |request| {
        if request.path == "/api/auth/device/token" {
            let account = account.clone();

            *locked(&noted) = Some(Instant::now());
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                account.cancel_sign_in();
            });
            std::thread::sleep(Duration::from_secs(5));
        }

        route(&world, request)
    });

    assert_eq!(sign_in(&harness).0.map(drop), Err(AccountError::Cancelled));

    let polled = (*locked(&polled)).unwrap_or_else(|| panic!("no poll reached the platform"));

    assert!(polled.elapsed() < Duration::from_secs(2));
}

#[test]
fn the_licence_holds_seven_days_without_the_platform_and_not_eight() {
    let harness = harness(BuildKind::Production);

    let _ = sign_in(&harness);

    assert!(matches!(
        harness.account.state().usage,
        UsageRight::Granted {
            source: RightSource::Platform,
            ..
        }
    ));

    harness.now.fetch_add(6 * DAY_MS, Ordering::SeqCst);

    assert!(matches!(
        harness.account.state().usage,
        UsageRight::Granted {
            source: RightSource::Cache,
            ..
        }
    ));
    assert!(harness.account.guard().is_ok());

    harness.now.fetch_add(TOLERANCE_MS, Ordering::SeqCst);

    assert!(matches!(
        harness.account.state().usage,
        UsageRight::Stale { .. }
    ));
    assert_eq!(
        harness
            .account
            .guard()
            .map_err(|error| error.code().to_owned()),
        Err("license_required".to_owned())
    );
}

#[test]
fn a_revoked_session_is_refused_at_once_but_an_unreachable_platform_keeps_the_cache() {
    let revoked = harness(BuildKind::Production);
    let _ = sign_in(&revoked);

    locked(&revoked.world).me = Answer::json(401, "{}");

    assert!(matches!(
        revoked.account.refresh().usage,
        UsageRight::Absent { .. }
    ));
    assert_eq!(revoked.vault.token(), None);

    let offline = harness(BuildKind::Production);
    let _ = sign_in(&offline);

    locked(&offline.world).me = Answer::json(503, "{}");

    assert!(matches!(
        offline.account.refresh().usage,
        UsageRight::Granted { .. }
    ));
    assert_eq!(offline.vault.token().as_deref(), Some(TOKEN));
}

#[test]
fn a_suspended_organization_is_told_from_one_past_its_free_servers() {
    let suspended = harness(BuildKind::Production);
    locked(&suspended.world).me = Answer::json(
        200,
        &me("suspended", json!({ "used": 2, "limit": 3 }), "o1", "owner"),
    );
    let _ = sign_in(&suspended);

    assert!(matches!(
        suspended.account.state().usage,
        UsageRight::Suspended { .. }
    ));
    assert_eq!(
        suspended
            .account
            .guard()
            .map_err(|error| error.code().to_owned()),
        Err("server_suspended".to_owned())
    );

    let over = harness(BuildKind::Production);
    locked(&over.world).me = Answer::json(
        200,
        &me("suspended", json!({ "used": 4, "limit": 3 }), "o1", "owner"),
    );
    let _ = sign_in(&over);

    assert_eq!(
        over.account.guard().map(drop),
        Err(AccountError::Unlicensed {
            used: 4,
            free: 3,
            support: "support@pupitre.test".to_owned()
        })
    );
    assert_eq!(
        serde_json::to_value(over.account.state().usage).unwrap_or_default(),
        json!({ "status": "unlicensed", "servers": { "used": 4, "limit": 3 }, "consoleUrl": format!("{}/dashboard", over.platform.url) })
    );
}

#[test]
fn without_an_account_production_refuses_and_development_works() {
    let production = harness(BuildKind::Production);

    assert_eq!(
        production.account.guard().map(drop),
        Err(AccountError::Required {
            console: format!("{}/dashboard", production.platform.url)
        })
    );

    let development = harness(BuildKind::Development);

    assert!(development.account.guard().is_ok());
    assert_eq!(
        development
            .account
            .enroll(&EnrollInput {
                device_id: "d1".to_owned(),
                host: "203.0.113.4".to_owned(),
                port: None,
                ssh_user: None,
                fingerprint: None,
                probe: EnrollProbe {
                    arch: "amd64".to_owned()
                },
            })
            .map(drop),
        Err(AccountError::SignedOut)
    );
}

#[test]
fn enrolment_keeps_its_token_on_this_side_once() {
    let harness = harness(BuildKind::Production);
    let _ = sign_in(&harness);

    let enrollment = harness
        .account
        .enroll(&EnrollInput {
            device_id: "d-new".to_owned(),
            host: "203.0.113.4".to_owned(),
            port: Some(2222),
            ssh_user: Some("root".to_owned()),
            fingerprint: None,
            probe: EnrollProbe {
                arch: "arm64".to_owned(),
            },
        })
        .unwrap_or_else(|error| panic!("{error}"));
    let sent = harness
        .platform
        .seen()
        .into_iter()
        .find(|seen| seen.path == "/api/v1/servers/enroll")
        .map(|seen| serde_json::from_str::<Value>(&seen.body).unwrap_or_default());

    assert_eq!(enrollment.server_id, "srv-1");
    assert_eq!(
        sent,
        Some(
            json!({ "device_id": "d-new", "host": "203.0.113.4", "port": 2222, "ssh_user": "root", "probe": { "arch": "arm64" } })
        )
    );
    assert_eq!(
        harness
            .account
            .held_enrollment("srv-1")
            .map(|held| held.release.version),
        Some("2.7.0".to_owned())
    );
    assert_eq!(
        harness.account.take_enrollment_token("srv-1").as_deref(),
        Some("enr-secret")
    );
    assert_eq!(harness.account.take_enrollment_token("srv-1"), None);
}

#[test]
fn forgetting_a_server_revokes_then_erases_and_stops_at_a_refusal() {
    let harness = harness(BuildKind::Production);
    let _ = sign_in(&harness);

    assert_eq!(harness.account.forget_server("srv-1"), Ok(()));

    locked(&harness.world).deletes = VecDeque::from([Answer::json(
        403,
        r#"{"error":{"code":"forbidden","message":"not yours"}}"#,
    )]);

    assert_eq!(
        harness
            .account
            .forget_server("srv-2")
            .map_err(|error| error.code().to_owned()),
        Err("forbidden".to_owned())
    );

    let deletes: Vec<String> = harness
        .platform
        .seen()
        .into_iter()
        .filter(|seen| seen.method == "DELETE")
        .map(|seen| seen.path)
        .collect();

    assert_eq!(
        deletes,
        [
            "/api/v1/servers/srv-1",
            "/api/v1/servers/srv-1",
            "/api/v1/servers/srv-2"
        ]
    );
}

#[test]
fn switching_organization_follows_the_new_role_and_this_device_cannot_revoke_itself() {
    let harness = harness(BuildKind::Production);
    let _ = sign_in(&harness);

    let switched = harness.account.switch_organization("o2");

    assert_eq!(
        switched.view.identity.and_then(|identity| identity.role),
        Some("member".to_owned())
    );
    assert_eq!(
        harness.account.revoke_device("d-new"),
        Err(AccountError::OwnDevice)
    );
    assert_eq!(harness.account.revoke_device("d-other"), Ok(()));
}
