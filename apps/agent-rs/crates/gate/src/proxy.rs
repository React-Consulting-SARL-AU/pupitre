use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use flate2::read::MultiGzDecoder;

use crate::handler::UNREACHABLE;
use crate::http::{
    Body, Continue, Exchange, Framing, Headers, MAX_HEADERS, Request, Response, body_allowed, canonical, chunked, content_length,
    encode_query, finish, frame, interim, over_cap, parse_query, piece, read_head, trim_value,
};

mod hangup;
mod pool;

pub(crate) use hangup::Hangup;
pub(crate) use pool::{Origin, Transport};

/// DefaultTransport's dial timeout.
const DIAL_TIMEOUT: Duration = Duration::from_secs(30);

/// DefaultTransport's ExpectContinueTimeout: how long a body waits for the origin's 100 Continue.
const EXPECT_CONTINUE: Duration = Duration::from_secs(1);

/// maxWriteWaitBeforeConnReuse: a body still going out once the answer is in leaves the connection unusable.
const WRITE_WAIT: Duration = Duration::from_millis(50);

const COPY_BUFFER: usize = 32 * 1024;

/// The body sender's copy buffer lives on the heap.
const SENDER_STACK: usize = 256 << 10;

const HOP_HEADERS: [&str; 9] = [
    "Connection",
    "Proxy-Connection",
    "Keep-Alive",
    "Proxy-Authenticate",
    "Proxy-Authorization",
    "Te",
    "Trailer",
    "Transfer-Encoding",
    "Upgrade",
];

/// How the client connection stands once the answer is written.
pub(crate) enum Forwarded {
    /// Another request may follow unless the answer had to end with the connection.
    Answered { reusable: bool },
    /// Both sides switched protocols: the bytes flow as they are, starting with what the origin already sent.
    Upgraded { origin: TcpStream, pending: Vec<u8> },
}

/// Where a copy broke: reading its source or writing its destination.
enum Broken {
    Reading(io::Error),
    Writing(io::Error),
}

struct OriginResponse {
    status: u16,
    minor: u8,
    headers: Headers,
    /// resp.Close: an HTTP/1.0 answer without keep-alive, or one that says Connection: close.
    closes: bool,
}

/// Why no answer came: only a connection that failed before its first byte may be asked again.
enum NoAnswer {
    BeforeFirstByte,
    Later,
}

enum Trip {
    /// No answer, the connection having failed before its first byte.
    Retry,
    /// No answer at all: 502.
    Failed,
    /// The answer broke off once begun: nothing more can be said on the client connection.
    Aborted(io::Error),
    Upgraded {
        pending: Vec<u8>,
    },
    Answered {
        client_reusable: bool,
        origin_reusable: bool,
    },
}

/// What one attempt needs besides the connection.
struct Attempt<'a, 'r> {
    method: &'a str,
    expects: bool,
    gzip: bool,
    upgrade: &'a str,
    exchange: Exchange,
    proceed: Option<&'a Continue<'r>>,
    hangup: &'a Hangup,
}

/// httputil.ReverseProxy in Rewrite mode with FlushInterval -1 over DefaultTransport: both bodies stream as they come.
pub(crate) fn forward(
    r: &mut Request<'_>,
    upstream: &str,
    mut answer: Headers,
    out: &mut dyn Write,
    transport: &Transport,
    hangup: &Hangup,
) -> io::Result<Forwarded> {
    let exchange = r.exchange();
    let proceed = r.body.proceed();

    let Some((headers, upgrade)) = outgoing(r) else {
        return unreachable(settled(exchange, &r.body), answer, out, proceed.as_ref());
    };

    let gzip = asks_gzip(r, &headers);
    let has_body = r.body.framing() != Framing::Length(0);
    let replayable = !has_body && (matches!(r.method.as_str(), "GET" | "HEAD" | "OPTIONS" | "TRACE") || idempotent(&headers));
    let head = request_head(r, upstream, &headers, gzip);
    let method = r.method.clone();

    let attempt = Attempt {
        method: &method,
        expects: has_body && exchange.is11 && has_token(headers.get("Expect"), "100-continue"),
        gzip,
        upgrade: &upgrade,
        exchange,
        proceed: proceed.as_ref(),
        hangup,
    };

    if !has_body {
        hangup.start();
    }

    loop {
        let (mut origin, reused) = match transport.take(upstream) {
            Some(origin) => (origin, true),
            None => match dial(upstream) {
                Ok(origin) => (origin, false),
                Err(_) if hangup.gone() => return Err(io::ErrorKind::ConnectionAborted.into()),
                Err(_) => return unreachable(settled(exchange, &r.body), answer, out, proceed.as_ref()),
            },
        };

        if !hangup.attach(&origin.stream) {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }

        if (&origin.stream).write_all(head.as_bytes()).is_err() {
            hangup.detach();

            if reused && !has_body {
                continue;
            }

            return unreachable(settled(exchange, &r.body), answer, out, proceed.as_ref());
        }

        let trip = round_trip(&mut origin, &mut r.body, &attempt, &mut answer, out);
        hangup.detach();

        match trip {
            Trip::Retry if reused && replayable && !hangup.gone() => {}
            Trip::Retry | Trip::Failed if hangup.gone() => return Err(io::ErrorKind::ConnectionAborted.into()),
            Trip::Retry | Trip::Failed => return unreachable(settled(exchange, &r.body), answer, out, proceed.as_ref()),
            Trip::Aborted(error) => return Err(error),
            Trip::Upgraded { pending } => return Ok(Forwarded::Upgraded { origin: origin.stream, pending }),
            Trip::Answered { client_reusable, origin_reusable } => {
                if origin_reusable && !hangup.gone() {
                    transport.put(upstream, origin);
                }

                return Ok(Forwarded::Answered { reusable: client_reusable });
            }
        }
    }
}

