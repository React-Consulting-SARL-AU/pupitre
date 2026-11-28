use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::Instant;

use serde::Serialize;

use crate::http::{Framing, Headers, Request, Response, escaped_path, path_escape, query_unescape, valid_reference};
use crate::limiter::Limiter;
use crate::page::{locale_of, render, text};
use crate::proxy::Transport;
use crate::{Access, COOKIE, HEADER, IDENTITY_HEADER, Key, LOGIN_PATH, QUERY, Route, cookie_value, key_id, same_hash, valid_cookie};

/// Chrome caps a cookie at 400 days; every visit renews it, so a key never expires in the browser.
pub(crate) const COOKIE_MAX_AGE: u32 = 400 * 24 * 60 * 60;

pub(crate) const UNREACHABLE: &str = "the process behind this name is not answering";

/// What the gate does with a request: answer it itself, or send it on with these headers added to the answer.
pub(crate) enum Answer {
    Local(Response),
    Forward { upstream: String, headers: Headers },
}

pub(crate) struct Gate {
    loaded: RwLock<Loaded>,
    limiter: Limiter,
    transport: Transport,
}

#[derive(Default)]
struct Loaded {
    access: Access,
    routes: HashMap<String, Route>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Proof {
    None,
    Header,
    Query,
    Cookie,
}

struct Visit {
    key: Key,
    proof: Proof,
    shown: bool,
}

#[derive(Serialize)]
struct Refusal {
    error: RefusalBody,
}

#[derive(Serialize)]
struct RefusalBody {
    code: String,
    message: String,
    fix: String,
}

impl Gate {
    pub(crate) fn new() -> Gate {
        Gate { loaded: RwLock::new(Loaded::default()), limiter: Limiter::new(Arc::new(Instant::now)), transport: Transport::default() }
    }

    /// The origin connections every forwarded request shares.
    pub(crate) fn transport(&self) -> &Transport {
        &self.transport
    }

    pub(crate) fn load(&self, access: Access, routes: Vec<Route>) {
        let by_host = routes.into_iter().map(|route| (route.hostname.to_lowercase(), route)).collect();

        *self.loaded.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Loaded { access, routes: by_host };
    }

    fn snapshot(&self, host: &str) -> Option<(Route, Access)> {
        let loaded = self.loaded.read().unwrap_or_else(|poisoned| poisoned.into_inner());

        loaded.routes.get(host).map(|route| (route.clone(), loaded.access.clone()))
    }

    pub(crate) fn handle(&self, r: &mut Request<'_>) -> Answer {
        let Some((route, access)) = self.snapshot(&host_of(&r.host)) else {
            return Answer::Local(Response::error(404, "unknown host"));
        };

        drop_identity(&mut r.headers);

        if !route.protected {
            return forward(&route, Headers::default());
        }

        if r.decoded_path() == LOGIN_PATH {
            return Answer::Local(self.login(r, &route, &access));
        }

        if preflight(r) {
            strip(r);
            return forward(&route, Headers::default());
        }

        let visit = identify(r, &route, &access);

        if visit.proof == Proof::None {
            let mut status = 401;
            if visit.shown && self.limiter.failed(&client_ip(r)) {
                status = 429;
            }

            return Answer::Local(refuse(r, status, &without_key(r), refused_when(visit.shown)));
        }

        if visit.proof == Proof::Query && page(r) {
            let mut response = redirect(&without_key(r));
            set_cookie(&mut response.headers, &access.secret, &visit.key);

            return Answer::Local(response);
        }

        let mut headers = Headers::default();
        if visit.proof == Proof::Cookie && page(r) {
            set_cookie(&mut headers, &access.secret, &visit.key);
        }

        strip(r);
        r.headers.set(IDENTITY_HEADER, path_escape(&visit.key.name));

        forward(&route, headers)
    }

    fn login(&self, r: &mut Request<'_>, route: &Route, access: &Access) -> Response {
        if r.method != "POST" {
            return Response::error(404, "404 page not found");
        }

        let form = r.post_form();
        let field = |name: &str| form.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str()).unwrap_or_default();
        let next = safe_next(field("next"));

