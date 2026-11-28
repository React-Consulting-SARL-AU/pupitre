use std::collections::BTreeMap;
use std::io::{self, BufRead, Read, Write};

mod body;
mod media;
mod multipart;
mod reply;
mod sniff;
mod url;

pub(crate) use body::{Body, Continue, Framing, Source};
pub(crate) use reply::{Exchange, Response, body_allowed, finish, frame, interim, piece};
pub(crate) use url::{encode_query, escaped_path, over_cap, parse_query, path_escape, query_unescape, unescape_path, valid_reference};

/// Go's DefaultMaxHeaderBytes, with the 4096 bytes of bufio slop its server allows on top.
const MAX_HEADER_BYTES: usize = (1 << 20) + 4096;

pub(crate) const MAX_HEADERS: usize = 1024;

/// Go's maxPostMemory for an url-encoded form.
const MAX_FORM_BYTES: u64 = 10 << 20;

/// Go's defaultCookieMaxNum: a request holding more cookies reads as holding none.
const MAX_COOKIES: usize = 3000;

/// Go's http.Header: keys in canonical form, each with every value it was sent with, written in key order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Headers(BTreeMap<String, Vec<String>>);

impl Headers {
    pub(crate) fn get(&self, name: &str) -> &str {
        self.0.get(&canonical(name)).and_then(|values| values.first()).map(String::as_str).unwrap_or_default()
    }

    pub(crate) fn values(&self, name: &str) -> &[String] {
        self.0.get(&canonical(name)).map(Vec::as_slice).unwrap_or_default()
    }

    pub(crate) fn set(&mut self, name: &str, value: impl Into<String>) {
        self.0.insert(canonical(name), vec![value.into()]);
    }

    pub(crate) fn set_all(&mut self, name: &str, values: Vec<String>) {
        self.0.insert(canonical(name), values);
    }

    pub(crate) fn add(&mut self, name: &str, value: impl Into<String>) {
        self.0.entry(canonical(name)).or_default().push(value.into());
    }

    pub(crate) fn del(&mut self, name: &str) {
        self.0.remove(&canonical(name));
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&str) -> bool) {
        self.0.retain(|name, _| keep(name));
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        self.0.contains_key(&canonical(name))
    }

    /// Whether a comma-separated header names this token, as httpguts.HeaderValuesContainsToken reads it.
    pub(crate) fn contains_token(&self, name: &str, token: &str) -> bool {
        self.values(name).iter().flat_map(|value| value.split(',')).any(|part| part.trim().eq_ignore_ascii_case(token))
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&String, &String)> {
        self.0.iter().flat_map(|(name, values)| values.iter().map(move |value| (name, value)))
    }

    fn write(&self, out: &mut Vec<u8>) {
        for (name, value) in self.iter() {
            let value = value.replace(['\r', '\n'], " ");
            out.extend_from_slice(format!("{name}: {}\r\n", value.trim()).as_bytes());
        }
    }
}

/// textproto.CanonicalMIMEHeaderKey: a name holding anything but token characters is kept as sent.
pub(crate) fn canonical(name: &str) -> String {
    if !name.bytes().all(token_byte) {
        return name.to_string();
    }

    let mut upper = true;

    name.chars()
        .map(|c| {
            let mapped = if upper { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() };
            upper = c == '-';

            mapped
        })
        .collect()
}

fn token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

pub(crate) struct Request<'a> {
    pub(crate) method: String,
    /// As sent: the escaped path, which EscapedPath gives back.
    pub(crate) path: String,
    pub(crate) query: String,
    /// A target ending on a lone "?", which Go sends on as it came.
    pub(crate) force_query: bool,
    pub(crate) host: String,
    pub(crate) headers: Headers,
    pub(crate) remote: String,
    pub(crate) minor: u8,
    /// The trailer names a chunked body announced, canonical and sorted; Go sends the names on, never the values.
    pub(crate) trailers: Vec<String>,
    pub(crate) body: Body<'a>,
}