/// The exchange as it stands when the answer goes out: a 100-continue body left unread, or one whose framing broke, closes the connection after it.
pub(crate) fn settled(exchange: Exchange, body: &Body<'_>) -> Exchange {
    Exchange { wants_close: exchange.wants_close || body.expected_unread() || body.broken(), ..exchange }
}

/// One attempt on one origin connection: the body goes out on its own thread while the answer comes back.
fn round_trip(origin: &mut Origin, body: &mut Body<'_>, attempt: &Attempt<'_, '_>, answer: &mut Headers, out: &mut dyn Write) -> Trip {
    let Ok(writer) = origin.stream.try_clone() else {
        return Trip::Failed;
    };

    let Origin { stream, reader } = origin;
    let stream: &TcpStream = stream;
    let has_body = body.framing() != Framing::Length(0);
    let sent = AtomicBool::new(!has_body);
    let (go, wait) = mpsc::channel::<bool>();

    thread::scope(|scope| {
        let sender = if has_body {
            let wait = attempt.expects.then_some(wait);
            let (sent, hangup) = (&sent, attempt.hangup);

            let spawned = thread::Builder::new().stack_size(SENDER_STACK).spawn_scoped(scope, move || {
                let result = send_body(writer, body, wait, hangup);
                if result.is_err() {
                    let _ = stream.shutdown(Shutdown::Both);
                }

                sent.store(result.is_ok() && body.done(), Ordering::SeqCst);

                result.is_ok()
            });

            let Ok(sender) = spawned else {
                let _ = stream.shutdown(Shutdown::Both);
                return Trip::Failed;
            };

            Some(sender)
        } else {
            None
        };

        let mut pending_go = attempt.expects.then_some(go);
        let trip = match receive(reader, attempt, answer, &mut pending_go, out) {
            Err(NoAnswer::BeforeFirstByte) => Trip::Retry,
            Err(NoAnswer::Later) => Trip::Failed,
            Ok(response) => {
                if let Some(go) = pending_go.take() {
                    let _ = go.send(!response.closes);
                }

                let unread = attempt.expects && !sent.load(Ordering::SeqCst);
                respond(reader, response, attempt, unread, answer, out)
            }
        };
        drop(pending_go);

        let Some(sender) = sender else {
            return trip;
        };

        let mut client_reusable = true;
        if !sender.is_finished() {
            thread::sleep(WRITE_WAIT);
        }

        if !sender.is_finished() {
            let _ = stream.shutdown(Shutdown::Both);
            thread::sleep(WRITE_WAIT);

            if !sender.is_finished() {
                attempt.hangup.stop_reading();
                client_reusable = false;
            }
        }

        let finished = sender.join().unwrap_or(false);

        match trip {
            Trip::Answered { client_reusable: reusable, origin_reusable } => Trip::Answered {
                client_reusable: reusable && client_reusable && finished,
                origin_reusable: origin_reusable && finished && sent.load(Ordering::SeqCst),
            },
            other => other,
        }
    })
}

