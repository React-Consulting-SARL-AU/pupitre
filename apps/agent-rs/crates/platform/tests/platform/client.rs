use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gocompat::context::Context;
use gocompat::json::Value;
use platform::{Cause, Client, Enrollment, Failure, Heartbeat};
use time::macros::datetime;

use crate::support::{Reply, Request, serve, tls_one_dot_one};

fn client(url: &str) -> Client {
    Client { base_url: url.to_string(), token: "jeton".to_string(), ..Client::default() }
}

fn seen() -> (Arc<Mutex<Vec<Request>>>, impl Fn(&Request) + Send + Sync + 'static) {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let keep = requests.clone();

    (requests, move |request: &Request| keep.lock().unwrap().push(request.clone()))
}

#[test]
fn release_carries_the_server_token() {
    let (requests, record) = seen();
    let server = serve(move |request| {
        record(request);
        Reply::ok("ELF")
    });

    let body = client(&server.url).release(&Context::background(), "1.2.3").unwrap();

    assert_eq!(body, b"ELF");
    assert_eq!(requests.lock().unwrap()[0].header("Authorization"), Some("Bearer jeton"));
}

#[test]
fn every_call_says_which_agent_makes_it() {
    let (requests, record) = seen();
    let server = serve(move |request| {
        record(request);
        Reply::ok("")
    });

    Client { version: "1.4.0".into(), ..client(&server.url) }.release(&Context::background(), "1.2.3").unwrap();
    Client { token: String::new(), ..client(&server.url) }.exchange(&Context::background(), &Enrollment::default()).unwrap_err();

    let requests = requests.lock().unwrap();
    assert_eq!(requests[0].header("User-Agent"), Some("pupitred/1.4.0"));
    assert_eq!(requests[0].header("Accept"), Some("*/*"));
    assert_eq!(requests[0].header("Content-Type"), None);
    assert_eq!(requests[1].header("User-Agent"), Some("pupitred"));
    assert_eq!(requests[1].header("Content-Type"), Some("application/json"));
}

#[test]
fn a_cancelled_context_stops_the_call() {
    let server = serve(|_| Reply::ok("").after(Duration::from_secs(30)));
    let (ctx, cancel) = Context::background().with_cancel();
    cancel.cancel();

    let error = client(&server.url).state(&ctx).unwrap_err();

    assert!(error.canceled(), "got {error}, want the cancellation");
    assert_eq!(error.to_string(), format!("/agent/state : Get \"{}/agent/state\": context canceled", server.url));
}

#[test]
fn a_context_cancelled_in_flight_hands_the_line_back() {
    let server = serve(|_| Reply::ok("").after(Duration::from_secs(30)));
    let (ctx, cancel) = Context::background().with_cancel();

    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        cancel.cancel();
    });

    let started = Instant::now();
    let error = client(&server.url).state(&ctx).unwrap_err();

    assert!(error.canceled() && started.elapsed() < Duration::from_secs(2), "got {error} after {:?}", started.elapsed());
}

#[test]
fn the_client_refuses_a_tls_below_one_dot_two() {
    let error = client(&tls_one_dot_one()).state(&Context::background()).unwrap_err();

    assert!(error.to_string().contains("protocol version"), "got {error}, want a refused handshake");
}

#[test]
fn release_asks_for_the_version_of_the_request() {
    let (requests, record) = seen();
    let server = serve(move |request| {
        record(request);
        Reply::ok("")
    });

    client(&format!("{}/api/v1", server.url)).release(&Context::background(), "1.2.3").unwrap();
    client(&format!("{}/api/v1/", server.url)).release(&Context::background(), "1.2.3/../x").unwrap();

    let requests = requests.lock().unwrap();
    assert_eq!(requests[0].path, "/api/v1/agent/release/1.2.3");
    assert_eq!(requests[1].path, "/api/v1/agent/release/1.2.3%2F..%2Fx");
}

#[test]
fn release_follows_the_redirect_without_leaking_the_token() {
    let (requests, record) = seen();
    let storage = serve(move |request| {
        record(request);
        Reply::ok("signed binary")
    });
    let target = format!("{}/pupitred", storage.url);
    let server = serve(move |_| Reply::status(303).header("Location", &target));

    let body = client(&server.url).release(&Context::background(), "1.2.3").unwrap();

    assert_eq!(body, b"signed binary");
    assert_eq!(requests.lock().unwrap()[0].header("Authorization"), None, "the token followed the redirect");
}