impl Request<'_> {
    /// The decoded path, r.URL.Path.
    pub(crate) fn decoded_path(&self) -> String {
        unescape_path(&self.path).unwrap_or_default()
    }

    pub(crate) fn query_value(&self, name: &str) -> String {
        parse_query(&self.query).into_iter().find(|(key, _)| key == name).map(|(_, value)| value).unwrap_or_default()
    }

    /// Go's PostFormValue source: an url-encoded body for POST, PUT and PATCH, else a multipart one for any method.
    pub(crate) fn post_form(&mut self) -> Vec<(String, String)> {
        let content_type = self.headers.get("Content-Type").to_string();
        let kind = media::parse_media_type(&content_type).map(|media| media.kind);

        if kind.as_deref() == Some("application/x-www-form-urlencoded") {
            if !matches!(self.method.as_str(), "POST" | "PUT" | "PATCH") {
                return Vec::new();
            }

            let mut raw = Vec::new();
            if self.body.by_ref().take(MAX_FORM_BYTES + 1).read_to_end(&mut raw).is_err() || raw.len() as u64 > MAX_FORM_BYTES {
                return Vec::new();
            }

            return parse_query(&String::from_utf8_lossy(&raw));
        }

        multipart::form_values(&content_type, &mut self.body).unwrap_or_default()
    }

    /// conn.serve answers 417 to any expectation other than 100-continue, before a handler sees the request.
    pub(crate) fn expectation_failed(&self) -> bool {
        let expect = self.headers.get("Expect");

        !expect.is_empty() && !expect.split(',').any(|part| part.trim().eq_ignore_ascii_case("100-continue"))
    }

    /// r.Cookie: the first cookie of that name whose value Go would accept; past Go's cookie cap, none.
    pub(crate) fn cookie(&self, name: &str) -> Option<String> {
        let lines = self.headers.values("Cookie");
        if lines.iter().map(|line| line.matches(';').count() + 1).sum::<usize>() > MAX_COOKIES {
            return None;
        }

        for line in lines {
            for pair in line.split(';') {
                let Some((key, value)) = pair.trim().split_once('=') else {
                    continue;
                };

                if key != name {
                    continue;
                }

                let value = value.strip_prefix('"').and_then(|inner| inner.strip_suffix('"')).unwrap_or(value);
                if value.bytes().all(cookie_byte) {
                    return Some(value.to_string());
                }
            }
        }

        None
    }

    /// RequestURI: the escaped path and the query as they stand.
    pub(crate) fn uri(&self) -> String {
        let path = escaped_path(&self.path);

        if self.query.is_empty() && !self.force_query {
            return path;
        }

        format!("{path}?{}", self.query)
    }

    /// Request.Close and wantsHttp10KeepAlive, which decide how the answer ends.
    pub(crate) fn exchange(&self) -> Exchange {
        let is11 = self.minor >= 1;
        let close = self.headers.contains_token("Connection", "close");
        let keep_alive = self.headers.contains_token("Connection", "keep-alive");

        Exchange {
            is11,
            head: self.method == "HEAD",
            wants_close: if is11 { close } else { close || !keep_alive },
            wants10_keep_alive: !is11 && keep_alive,
        }
    }
}

fn cookie_byte(byte: u8) -> bool {
    (0x20..0x7f).contains(&byte) && byte != b'"' && byte != b';' && byte != b'\\'
}

/// What a client sent that cannot be served, answered as Go's server answers it before closing the connection.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// The connection broke or timed out: nothing can be answered on it.
    Broken,
    TooLarge,
    UnsupportedEncoding,
    /// A request Go reads but refuses, saying why.
    BadRequest(&'static str),
    Malformed,
}

impl From<io::Error> for Refused {
    fn from(_: io::Error) -> Refused {
        Refused::Broken
    }
}

impl Refused {
    pub(crate) fn answer(&self) -> Option<String> {
        const HEADERS: &str = "\r\nContent-Type: text/plain; charset=utf-8\r\nConnection: close\r\n\r\n";

        let public = match self {
            Refused::Broken => return None,
            Refused::TooLarge => "431 Request Header Fields Too Large".to_string(),
            Refused::UnsupportedEncoding => return Some(format!("HTTP/1.1 501 Not Implemented{HEADERS}Unsupported transfer encoding")),
            Refused::BadRequest(reason) => format!("400 Bad Request: {reason}"),
            Refused::Malformed => "400 Bad Request".to_string(),
        };

        Some(format!("HTTP/1.1 {public}{HEADERS}{public}"))
    }
}

