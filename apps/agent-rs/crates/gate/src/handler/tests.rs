use std::io::{BufReader, Cursor, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::{COOKIE_MAX_AGE, Gate};
use crate::http::{Body, Framing, Headers, Request, encode_query, read_head, read_request};
use crate::limiter::{FAILURE_CEILING, FAILURE_WINDOW, Limiter};
use crate::proxy::{Forwarded, Hangup};
use crate::serve::exchange;
use crate::{Access, COOKIE, HEADER, IDENTITY_HEADER, Key, LOGIN_PATH, Route, hash, key_id};

const SHOP_KEY: &str = "ppk_shopkey00001_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER_KEY: &str = "ppk_otherkey0001_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const ALL_KEY: &str = "ppk_allprojects1_cccccccccccccccccccccccccccccccc";
const SECRET: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[derive(Debug, Default, Serialize, Deserialize)]
struct Seen {
    host: String,
    uri: String,
    key: String,
    cookie: String,
    identity: String,
    forwarded: String,
    authorization: String,
    names: Vec<String>,
}

/// An origin that answers every request with what it saw of it.
fn upstream() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();

    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            thread::spawn(move || {
                let Ok(writer) = stream.try_clone() else {
                    return;
                };

                let mut reader = BufReader::new(stream);
                let Ok(Some(r)) = read_request(Box::new(&mut reader), Box::new(writer.try_clone().unwrap()), "") else {
                    return;
                };

                let seen = Seen {
                    host: r.host.clone(),
                    uri: r.uri(),
                    key: r.headers.get(HEADER).into(),
                    cookie: r.headers.get("Cookie").into(),
                    identity: r.headers.get(IDENTITY_HEADER).into(),
                    forwarded: r.headers.get("X-Forwarded-Host").into(),
                    authorization: r.headers.get("Authorization").into(),
                    names: r.headers.iter().map(|(name, _)| name.clone()).collect(),
                };
                let body = serde_json::to_string(&seen).unwrap() + "\n";

                let mut writer = writer;
                let _ = write!(writer, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
            });
        }
    });

    address
}

fn access() -> Access {
    Access {
        secret: SECRET.into(),
        keys: vec![
            Key {
                id: "shopkey00001".into(),
                name: "Simulateur iOS".into(),
                hash: hash(SHOP_KEY),
                projects: Some(vec!["shop".into()]),
                ..Key::default()
            },
            Key {
                id: "otherkey0001".into(),
                name: "Other".into(),
                hash: hash(OTHER_KEY),
                projects: Some(vec!["blog".into()]),
                ..Key::default()
            },
            Key { id: "allprojects1".into(), name: "Ce Mac".into(), hash: hash(ALL_KEY), ..Key::default() },
        ],
    }
}

fn shop(origin: &str) -> Route {
    Route { hostname: "shop.example.dev".into(), upstream: origin.into(), project: "shop".into(), protected: true }
}

fn gate_for() -> (Gate, String) {
    let origin = upstream();

    let gate = Gate::new();
    gate.load(
        access(),
        vec![
            shop(&origin),
            Route { hostname: "hooks.example.dev".into(), upstream: origin.clone(), project: "shop".into(), protected: false },
        ],
    );

    (gate, origin)
}

/// httptest.NewRequest: an absolute target names the host, the caller is 192.0.2.1.
fn request(method: &str, target: &str, headers: &[(&str, &str)]) -> Request<'static> {
    with_body(method, target, headers, Vec::new())
}

fn with_body(method: &str, target: &str, headers: &[(&str, &str)], body: Vec<u8>) -> Request<'static> {
    let rest = target.split_once("://").map_or(target, |(_, rest)| rest);
    let at = rest.find('/').unwrap_or(rest.len());
    let (path, query) = rest[at..].split_once('?').unwrap_or((&rest[at..], ""));

    let mut fields = Headers::default();
    for (name, value) in headers {
        fields.set(name, *value);
    }

    let framing = Framing::Length(body.len() as u64);

    Request {
        method: method.into(),
        path: path.into(),
        query: query.into(),
        force_query: false,
        host: rest[..at].into(),
        headers: fields,
        remote: "192.0.2.1:1234".into(),
        minor: 1,
        trailers: Vec::new(),
        body: Body::new(Box::new(Cursor::new(body)), framing),
    }
}