        if self.limiter.blocked(&client_ip(r)) {
            return refuse(r, 429, &next, "");
        }

        let Some(key) = open(access, field("key").trim(), &route.project) else {
            self.limiter.failed(&client_ip(r));
            return refuse(r, 401, &next, "gate.page.refused");
        };

        let mut response = redirect(&next);
        set_cookie(&mut response.headers, &access.secret, &key);

        response
    }
}

fn forward(route: &Route, headers: Headers) -> Answer {
    Answer::Forward { upstream: route.upstream.clone(), headers }
}

/// A key shown and refused counts against the caller; a cookie from a revoked key only asks again.
fn identify(r: &Request<'_>, route: &Route, access: &Access) -> Visit {
    let unproven = |shown| Visit { key: Key::default(), proof: Proof::None, shown };
    let check = |shown: &str, via| match open(access, shown, &route.project) {
        Some(key) => Visit { key, proof: via, shown: true },
        None => unproven(true),
    };

    let header = r.headers.get(HEADER);
    if !header.is_empty() {
        return check(header, Proof::Header);
    }

    let query = r.query_value(QUERY);
    if !query.is_empty() {
        return check(&query, Proof::Query);
    }

    let Some(cookie) = r.cookie(COOKIE) else {
        return unproven(false);
    };

    let Some((id, signature)) = cookie.split_once('.') else {
        return unproven(false);
    };

    match access.find(id) {
        Some(key) if key.opens(&route.project) && valid_cookie(&access.secret, key, signature) => {
            Visit { key: key.clone(), proof: Proof::Cookie, shown: false }
        }
        _ => unproven(false),
    }
}

fn refused_when(shown: bool) -> &'static str {
    if shown { "gate.page.refused" } else { "" }
}

fn open(access: &Access, shown: &str, project: &str) -> Option<Key> {
    let key = access.find(key_id(shown)?)?;

    if !same_hash(shown, &key.hash) || !key.opens(project) {
        return None;
    }

    Some(key.clone())
}

/// Stricter than Go: only what a browser sends as a preflight, with its Origin and no body, passes without a key.
fn preflight(r: &Request<'_>) -> bool {
    r.method == "OPTIONS"
        && !r.headers.get("Access-Control-Request-Method").is_empty()
        && !r.headers.get("Origin").is_empty()
        && r.body.framing() == Framing::Length(0)
}

/// A browser navigating to a page; anything else is a program, answered in JSON and never redirected.
fn page(r: &Request<'_>) -> bool {
    if r.method != "GET" && r.method != "HEAD" {
        return false;
    }

    if r.headers.get("Upgrade").eq_ignore_ascii_case("websocket") {
        return false;
    }

    let mode = r.headers.get("Sec-Fetch-Mode");
    if !mode.is_empty() {
        return mode == "navigate";
    }

    r.headers.get("Accept").contains("text/html")
}

/// Stricter than Go: CGI-style origins (PHP, Rack, WSGI) read Pupitre_Identity as Pupitre-Identity, so no spelling of it gets through.
fn drop_identity(headers: &mut Headers) {
    headers.retain(|name| !name.replace('_', "-").eq_ignore_ascii_case(IDENTITY_HEADER));
}

fn strip(r: &mut Request<'_>) {
    r.headers.del(HEADER);

    if let Some(query) = drop_key(&r.query) {
        r.query = query;
    }

    remove_cookie(&mut r.headers);
}

/// Cut as text: reparsing would drop the site's own cookies that a strict parser deems invalid.
fn remove_cookie(headers: &mut Headers) {
    let lines = headers.values("Cookie").to_vec();
    headers.del("Cookie");

    let kept: Vec<&str> = lines
        .iter()
        .flat_map(|line| line.split(';'))
        .map(str::trim)
        .filter(|pair| !pair.is_empty() && pair.split('=').next().map(str::trim) != Some(COOKIE))
        .collect();

    if !kept.is_empty() {
        headers.set("Cookie", kept.join("; "));
    }
}