/// writeLoop: with Expect: 100-continue the body waits for the origin's word, or a second, before it goes.
fn send_body(mut writer: TcpStream, body: &mut Body<'_>, wait: Option<Receiver<bool>>, hangup: &Hangup) -> Result<(), Broken> {
    if let Some(wait) = wait {
        match wait.recv_timeout(EXPECT_CONTINUE) {
            Ok(true) | Err(RecvTimeoutError::Timeout) => {}
            Ok(false) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }

    let chunked = matches!(body.framing(), Framing::Chunked | Framing::Close);
    copy(body, &mut writer, chunked)?;
    finish(&mut writer, chunked, &Headers::default()).map_err(Broken::Writing)?;

    hangup.start();

    Ok(())
}

/// The answer as the client gets it, every trailer it ends on included.
fn respond(
    reader: &mut BufReader<TcpStream>,
    response: OriginResponse,
    attempt: &Attempt<'_, '_>,
    unread: bool,
    answer: &mut Headers,
    out: &mut dyn Write,
) -> Trip {
    disable_continue(attempt.proceed);
    let exchange = Exchange { wants_close: attempt.exchange.wants_close || unread, ..attempt.exchange };

    if response.status == 101 {
        let switched = upgrade_type(&response.headers);
        if !printable(&switched) || !switched.eq_ignore_ascii_case(attempt.upgrade) {
            return Trip::Failed;
        }

        merge(answer, &response.headers);
        if let Err(error) = out.write_all(&interim(true, 101, answer)).and_then(|()| out.flush()) {
            return Trip::Aborted(error);
        }

        return Trip::Upgraded { pending: reader.buffer().to_vec() };
    }

    let mut headers = response.headers;
    let Some(framing) = origin_framing(attempt.method, response.status, response.minor, &mut headers) else {
        return Trip::Failed;
    };

    let Some(declared) = (if framing == Framing::Chunked { trailer_names(&headers) } else { Some(Vec::new()) }) else {
        return Trip::Failed;
    };

    remove_hop_by_hop(&mut headers);

    let decode = attempt.gzip && framing != Framing::Length(0) && headers.get("Content-Encoding").eq_ignore_ascii_case("gzip");
    if decode {
        headers.del("Content-Encoding");
        headers.del("Content-Length");
    }

    merge(answer, &headers);
    if !declared.is_empty() {
        answer.add("Trailer", declared.join(", "));
    }

    let mut body = Body::new(Box::new(reader), framing);

    let relayed = {
        let mut decoder;
        let source: &mut dyn Read = if decode {
            decoder = MultiGzDecoder::new(&mut body);
            &mut decoder
        } else {
            &mut body
        };

        relay(response.status, answer, source, exchange, out)
    };

    let relayed = match relayed {
        Ok(relayed) => relayed,
        Err(error) => return Trip::Aborted(error),
    };

    if let Err(error) = finish(out, relayed.chunking, body.trailers()) {
        return Trip::Aborted(error);
    }

    Trip::Answered {
        client_reusable: !relayed.close,
        origin_reusable: body.done() && !response.closes && matches!(framing, Framing::Length(_) | Framing::Chunked),
    }
}

struct Relayed {
    chunking: bool,
    close: bool,
}

/// FlushInterval -1 flushes the headers before any body read, so Go gives no length and sniffs nothing; each read goes out at once.
fn relay(status: u16, answer: &Headers, body: &mut dyn Read, exchange: Exchange, out: &mut dyn Write) -> io::Result<Relayed> {
    let framed = frame(exchange, status, answer, None, &[]);
    out.write_all(&framed.bytes)?;
    out.flush()?;

    copy(body, out, framed.chunking).map_err(|(Broken::Reading(error) | Broken::Writing(error))| error)?;

    Ok(Relayed { chunking: framed.chunking, close: framed.close })
}

/// How the origin's answer ends, None where Go's transport refuses it; a chunked one drops the Content-Length it may also carry.
fn origin_framing(method: &str, status: u16, minor: u8, headers: &mut Headers) -> Option<Framing> {
    let chunked = chunked(headers, minor).ok()?;
    let length = content_length(headers).ok()?;

    if method == "HEAD" || !body_allowed(status) {
        return Some(Framing::Length(0));
    }

    if chunked {
        headers.del("Content-Length");
        return Some(Framing::Chunked);
    }

    Some(length.map_or(Framing::Close, Framing::Length))
}

/// fixTrailer on the origin's answer: None for a name Go refuses, which fails the round trip.
fn trailer_names(headers: &Headers) -> Option<Vec<String>> {
    let mut names: Vec<String> = headers
        .values("Trailer")
        .iter()
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(canonical)
        .collect();

    if names.iter().any(|name| matches!(name.as_str(), "Transfer-Encoding" | "Trailer" | "Content-Length")) {
        return None;
    }

    names.sort();
    names.dedup();

    Some(names)
}

/// DefaultTransport asks for gzip and decodes it itself when the client named no encoding.
fn asks_gzip(r: &Request<'_>, headers: &Headers) -> bool {
    headers.get("Accept-Encoding").is_empty() && headers.get("Range").is_empty() && r.method != "HEAD"
}

fn idempotent(headers: &Headers) -> bool {
    headers.has("Idempotency-Key") || headers.has("X-Idempotency-Key")
}

/// The request as the origin receives it, and the protocol it asks to switch to; None where Go refuses to send it.
fn outgoing(r: &mut Request<'_>) -> Option<(Headers, String)> {
    let mut headers = r.headers.clone();
    headers.del("Content-Length");

    let upgrade = upgrade_type(&headers);
    if !printable(&upgrade) || r.method == "CONNECT" {
        return None;
    }

    remove_hop_by_hop(&mut headers);

    if r.headers.contains_token("Te", "trailers") {
        headers.set("Te", "trailers");
    }

    if !upgrade.is_empty() {
        headers.set("Connection", "Upgrade");
        headers.set("Upgrade", upgrade.clone());
    }

    for name in ["Forwarded", "X-Forwarded-For", "X-Forwarded-Host", "X-Forwarded-Proto"] {
        headers.del(name);
    }

    r.query = clean_query(&r.query);
    rewrite(r, &mut headers);

    Some((headers, upgrade))
}

/// The site sees its own origin as Host and, stricter than Go, always the name the gate routed on as X-Forwarded-Host: the tunnel passes a client's own unchecked.
fn rewrite(r: &Request<'_>, headers: &mut Headers) {
    for name in ["X-Forwarded-For", "X-Forwarded-Proto"] {
        let values = r.headers.values(name);
        if !values.is_empty() {
            headers.set_all(name, values.to_vec());
        }
    }

    headers.set("X-Forwarded-Host", r.host.clone());
}

/// Go drops a query parameter it cannot parse before the request leaves, re-encoding the rest.
fn clean_query(query: &str) -> String {
    if over_cap(query) {
        return encode_query(parse_query(query));
    }

    let bytes = query.as_bytes();
    let mut at = 0;

    while at < bytes.len() {
        match bytes[at] {
            b';' => return encode_query(parse_query(query)),
            b'%' => {
                if at + 2 >= bytes.len() || !bytes[at + 1].is_ascii_hexdigit() || !bytes[at + 2].is_ascii_hexdigit() {
                    return encode_query(parse_query(query));
                }

                at += 3;
            }
            _ => at += 1,
        }
    }

    query.to_string()
}

fn dial(upstream: &str) -> io::Result<Origin> {
    let mut last = io::Error::new(io::ErrorKind::NotFound, "no address");

    for address in upstream.to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, DIAL_TIMEOUT) {
            Ok(stream) => return Origin::new(stream),
            Err(error) => last = error,
        }
    }

    Err(last)
}