#[test]
fn four_redirects_are_followed_and_the_fifth_refused() {
    let hops = |count: usize| {
        let url = Arc::new(Mutex::new(String::new()));
        let own = url.clone();
        let server = serve(move |request| {
            let hop: usize = request.path.trim_start_matches("/agent/release/1.2.3").trim_start_matches('/').parse().unwrap_or(0);
            if hop >= count {
                return Reply::ok("ELF");
            }

            Reply::status(302).header("Location", &format!("{}/agent/release/1.2.3/{}", own.lock().unwrap(), hop + 1))
        });
        *url.lock().unwrap() = server.url.clone();

        client(&server.url).release(&Context::background(), "1.2.3")
    };

    assert_eq!(hops(4).unwrap(), b"ELF");

    let error = hops(5).unwrap_err();
    assert!(matches!(error.cause.as_deref(), Some(Cause::Request { failure: Failure::TooManyRedirects, .. })), "{error:?}");
}

#[test]
fn release_tells_an_unknown_version_apart_from_a_failure() {
    let server = serve(|_| Reply::status(404));

    let error = client(&server.url).release(&Context::background(), "9.9.9").unwrap_err();

    assert!(error.not_found(), "error = {error}");
    assert_eq!(error.to_string(), "/agent/release/9.9.9 : the platform answered 404");
}

#[test]
fn a_refusal_names_the_console_of_the_platform_that_refused() {
    let server = serve(|_| Reply::status(401));

    let error = client(&format!("{}/api/v1", server.url)).release(&Context::background(), "1.2.3").unwrap_err();

    assert!(error.unauthorized() && !error.revoked(), "error = {error}");
    assert_eq!(error.console(), server.url);
}