/// Every other parameter keeps its place and its exact encoding; None when the key was not there.
fn drop_key(raw: &str) -> Option<String> {
    if raw.is_empty() {
        return None;
    }

    let parts: Vec<&str> = raw.split('&').collect();
    let kept: Vec<&str> =
        parts.iter().copied().filter(|part| query_unescape(part.split('=').next().unwrap_or_default()).as_deref() != Some(QUERY)).collect();

    (kept.len() != parts.len()).then(|| kept.join("&"))
}

fn without_key(r: &Request<'_>) -> String {
    let mut path = escaped_path(&r.path);
    if path.is_empty() {
        path = "/".into();
    }

    let query = drop_key(&r.query).unwrap_or_else(|| r.query.clone());
    if query.is_empty() {
        return path;
    }

    format!("{path}?{query}")
}

/// Only a path of this very site: an open redirect would lend the owner's name to anyone's link.
pub(crate) fn safe_next(next: &str) -> String {
    if !next.starts_with('/') || next.starts_with("//") || next.starts_with("/\\") || !valid_reference(next) {
        return "/".into();
    }

    next.to_string()
}

fn set_cookie(headers: &mut Headers, secret: &str, key: &Key) {
    headers.add(
        "Set-Cookie",
        format!("{COOKIE}={}; Path=/; Max-Age={COOKIE_MAX_AGE}; HttpOnly; Secure; SameSite=Lax", cookie_value(secret, key)),
    );
}

fn redirect(location: &str) -> Response {
    let mut response = Response::new(303);
    response.headers.set("Location", location);
    response.headers.set("Referrer-Policy", "no-referrer");
    response.headers.set("Cache-Control", "no-store");

    response
}

fn refuse(r: &Request<'_>, status: u16, next: &str, problem: &str) -> Response {
    let mut response = Response::new(status);
    response.headers.set("Cache-Control", "no-store");
    response.headers.set("X-Robots-Tag", "noindex");
    response.headers.set("Referrer-Policy", "no-referrer");

    let locale = locale_of(&r.headers);

    if page(r) || r.decoded_path() == LOGIN_PATH {
        response.headers.set("Content-Type", "text/html; charset=utf-8");

        if r.method != "HEAD" {
            response.body = render(locale, next, problem, status == 429).into_bytes();
        }

        return response;
    }

    let body = if status == 429 {
        RefusalBody {
            code: "access_throttled".into(),
            message: text(locale, "gate.api.throttled", &[]),
            fix: text(locale, "gate.api.throttled.fix", &[]),
        }
    } else {
        RefusalBody {
            code: "access_required".into(),
            message: text(locale, "gate.api.required", &[]),
            fix: text(locale, "gate.api.required.fix", &[HEADER.into(), QUERY.into()]),
        }
    };

    response.headers.set("Content-Type", "application/json");
    response.body = gocompat::json::marshal(&Refusal { error: body });
    response.body.push(b'\n');

    response
}

fn host_of(host: &str) -> String {
    let name = split_host_port(host).map_or(host, |(name, _)| name);

    name.strip_suffix('.').unwrap_or(name).to_lowercase()
}

/// Behind the tunnel the edge names the caller; behind Caddy the first forwarded address does.
fn client_ip(r: &Request<'_>) -> String {
    let connecting = r.headers.get("CF-Connecting-IP");
    if !connecting.is_empty() {
        return connecting.to_string();
    }

    let forwarded = r.headers.get("X-Forwarded-For");
    if !forwarded.is_empty() {
        return forwarded.split(',').next().unwrap_or_default().trim().to_string();
    }

    split_host_port(&r.remote).map_or_else(|| r.remote.clone(), |(host, _)| host.to_string())
}

/// net.SplitHostPort: None wherever Go answers an error.
pub(crate) fn split_host_port(hostport: &str) -> Option<(&str, &str)> {
    let colon = hostport.rfind(':')?;

    let (host, from, after) = if hostport.starts_with('[') {
        let end = hostport.find(']')?;
        if end + 1 != colon {
            return None;
        }

        (&hostport[1..end], 1, end + 1)
    } else {
        let host = &hostport[..colon];
        if host.contains(':') {
            return None;
        }

        (host, 0, 0)
    };

    if hostport[from..].contains('[') || hostport[after..].contains(']') {
        return None;
    }

    Some((host, &hostport[colon + 1..]))
}

#[cfg(test)]
mod tests;