/// Host and User-Agent, the body's framing and announced trailers, every other header in key order, the transport's own last.
fn request_head(r: &Request<'_>, upstream: &str, headers: &Headers, gzip: bool) -> String {
    let mut wire = format!("{} {} HTTP/1.1\r\nHost: {upstream}\r\n", r.method, r.uri());

    let agent = headers.get("User-Agent");
    if !agent.is_empty() {
        wire += &format!("User-Agent: {agent}\r\n");
    }

    match r.body.framing() {
        Framing::Length(0) if matches!(r.method.as_str(), "POST" | "PUT" | "PATCH") => wire += "Content-Length: 0\r\n",
        Framing::Length(0) => {}
        Framing::Length(length) => wire += &format!("Content-Length: {length}\r\n"),
        Framing::Chunked | Framing::Close => wire += "Transfer-Encoding: chunked\r\n",
    }

    if !r.trailers.is_empty() {
        wire += &format!("Trailer: {}\r\n", r.trailers.join(","));
    }

    for (name, value) in headers.iter() {
        if name != "User-Agent" && name != "Trailer" {
            wire += &format!("{name}: {}\r\n", value.replace(['\r', '\n'], " ").trim());
        }
    }

    if gzip {
        wire += "Accept-Encoding: gzip\r\n";
    }

    wire + "\r\n"
}