#[test]
fn a_revoked_token_is_told_apart_by_its_code() {
    let server = serve(|_| Reply::status(401).body(r#"{"error":{"code":"invalid_server_token","message":"token révoqué"}}"#));

    let error = client(&server.url).state(&Context::background()).unwrap_err();

    assert!(error.revoked() && error.unauthorized(), "error = {error}");
}

#[test]
fn the_console_is_the_origin_of_the_platform_address() {
    let shared = platform::DEFAULT_BASE_URL.trim_end_matches("/api/v1");

    for (base, want) in [
        ("https://console.example.org/api/v1", "https://console.example.org"),
        ("http://127.0.0.1:8787/api/v1/", "http://127.0.0.1:8787"),
        ("", shared),
        ("not an address", shared),
    ] {
        assert_eq!(platform::console(base), want, "console({base:?})");
    }

    let mut unknown = platform::Error::default();
    unknown.status = 401;
    assert_eq!(unknown.console(), shared, "a refusal of no known platform names the shared one");
}

#[test]
fn release_refuses_a_body_beyond_the_cap() {
    let server = serve(|_| Reply::ok(&"x".repeat(64)));

    let error = Client { max_bytes: 16, ..client(&server.url) }.release(&Context::background(), "1.2.3").unwrap_err();

    assert_eq!(error.cause.as_deref(), Some(&Cause::OversizedAnswer(16)));
    assert!(error.to_string().contains("16 bytes"), "error = {error}");

    let exact = serve(|_| Reply::ok(&"x".repeat(16)));
    assert_eq!(Client { max_bytes: 16, ..client(&exact.url) }.release(&Context::background(), "1.2.3").unwrap().len(), 16);
}

#[test]
fn client_refuses_a_plaintext_platform() {
    let error = client("http://pupitre.example").release(&Context::background(), "1.2.3").unwrap_err();

    assert_eq!(error.to_string(), "/agent/release/1.2.3 : plaintext platform address: http://pupitre.example");
}

#[test]
fn client_refuses_to_call_without_a_token() {
    let error =
        Client { base_url: "https://pupitre.example".into(), ..Client::default() }.release(&Context::background(), "1.2.3").unwrap_err();

    assert_eq!(error.to_string(), "/agent/release/1.2.3 : no server token: this server is not enrolled");
}

#[test]
fn state_reads_everything_the_agent_polls() {
    let (requests, record) = seen();
    let server = serve(move |request| {
        record(request);
        Reply::ok(
            r#"{"license":"grace","valid_until":"2026-09-05T12:00:00.000Z","authorized_keys":["ssh-ed25519 AAAA jordan@laptop"],"target_version":"1.4.0","hostname":"vps"}"#,
        )
    });

    let state = client(&server.url).state(&Context::background()).unwrap();

    let request = &requests.lock().unwrap()[0];
    assert_eq!((request.method.as_str(), request.path.as_str()), ("GET", "/agent/state"));
    assert!(state.license == "grace" && state.target_version == "1.4.0" && state.hostname == "vps", "state = {state:?}");
    assert!(state.keys.is_none(), "keys = {:?}", state.keys);
    assert_eq!(state.valid_until, datetime!(2026-09-05 12:00 UTC));
}

#[test]
fn state_reads_the_license_and_never_the_legacy_entitlement() {
    let server = serve(|_| {
        Reply::ok(r#"{"license":"suspended","entitlement":"valid","valid_until":"2026-09-05T12:00:00.000Z","authorized_keys":[]}"#)
    });

    assert_eq!(client(&server.url).state(&Context::background()).unwrap().license, "suspended");
}

#[test]
fn state_tells_absent_keys_from_an_empty_list() {
    for (answer, want) in [
        (r#"{"license":"valid","valid_until":"2026-09-05T12:00:00.000Z","keys":[]}"#, 0),
        (
            r#"{"license":"valid","valid_until":"2026-09-05T12:00:00.000Z","keys":[{"public_key":"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAINIqIikYhGRpaqoJuvKifjn/NLVieWICV3MrBVyZO2Lj","user_id":"u1","device_id":"d1","approvals":[]}]}"#,
            1,
        ),
    ] {
        let server = serve(move |_| Reply::ok(answer));

        let state = client(&server.url).state(&Context::background()).unwrap();
        assert_eq!(state.keys.map(|keys| keys.len()), Some(want), "{answer}");
    }
}

#[test]
fn state_carries_the_version_floor_of_the_server() {
    let server = serve(|_| {
        Reply::ok(
            r#"{"license":"valid","valid_until":"2026-09-05T12:00:00.000Z","authorized_keys":[],"target_version":"1.4.0","minimum_version":"1.2.0","hostname":"vps"}"#,
        )
    });

    assert_eq!(client(&server.url).state(&Context::background()).unwrap().minimum_version, "1.2.0");
}

#[test]
fn state_accepts_a_null_target_version() {
    let server = serve(|_| {
        Reply::ok(
            r#"{"license":"valid","valid_until":"2026-09-05T12:00:00.000Z","authorized_keys":[],"target_version":null,"hostname":"vps"}"#,
        )
    });

    assert_eq!(client(&server.url).state(&Context::background()).unwrap().target_version, "");
}

#[test]
fn an_unreadable_state_says_so() {
    let server = serve(|_| Reply::ok(r#"{"license":5}"#));

    let error = client(&server.url).state(&Context::background()).unwrap_err();

    assert_eq!(error.to_string(), "/agent/state : unreadable answer");
}

#[test]
fn release_metadata_reads_the_fingerprint_and_the_signature() {
    let (requests, record) = seen();
    let server = serve(move |request| {
        record(request);
        Reply::ok(&format!(
            r#"{{"version":"1.4.0","arch":"amd64","sha256":"{}","signature":"c2lnbmF0dXJl","channel":"stable"}}"#,
            "a".repeat(64)
        ))
    });

    let info = client(&server.url).release_metadata(&Context::background(), "1.4.0").unwrap();

    let request = &requests.lock().unwrap()[0];
    assert_eq!((request.method.as_str(), request.path.as_str()), ("GET", "/agent/release/1.4.0/metadata"));
    assert_eq!(request.header("Authorization"), Some("Bearer jeton"));
    assert!(
        info.version == "1.4.0" && info.arch == "amd64" && info.signature == "c2lnbmF0dXJl" && info.sha256 == "a".repeat(64),
        "{info:?}"
    );
}

#[test]
fn release_metadata_refuses_an_answer_without_a_signature() {
    let server = serve(|_| Reply::ok(r#"{"version":"1.4.0","arch":"amd64","sha256":"","signature":"","channel":"stable"}"#));

    let error = client(&server.url).release_metadata(&Context::background(), "1.4.0").unwrap_err();

    assert_eq!(error.to_string(), "/agent/release/1.4.0/metadata : incomplete answer: without hash or signature");
}

#[test]
fn exchange_trades_the_enrolment_token_without_a_server_token() {
    let (requests, record) = seen();
    let server = serve(move |request| {
        record(request);
        Reply::ok(r#"{"server_token":"jeton-de-serveur"}"#)
    });

    let enrollment = Enrollment {
        token: "jeton-d-enrolement".into(),
        host_public_key: "ssh-ed25519 AAAA root@vps".into(),
        agent_version: "1.2.3".into(),
        arch: "amd64".into(),
    };
    let token = Client { token: String::new(), ..client(&server.url) }.exchange(&Context::background(), &enrollment).unwrap();

    let request = &requests.lock().unwrap()[0];
    assert_eq!(token, "jeton-de-serveur");
    assert_eq!((request.method.as_str(), request.path.as_str()), ("POST", "/agent/exchange"));
    assert_eq!(request.header("Authorization"), None);
    assert_eq!(
        String::from_utf8_lossy(&request.body),
        r#"{"enrollment_token":"jeton-d-enrolement","host_public_key":"ssh-ed25519 AAAA root@vps","agent_version":"1.2.3","arch":"amd64"}"#
    );
}

#[test]
fn exchange_carries_the_refusal_of_the_platform() {
    let server = serve(|_| Reply::status(409).body(r#"{"error":{"code":"enrollment_used","message":"jeton déjà échangé"}}"#));

    let error = Client { token: String::new(), ..client(&server.url) }
        .exchange(&Context::background(), &Enrollment { token: "x".into(), ..Enrollment::default() })
        .unwrap_err();

    assert!(error.code == "enrollment_used" && error.status == 409, "error = {error:?}");
    assert_eq!(error.to_string(), "/agent/exchange : jeton déjà échangé (409)");
}

#[test]
fn beat_sends_the_sample_and_accepts_an_empty_answer() {
    let (requests, record) = seen();
    let server = serve(move |request| {
        record(request);
        Reply::status(204)
    });

    let beat = Heartbeat {
        disk: 41.0,
        ram: 62.0,
        load: 0.4,
        stack_version: "1.2.3".into(),
        agent_version: "1.2.3".into(),
        ..Heartbeat::default()
    };
    client(&server.url).beat(&Context::background(), &beat).unwrap();

    let request = &requests.lock().unwrap()[0];
    assert_eq!(request.header("Authorization"), Some("Bearer jeton"));
    assert_eq!(
        String::from_utf8_lossy(&request.body),
        r#"{"disk":41,"ram":62,"load":0.4,"sessions":[],"stack_version":"1.2.3","modules":[],"agent_version":"1.2.3"}"#
    );

    let body: Value = gocompat::json::unmarshal(&request.body).unwrap();
    assert!(body["sessions"].is_array() && body["modules"].is_array(), "body = {body}");
}

#[test]
fn beat_refuses_without_a_token() {
    let error = Client { base_url: "https://pupitre.example".into(), ..Client::default() }
        .beat(&Context::background(), &Heartbeat::default())
        .unwrap_err();

    assert!(error.to_string().contains("no server token"), "error = {error}");
}

#[test]
fn exchange_gives_up_on_a_platform_that_does_not_answer() {
    let server = serve(|_| Reply::ok("").after(Duration::from_secs(30)));
    let held = Client { base_url: server.url.clone(), control_timeout: Duration::from_millis(40), ..Client::default() };

    let started = Instant::now();
    let error = held
        .exchange(
            &Context::background(),
            &Enrollment { token: "jeton".into(), host_public_key: "ssh-ed25519 AAAA".into(), ..Enrollment::default() },
        )
        .unwrap_err();

    assert!(started.elapsed() < Duration::from_secs(2), "the exchange holds the line past its timeout");
    assert!(matches!(error.cause.as_deref(), Some(Cause::Request { failure: Failure::Timeout { reading_body: false }, .. })), "{error:?}");
    assert_eq!(
        error.to_string(),
        format!(
            "/agent/exchange : Post \"{}/agent/exchange\": context deadline exceeded (Client.Timeout exceeded while awaiting headers)",
            server.url
        )
    );
}

#[test]
fn release_keeps_the_long_timeout() {
    let server = serve(|_| Reply::ok("ELF").after(Duration::from_millis(80)));

    let body =
        Client { control_timeout: Duration::from_millis(1), ..client(&server.url) }.release(&Context::background(), "1.2.3").unwrap();

    assert_eq!(body, b"ELF");
}

#[test]
fn nothing_listening_is_a_refused_connection() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);

    let error = client(&format!("http://{address}")).state(&Context::background()).unwrap_err();

    assert_eq!(
        error.to_string(),
        format!("/agent/state : Get \"http://{address}/agent/state\": dial tcp {address}: connect: connection refused")
    );
}