/// url.Values.Encode, as the Go test posts the form.
fn login(pairs: &[(&str, &str)]) -> Request<'static> {
    let form = encode_query(pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect());

    with_body(
        "POST",
        &format!("https://shop.example.dev{LOGIN_PATH}"),
        &[("Content-Type", "application/x-www-form-urlencoded")],
        form.into_bytes(),
    )
}

#[derive(Debug)]
struct Recorded {
    status: u16,
    headers: Headers,
    body: String,
}

impl Recorded {
    fn cookies(&self) -> Vec<Cookie> {
        self.headers.values("Set-Cookie").iter().map(|line| Cookie::parse(line)).collect()
    }
}

#[derive(Debug)]
struct Cookie {
    name: String,
    value: String,
    secure: bool,
    http_only: bool,
    max_age: u32,
}

impl Cookie {
    fn parse(line: &str) -> Cookie {
        let mut parts = line.split(';').map(str::trim);
        let (name, value) = parts.next().unwrap().split_once('=').unwrap();
        let mut cookie = Cookie { name: name.into(), value: value.into(), secure: false, http_only: false, max_age: 0 };

        for part in parts {
            match part.split_once('=') {
                Some(("Max-Age", age)) => cookie.max_age = age.parse().unwrap(),
                None if part == "Secure" => cookie.secure = true,
                None if part == "HttpOnly" => cookie.http_only = true,
                _ => {}
            }
        }

        cookie
    }
}

fn serve(gate: &Gate, mut r: Request<'_>) -> Recorded {
    let mut out = Vec::new();
    exchange(gate, &mut r, &mut out, &Hangup::new(None)).unwrap();

    let mut reader = Cursor::new(out);
    let head = read_head(&mut reader).unwrap().unwrap();

    let mut slots = [httparse::EMPTY_HEADER; 64];
    let mut parsed = httparse::Response::new(&mut slots);
    parsed.parse(&head).unwrap();

    let mut headers = Headers::default();
    for header in parsed.headers.iter() {
        headers.add(header.name, String::from_utf8_lossy(header.value));
    }

    let framing = if headers.get("Transfer-Encoding") == "chunked" {
        Framing::Chunked
    } else {
        headers.get("Content-Length").parse().map_or(Framing::Close, Framing::Length)
    };

    let mut body = String::new();
    Body::new(Box::new(reader), framing).read_to_string(&mut body).unwrap();

    Recorded { status: parsed.code.unwrap(), headers, body }
}

fn decoded(recorded: &Recorded) -> Seen {
    assert_eq!(recorded.status, 200, "want the site's answer: {}", recorded.body);

    serde_json::from_str(&recorded.body).unwrap_or_else(|_| panic!("not the site's answer: {}", recorded.body))
}

#[test]
fn a_header_key_reaches_the_site_without_the_key() {
    let (gate, _) = gate_for();

    let got = decoded(&serve(
        &gate,
        request("GET", "https://shop.example.dev/api/cart?id=3", &[(HEADER, SHOP_KEY), ("Authorization", "Bearer site")]),
    ));

    assert!(got.key.is_empty(), "the site must never see the key: {got:?}");
    assert!(got.uri == "/api/cart?id=3" && got.identity == "Simulateur%20iOS" && got.forwarded == "shop.example.dev", "got {got:?}");
    assert!(!got.host.contains("example.dev"), "the site must see its own origin as Host, as the exposure sent it: {got:?}");
}

#[test]
fn the_sites_own_authorization_is_left_alone() {
    let (gate, _) = gate_for();

    let got =
        decoded(&serve(&gate, request("GET", "https://shop.example.dev/", &[(HEADER, SHOP_KEY), ("Authorization", "Bearer site-token")])));

    assert_eq!(got.authorization, "Bearer site-token", "want the site's own");
}