/// None is a connection the client closed between requests.
pub(crate) fn read_request<'a>(
    mut source: Box<dyn Source + 'a>,
    proceed: Box<dyn Write + Send + 'a>,
    remote: &str,
) -> Result<Option<Request<'a>>, Refused> {
    let Some(head) = read_head(&mut source)? else {
        return Ok(None);
    };

    if head.starts_with(b"\r") || head.starts_with(b"\n") {
        return Err(Refused::Malformed);
    }

    let mut slots = vec![httparse::EMPTY_HEADER; MAX_HEADERS];
    let mut parsed = httparse::Request::new(&mut slots);

    match parsed.parse(&head) {
        Ok(httparse::Status::Complete(_)) => {}
        Err(httparse::Error::TooManyHeaders) => return Err(Refused::TooLarge),
        _ => return Err(Refused::Malformed),
    }

    let method = parsed.method.unwrap_or_default().to_string();
    let target = parsed.path.unwrap_or_default().to_string();
    let minor = parsed.version.unwrap_or(1);

    let mut headers = Headers::default();
    for header in parsed.headers.iter() {
        headers.add(header.name, trim_value(header.value));
    }

    if method == "CONNECT" || (target == "*" && method != "OPTIONS") {
        return Err(Refused::Malformed);
    }

    let target = split_target(&target).ok_or(Refused::Malformed)?;
    unescape_path(&target.path).ok_or(Refused::Malformed)?;

    let hosts = headers.values("Host");
    if hosts.len() > 1 {
        return Err(Refused::Malformed);
    }

    if minor >= 1 && hosts.is_empty() {
        return Err(Refused::BadRequest("missing required Host header"));
    }

    if hosts.first().is_some_and(|host| !host.bytes().all(host_byte)) {
        return Err(Refused::BadRequest("malformed Host header"));
    }

    let host = target.authority.unwrap_or_else(|| headers.get("Host").to_string());
    headers.del("Host");

    let framing = request_framing(&mut headers, minor)?;
    let trailers = if framing == Framing::Chunked { declared_trailers(&mut headers)? } else { Vec::new() };

    let expects = minor >= 1 && headers.contains_token("Expect", "100-continue");
    let mut body = Body::new(source, framing);
    if expects && !body.done() {
        body = body.expecting(proceed);
    }

    Ok(Some(Request {
        method,
        path: target.path,
        query: target.query,
        force_query: target.force_query,
        host,
        headers,
        remote: remote.to_string(),
        minor,
        trailers,
        body,
    }))
}

/// fixTrailer: a chunked body's announced trailer names leave the headers; three of them refuse the request.
fn declared_trailers(headers: &mut Headers) -> Result<Vec<String>, Refused> {
    let mut names: Vec<String> = headers
        .values("Trailer")
        .iter()
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(canonical)
        .collect();
    headers.del("Trailer");

    if names.iter().any(|name| matches!(name.as_str(), "Transfer-Encoding" | "Trailer" | "Content-Length")) {
        return Err(Refused::Malformed);
    }

    names.sort();
    names.dedup();

    Ok(names)
}

/// httpguts.ValidHostHeader.
fn host_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!$%&()*+,-.:;=[']_~".contains(&byte)
}

struct Target {
    authority: Option<String>,
    path: String,
    query: String,
    force_query: bool,
}