/// The origin's final answer; a 100 also releases a body that waits for it.
fn receive(
    reader: &mut BufReader<TcpStream>,
    attempt: &Attempt<'_, '_>,
    answer: &mut Headers,
    pending_go: &mut Option<Sender<bool>>,
    out: &mut dyn Write,
) -> Result<OriginResponse, NoAnswer> {
    if reader.fill_buf().map_or(true, <[u8]>::is_empty) {
        return Err(NoAnswer::BeforeFirstByte);
    }

    loop {
        let bytes = read_head(reader).ok().flatten().ok_or(NoAnswer::Later)?;

        let mut slots = vec![httparse::EMPTY_HEADER; MAX_HEADERS];
        let mut parsed = httparse::Response::new(&mut slots);
        if !matches!(parsed.parse(&bytes), Ok(httparse::Status::Complete(_))) {
            return Err(NoAnswer::Later);
        }

        let status = parsed.code.unwrap_or_default();
        let minor = parsed.version.unwrap_or(1);
        let mut headers = Headers::default();
        for header in parsed.headers.iter() {
            headers.add(header.name, trim_value(header.value));
        }

        if !(100..200).contains(&status) || status == 101 {
            let closes = if minor == 0 {
                !headers.contains_token("Connection", "keep-alive")
            } else {
                headers.contains_token("Connection", "close")
            };

            return Ok(OriginResponse { status, minor, headers, closes });
        }

        if status == 100
            && let Some(go) = pending_go.take()
        {
            let _ = go.send(true);
        }

        relay_interim(attempt, status, answer, &headers, out).map_err(|_| NoAnswer::Later)?;
    }
}

/// Got1xxResponse: the 1xx carries the answer's headers so far, which are then cleared; a 100 takes back the one owed.
fn relay_interim(attempt: &Attempt<'_, '_>, status: u16, answer: &mut Headers, headers: &Headers, out: &mut dyn Write) -> io::Result<()> {
    merge(answer, headers);
    answer.del("Content-Length");
    answer.del("Transfer-Encoding");

    let mut owed = attempt.proceed.map(|proceed| proceed.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
    if status == 100
        && let Some(owed) = owed.as_mut()
    {
        owed.take();
    }

    out.write_all(&interim(attempt.exchange.is11, status, answer))?;
    out.flush()?;
    drop(owed);

    *answer = Headers::default();

    Ok(())
}

/// A final answer takes back the 100 Continue the client was owed: Go never sends one after it.
fn disable_continue(proceed: Option<&Continue<'_>>) {
    if let Some(proceed) = proceed {
        proceed.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
    }
}

fn copy(from: &mut dyn Read, to: &mut dyn Write, chunked: bool) -> Result<(), Broken> {
    let mut buffer = vec![0u8; COPY_BUFFER];

    loop {
        let read = from.read(&mut buffer).map_err(Broken::Reading)?;
        if read == 0 {
            return Ok(());
        }

        piece(to, &buffer[..read], chunked).map_err(Broken::Writing)?;
    }
}

fn unreachable(exchange: Exchange, answer: Headers, out: &mut dyn Write, proceed: Option<&Continue<'_>>) -> io::Result<Forwarded> {
    disable_continue(proceed);

    let mut response = Response::error(502, UNREACHABLE);
    merge(&mut response.headers, &answer);

    let close = response.write(out, exchange)?;

    Ok(Forwarded::Answered { reusable: !close })
}

fn merge(into: &mut Headers, from: &Headers) {
    for (name, value) in from.iter() {
        into.add(name, value.clone());
    }
}

fn upgrade_type(headers: &Headers) -> String {
    if !headers.contains_token("Connection", "Upgrade") {
        return String::new();
    }

    headers.get("Upgrade").to_string()
}

fn has_token(value: &str, token: &str) -> bool {
    value.split(',').any(|part| part.trim().eq_ignore_ascii_case(token))
}

fn printable(text: &str) -> bool {
    text.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
}

fn remove_hop_by_hop(headers: &mut Headers) {
    let named: Vec<String> = headers
        .values("Connection")
        .iter()
        .flat_map(|value| value.split(','))
        .map(|name| name.trim_matches([' ', '\t', '\n', '\r']).to_string())
        .filter(|name| !name.is_empty())
        .collect();

    for name in named.iter().map(String::as_str).chain(HOP_HEADERS) {
        headers.del(name);
    }
}

#[cfg(test)]
mod tests;