#[test]
fn a_key_for_another_project_is_refused() {
    let (gate, _) = gate_for();

    let w = serve(&gate, request("GET", "https://shop.example.dev/api", &[(HEADER, OTHER_KEY), ("Accept", "application/json")]));

    assert!(w.status == 401 && w.body.contains(r#""code":"access_required""#), "status {} body {}", w.status, w.body);
}

#[test]
fn a_server_wide_key_opens_every_project() {
    let (gate, _) = gate_for();

    decoded(&serve(&gate, request("GET", "https://shop.example.dev/", &[(HEADER, ALL_KEY)])));
}

#[test]
fn a_public_process_answers_without_a_key() {
    let (gate, _) = gate_for();

    let got = decoded(&serve(&gate, request("POST", "https://hooks.example.dev/stripe?x=1", &[(IDENTITY_HEADER, "forged")])));

    assert!(got.uri == "/stripe?x=1" && got.identity.is_empty(), "got {got:?}, want the request untouched and no forged identity");
}

#[test]
fn a_forged_identity_never_reaches_the_site() {
    let (gate, _) = gate_for();

    let got = decoded(&serve(&gate, request("GET", "https://shop.example.dev/", &[(HEADER, SHOP_KEY), (IDENTITY_HEADER, "admin")])));

    assert_eq!(got.identity, "Simulateur%20iOS", "want the key's name");
}

#[test]
fn a_browser_without_a_key_gets_the_login_page_at_the_address_it_asked_for() {
    let (gate, _) = gate_for();

    let w = serve(
        &gate,
        request(
            "GET",
            "https://shop.example.dev/shop/cart?ref=x&tab=2",
            &[("Sec-Fetch-Mode", "navigate"), ("Accept-Language", "fr-FR,fr;q=0.9")],
        ),
    );

    assert!(
        w.status == 401 && w.headers.get("Content-Type").contains("text/html"),
        "status {}, type {}",
        w.status,
        w.headers.get("Content-Type")
    );
    assert!(
        w.body.contains(r#"name="next" value="/shop/cart?ref=x&amp;tab=2""#) && w.body.contains("Accès protégé"),
        "the page must carry the path and query to come back to, in the visitor's language:\n{}",
        w.body
    );
}

#[test]
fn a_key_in_the_address_becomes_a_cookie_and_the_address_keeps_everything_else() {
    let cases = [
        (format!("/shop/cart?ref=x&pupitre_key={SHOP_KEY}&tab=2"), "/shop/cart?ref=x&tab=2"),
        (format!("/shop/cart?pupitre_key={SHOP_KEY}&a=1&a=2"), "/shop/cart?a=1&a=2"),
        (format!("/shop/cart?q=caf%C3%A9+cr%C3%A8me&pupitre_key={SHOP_KEY}"), "/shop/cart?q=caf%C3%A9+cr%C3%A8me"),
        (format!("/deep/path%2Fencoded?pupitre_key={SHOP_KEY}"), "/deep/path%2Fencoded"),
        (format!("/?pupitre_key={SHOP_KEY}"), "/"),
    ];

    for (target, want) in cases {
        let (gate, _) = gate_for();

        let w = serve(&gate, request("GET", &format!("https://shop.example.dev{target}"), &[("Sec-Fetch-Mode", "navigate")]));
        assert!(
            w.status == 303 && w.headers.get("Location") == want,
            "{target}: status {} location {:?}, want {want:?}",
            w.status,
            w.headers.get("Location")
        );

        let cookies = w.cookies();
        assert!(
            cookies.len() == 1
                && cookies[0].name == COOKIE
                && cookies[0].secure
                && cookies[0].http_only
                && cookies[0].max_age == COOKIE_MAX_AGE,
            "{target}: cookie {cookies:?}"
        );
    }
}

#[test]
fn the_cookie_opens_the_site_and_never_reaches_it() {
    let (gate, _) = gate_for();

    let first =
        serve(&gate, request("GET", &format!("https://shop.example.dev/?pupitre_key={SHOP_KEY}"), &[("Sec-Fetch-Mode", "navigate")]));
    let cookie = &first.cookies()[0];

    let line = format!(r#"session=abc; {COOKIE}={}; prefs={{"a":1}}"#, cookie.value);
    let w = serve(&gate, request("GET", "https://shop.example.dev/account", &[("Sec-Fetch-Mode", "navigate"), ("Cookie", &line)]));
    let got = decoded(&w);

    assert_eq!(got.cookie, r#"session=abc; prefs={"a":1}"#, "want its own cookies untouched");
    assert_eq!(w.cookies().len(), 1, "a navigation must renew the cookie");
}

#[test]
fn the_gate_cookie_never_reaches_the_site_under_a_spaced_name() {
    let (gate, _) = gate_for();

    let line = format!("a=1; {COOKIE} =forged; {COOKIE}\t=x; b=2");
    let got = decoded(&serve(&gate, request("GET", "https://shop.example.dev/", &[(HEADER, SHOP_KEY), ("Cookie", &line)])));

    assert_eq!(got.cookie, "a=1; b=2");
}

#[test]
fn no_spelling_of_the_identity_header_reaches_the_site() {
    let (gate, _) = gate_for();

    for target in ["https://hooks.example.dev/", "https://shop.example.dev/"] {
        let got = decoded(&serve(&gate, request("GET", target, &[(HEADER, SHOP_KEY), ("pupitre_identity", "admin")])));

        assert!(!got.names.iter().any(|name| name.eq_ignore_ascii_case("Pupitre_Identity")), "{target}: {got:?}");
    }
}

#[test]
fn an_expectation_go_does_not_know_is_refused_before_any_handler() {
    let (gate, _) = gate_for();

    let mut out = Vec::new();
    let mut r = request("POST", "https://hooks.example.dev/", &[("Expect", "x-anything")]);
    let forwarded = exchange(&gate, &mut r, &mut out, &Hangup::new(None)).unwrap();
    let text = String::from_utf8(out).unwrap();

    assert!(matches!(forwarded, Forwarded::Answered { reusable: false }));
    assert!(
        text.starts_with("HTTP/1.1 417 Expectation Failed\r\nConnection: close\r\n") && text.ends_with("Content-Length: 0\r\n\r\n"),
        "{text}"
    );
}

#[test]
fn a_revoked_keys_cookie_asks_again() {
    let (gate, origin) = gate_for();

    let first =
        serve(&gate, request("GET", &format!("https://shop.example.dev/?pupitre_key={SHOP_KEY}"), &[("Sec-Fetch-Mode", "navigate")]));
    let cookie = &first.cookies()[0];

    gate.load(Access { secret: SECRET.into(), keys: vec![] }, vec![shop(&origin)]);

    let line = format!("{COOKIE}={}", cookie.value);
    let w = serve(&gate, request("GET", "https://shop.example.dev/", &[("Accept", "text/html"), ("Cookie", &line)]));

    assert_eq!(w.status, 401, "want the login page once the key is revoked");
}

#[test]
fn a_forged_cookie_is_refused() {
    let (gate, _) = gate_for();

    let line = format!("{COOKIE}=allprojects1.AAAA");
    let w = serve(&gate, request("GET", "https://shop.example.dev/", &[("Accept", "application/json"), ("Cookie", &line)]));

    assert_eq!(w.status, 401, "want a refusal");
}

#[test]
fn a_program_with_a_key_in_the_query_is_served_in_place() {
    let (gate, _) = gate_for();

    let got = decoded(&serve(
        &gate,
        request("GET", &format!("https://shop.example.dev/events?pupitre_key={SHOP_KEY}&since=4"), &[("Accept", "text/event-stream")]),
    ));

    assert_eq!(got.uri, "/events?since=4", "want the key cut and the rest kept");
}

#[test]
fn a_web_socket_is_never_redirected() {
    let (gate, _) = gate_for();

    let w = serve(
        &gate,
        request(
            "GET",
            &format!("https://shop.example.dev/ws?pupitre_key={SHOP_KEY}"),
            &[("Upgrade", "websocket"), ("Connection", "Upgrade"), ("Sec-Fetch-Mode", "websocket")],
        ),
    );

    assert_ne!(w.status, 303, "a WebSocket cannot follow a redirect");
}

#[test]
fn a_preflight_passes_without_a_key() {
    let (gate, _) = gate_for();

    decoded(&serve(
        &gate,
        request(
            "OPTIONS",
            "https://shop.example.dev/api",
            &[("Access-Control-Request-Method", "POST"), ("Origin", "http://localhost:8081")],
        ),
    ));
}

#[test]
fn only_a_browser_shaped_preflight_passes_without_a_key() {
    let (gate, _) = gate_for();
    let refused = |r| serve(&gate, r).status == 401;

    assert!(refused(request("OPTIONS", "https://shop.example.dev/admin", &[("Access-Control-Request-Method", "DELETE")])), "no Origin");
    assert!(refused(with_body(
        "OPTIONS",
        "https://shop.example.dev/admin",
        &[("Access-Control-Request-Method", "DELETE"), ("Origin", "https://x.test")],
        b"drop table".to_vec(),
    )));
}

#[test]
fn the_login_form_comes_back_to_the_address_asked_for() {
    let (gate, _) = gate_for();

    let w = serve(&gate, login(&[("key", SHOP_KEY), ("next", "/shop/cart?ref=x&tab=2")]));

    assert!(
        w.status == 303 && w.headers.get("Location") == "/shop/cart?ref=x&tab=2",
        "status {} location {:?}",
        w.status,
        w.headers.get("Location")
    );
}

#[test]
fn the_login_form_never_sends_anywhere_else() {
    for next in ["https://evil.example", "//evil.example/x", "/\\evil.example", "javascript:alert(1)", ""] {
        let (gate, _) = gate_for();

        let w = serve(&gate, login(&[("key", SHOP_KEY), ("next", next)]));

        assert_eq!(w.headers.get("Location"), "/", "{next:?}: want the site's root");
    }
}

#[test]
fn a_wrong_key_in_the_form_shows_the_refusal() {
    let (gate, _) = gate_for();

    let w = serve(&gate, login(&[("key", OTHER_KEY), ("next", "/a?b=c")]));

    assert!(
        w.status == 401 && w.body.contains("does not open this site") && w.body.contains(r#"value="/a?b=c""#),
        "status {}:\n{}",
        w.status,
        w.body
    );
}

#[test]
fn refused_keys_are_throttled() {
    let (gate, _) = gate_for();

    let mut last = None;
    for _ in 0..=FAILURE_CEILING {
        last = Some(serve(&gate, request("GET", "https://shop.example.dev/", &[(HEADER, OTHER_KEY), ("CF-Connecting-IP", "203.0.113.9")])));
    }

    assert_eq!(last.unwrap().status, 429, "want the caller throttled");

    decoded(&serve(&gate, request("GET", "https://shop.example.dev/", &[(HEADER, SHOP_KEY), ("CF-Connecting-IP", "198.51.100.4")])));
}

#[test]
fn the_throttle_forgets_after_its_window() {
    let now = Arc::new(Mutex::new(Instant::now()));
    let clock = now.clone();
    let limiter = Limiter::new(Arc::new(move || *clock.lock().unwrap()));

    for _ in 0..=FAILURE_CEILING {
        limiter.failed("x");
    }

    assert!(limiter.blocked("x"), "want blocked");

    let later = *now.lock().unwrap() + FAILURE_WINDOW + Duration::from_secs(1);
    *now.lock().unwrap() = later;

    assert!(!limiter.blocked("x"), "want forgotten after the window");
}

#[test]
fn an_unknown_name_is_not_served() {
    let (gate, _) = gate_for();

    assert_eq!(serve(&gate, request("GET", "https://other.example.dev/", &[])).status, 404);
}

#[test]
fn the_host_is_matched_without_case_or_port() {
    let (gate, _) = gate_for();

    let mut r = request("GET", "https://shop.example.dev/", &[(HEADER, SHOP_KEY)]);
    r.host = "Shop.Example.Dev:443".into();

    decoded(&serve(&gate, r));
}

#[test]
fn key_id_reads_only_well_formed_keys() {
    assert_eq!(key_id(SHOP_KEY), Some("shopkey00001"));

    for bad in ["", "ppk_short_x", &SHOP_KEY.to_uppercase(), &format!("{SHOP_KEY}x")] {
        assert_eq!(key_id(bad), None, "{bad:?} must not read as a key");
    }
}

#[test]
fn an_unreachable_process_says_so() {
    let gate = Gate::new();
    gate.load(
        Access { secret: SECRET.into(), keys: vec![] },
        vec![Route { hostname: "down.example.dev".into(), upstream: "127.0.0.1:1".into(), project: "x".into(), protected: false }],
    );

    let w = serve(&gate, request("GET", "https://down.example.dev/", &[]));

    assert!(w.status == 502 && !w.body.is_empty(), "status {}", w.status);
}