/// The origin-form a client sends, or the absolute-form whose authority then names the host.
fn split_target(target: &str) -> Option<Target> {
    let (authority, rest) = match target.split_once("://") {
        Some((scheme, rest)) if !target.starts_with('/') && valid_scheme(scheme) => {
            let at = rest.find('/').unwrap_or(rest.len());
            let at = rest[..at].find('?').unwrap_or(at);

            let authority = &rest[..at];
            if !valid_authority(authority) {
                return None;
            }

            (Some(authority.to_string()), &rest[at..])
        }
        _ if target == "*" || target.starts_with('/') => (None, target),
        _ => return None,
    };

    let force_query = rest.ends_with('?') && rest.matches('?').count() == 1;
    let (path, query) = if force_query { (&rest[..rest.len() - 1], "") } else { rest.split_once('?').unwrap_or((rest, "")) };

    Some(Target { authority, path: path.to_string(), query: query.to_string(), force_query })
}

/// getScheme: a letter, then letters, digits, "+", "-" or ".".
fn valid_scheme(scheme: &str) -> bool {
    let mut bytes = scheme.bytes();

    bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic()) && bytes.all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte))
}

/// An authority the gate routes by and sends on as X-Forwarded-Host: Host-header bytes, no user information, a decimal port.
fn valid_authority(authority: &str) -> bool {
    if !authority.bytes().all(host_byte) {
        return false;
    }

    let port = match authority.rfind([':', ']']) {
        Some(at) if authority.as_bytes()[at] == b':' => &authority[at + 1..],
        _ => "",
    };

    port.bytes().all(|byte| byte.is_ascii_digit())
}

/// Chunked wins over a Content-Length, which Go checks all the same and then drops.
fn request_framing(headers: &mut Headers, minor: u8) -> Result<Framing, Refused> {
    let chunked = chunked(headers, minor)?;
    headers.del("Transfer-Encoding");

    let length = content_length(headers)?;
    if chunked {
        headers.del("Content-Length");
        return Ok(Framing::Chunked);
    }

    Ok(Framing::Length(length.unwrap_or(0)))
}

/// parseTransferEncoding: ignored from HTTP/1.0, else a single header saying exactly chunked.
pub(crate) fn chunked(headers: &Headers, minor: u8) -> Result<bool, Refused> {
    let encodings = headers.values("Transfer-Encoding");
    if minor == 0 || encodings.is_empty() {
        return Ok(false);
    }

    if encodings.len() != 1 || !encodings[0].eq_ignore_ascii_case("chunked") {
        return Err(Refused::UnsupportedEncoding);
    }

    Ok(true)
}

/// fixLength: repeated lengths must agree and are kept once; a length is decimal digits that fit in 63 bits.
pub(crate) fn content_length(headers: &mut Headers) -> Result<Option<u64>, Refused> {
    let lengths = headers.values("Content-Length");
    let Some(first) = lengths.first().cloned() else {
        return Ok(None);
    };

    if lengths.iter().any(|length| *length != first) || first.is_empty() || !first.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(Refused::Malformed);
    }

    let length = first.parse::<u64>().ok().filter(|&length| i64::try_from(length).is_ok()).ok_or(Refused::Malformed)?;
    headers.set("Content-Length", first);

    Ok(Some(length))
}

/// The status line and headers, up to the blank line; None if the peer closed before sending a byte.
pub(crate) fn read_head(source: &mut dyn BufRead) -> Result<Option<Vec<u8>>, Refused> {
    let mut head = Vec::new();

    loop {
        let before = head.len();
        let read = source.take((MAX_HEADER_BYTES + 1 - before) as u64).read_until(b'\n', &mut head)?;

        if read == 0 {
            if head.is_empty() {
                return Ok(None);
            }

            return Err(Refused::Broken);
        }

        if head.len() > MAX_HEADER_BYTES {
            return Err(Refused::TooLarge);
        }

        let line = &head[before..];
        if line == b"\r\n" || line == b"\n" {
            return Ok(Some(head));
        }
    }
}

/// textproto.TrimString: only spaces and tabs, so a byte Go keeps in a value is never trimmed away.
pub(crate) fn trim_value(value: &[u8]) -> String {
    let start = value.iter().position(|&byte| byte != b' ' && byte != b'\t').unwrap_or(value.len());
    let end = value.iter().rposition(|&byte| byte != b' ' && byte != b'\t').map_or(start, |at| at + 1);

    String::from_utf8_lossy(&value[start..end]).into_owned()
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod fuzz;

#[cfg(test)]
mod tests;
