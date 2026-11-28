use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use super::{Forwarded, Hangup, Transport, clean_query, forward};
use crate::http::{Body, Framing, Headers, Request};

/// One origin connection answering each request with the next answer, handing back every request as it arrived.
fn origin(answers: Vec<Vec<u8>>) -> (String, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let (sent, received) = channel();

    thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut writer = stream;

        for answer in answers {
            let Some(request) = read_one(&mut reader) else {
                return;
            };

            let _ = sent.send(request);
            if writer.write_all(&answer).is_err() {
                return;
            }
        }
    });

    (address, received)
}

fn read_one(reader: &mut BufReader<TcpStream>) -> Option<String> {
    let mut head = String::new();

    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }

        if line == "\r\n" {
            break;
        }

        head += &line;
    }

    let length = head.lines().find_map(|line| line.strip_prefix("Content-Length: ")).map_or(0, |length| length.parse().unwrap());
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;

    if head.contains("Transfer-Encoding: chunked") {
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).ok()?;
            body.extend_from_slice(line.as_bytes());
            if line == "\r\n" && body.ends_with(b"0\r\n\r\n") {
                break;
            }
        }
    }

    Some(head + "\r\n" + &String::from_utf8_lossy(&body))
}

fn one(answer: &[u8]) -> Vec<Vec<u8>> {
    vec![answer.to_vec()]
}

fn request(method: &str, target: &str, headers: &[(&str, &str)], body: &str, minor: u8) -> Request<'static> {
    with_body(
        method,
        target,
        headers,
        Body::new(Box::new(Cursor::new(body.as_bytes().to_vec())), Framing::Length(body.len() as u64)),
        minor,
    )
}

fn with_body(method: &str, target: &str, headers: &[(&str, &str)], body: Body<'static>, minor: u8) -> Request<'static> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));

    let mut fields = Headers::default();
    for (name, value) in headers {
        fields.add(name, *value);
    }

    Request {
        method: method.into(),
        path: path.into(),
        query: query.into(),
        force_query: false,
        host: "shop.example.dev".into(),
        headers: fields,
        remote: "192.0.2.1:1234".into(),
        minor,
        trailers: Vec::new(),
        body,
    }
}

fn through(r: &mut Request<'_>, upstream: &str, out: &mut Vec<u8>, transport: &Transport) -> Forwarded {
    forward(r, upstream, Headers::default(), out, transport, &Hangup::new(None)).unwrap()
}

fn answered(r: &mut Request<'_>, upstream: &str) -> String {
    let mut out = Vec::new();
    let forwarded = through(r, upstream, &mut out, &Transport::default());
    assert!(matches!(forwarded, Forwarded::Answered { .. }));

    String::from_utf8(out).unwrap()
}

#[test]
fn the_origin_hears_its_own_host_and_never_the_hop_headers() {
    let (upstream, heard) = origin(one(b"HTTP/1.1 204 No Content\r\n\r\n"));
    let mut r = request(
        "POST",
        "/api?a=1",
        &[
            ("Connection", "keep-alive, X-Secret-Hop"),
            ("X-Secret-Hop", "1"),
            ("Keep-Alive", "timeout=5"),
            ("X-Forwarded-For", "203.0.113.9"),
            ("Forwarded", "for=1.2.3.4"),
            ("User-Agent", "curl/8"),
            ("Te", "trailers, deflate"),
        ],
        "hello",
        1,
    );

    answered(&mut r, &upstream);
    let request = heard.recv().unwrap();

    assert!(
        request.starts_with(&format!("POST /api?a=1 HTTP/1.1\r\nHost: {upstream}\r\nUser-Agent: curl/8\r\nContent-Length: 5\r\n")),
        "{request}"
    );

    for gone in ["Connection", "X-Secret-Hop", "Keep-Alive", "Forwarded:"] {
        assert!(!request.contains(gone), "{gone} must not reach the origin:\n{request}");
    }

    for kept in ["Te: trailers\r\n", "X-Forwarded-For: 203.0.113.9\r\n", "X-Forwarded-Host: shop.example.dev\r\n"] {
        assert!(request.contains(kept), "{kept:?} must reach the origin:\n{request}");
    }

    assert!(request.ends_with("\r\n\r\nhello"), "{request}");
}

#[test]
fn a_body_without_a_length_reaches_an_old_client_whole_and_ends_the_connection() {
    let (upstream, _heard) = origin(one(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nstreamed until close"));

    let mut out = Vec::new();
    let forwarded = through(&mut request("GET", "/", &[], "", 0), &upstream, &mut out, &Transport::default());
    let text = String::from_utf8(out).unwrap();

    assert!(matches!(forwarded, Forwarded::Answered { reusable: false }));
    assert!(
        text.starts_with("HTTP/1.0 200 OK\r\n") && !text.contains("Connection") && text.ends_with("\r\n\r\nstreamed until close"),
        "an HTTP/1.0 answer ends with the connection, which Go does not say:\n{text}"
    );
}

#[test]
fn a_gzipped_answer_is_decoded_for_a_client_that_named_no_encoding() {
    let hello: &[u8] = b"\x1f\x8b\x08\x00\x00\x00\x00\x00\x02\xff\xcb\x48\xcd\xc9\xc9\x07\x00\x86\xa6\x10\x36\x05\x00\x00\x00";
    let (upstream, heard) =
        origin(vec![[b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 25\r\n\r\n".as_slice(), hello].concat()]);

    let text = answered(&mut request("GET", "/", &[], "", 1), &upstream);
    let request = heard.recv().unwrap();

    assert!(request.ends_with("Accept-Encoding: gzip\r\n\r\n"), "the transport asks for gzip last, as Go's does:\n{request}");
    assert!(!text.contains("Content-Encoding") && !text.contains("Content-Length"), "{text}");
    assert!(text.ends_with("Transfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n"), "{text}");
}

#[test]
fn a_chunked_answer_reaches_the_client_chunked_with_its_trailer() {
    let (upstream, _heard) = origin(one(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\nTrailer: x-sum\r\nContent-Length: 99\r\n\r\n4\r\ndata\r\n0\r\nX-Sum: 42\r\nX-Late: 1\r\n\r\n",
    ));

    let text = answered(&mut request("GET", "/", &[], "", 1), &upstream);

    assert!(
        text.contains("Trailer: X-Sum\r\n") && text.contains("Transfer-Encoding: chunked\r\n") && !text.contains("Content-Length"),
        "{text}"
    );
    assert!(text.ends_with("\r\n\r\n4\r\ndata\r\n0\r\nX-Late: 1\r\nX-Sum: 42\r\n\r\n"), "every trailer goes on, in key order:\n{text}");
}

/// Go 1.26's gate flushed the headers first in 100 runs out of 100 against the same origin, never sniffing.
#[test]
fn an_answer_without_a_type_goes_out_unsniffed_like_go_s_flushed_headers() {
    let (upstream, _heard) = origin(one(b"HTTP/1.1 200 OK\r\nContent-Length: 15\r\n\r\n<!DOCTYPE html>"));

    let text = answered(&mut request("GET", "/", &[], "", 1), &upstream);

    assert!(!text.contains("Content-Type"), "{text}");
}

#[test]
fn an_early_hint_carries_the_answer_so_far_then_clears_it() {
    let (upstream, _heard) =
        origin(one(b"HTTP/1.1 103 Early Hints\r\nLink: </a.css>; rel=preload\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"));

    let mut answer = Headers::default();
    answer.set("Set-Cookie", "a=1");

    let mut out = Vec::new();
    forward(&mut request("GET", "/", &[], "", 1), &upstream, answer, &mut out, &Transport::default(), &Hangup::new(None)).unwrap();
    let text = String::from_utf8(out).unwrap();

    assert!(
        text.starts_with("HTTP/1.1 103 Early Hints\r\nLink: </a.css>; rel=preload\r\nSet-Cookie: a=1\r\n\r\nHTTP/1.1 200 OK\r\n"),
        "{text}"
    );
    assert!(!text[text.find("200 OK").unwrap()..].contains("Set-Cookie"), "Go clears the headers once the 1xx is out:\n{text}");
}

#[test]
fn a_kept_connection_carries_the_next_request() {
    let (upstream, heard) =
        origin(vec![b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\na".to_vec(), b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\nb".to_vec()]);
    let transport = Transport::default();

    for want in ["a", "b"] {
        let mut out = Vec::new();
        through(&mut request("GET", "/", &[], "", 1), &upstream, &mut out, &transport);
        assert!(String::from_utf8(out).unwrap().ends_with(want));
    }

    assert_eq!(heard.try_iter().count(), 2, "both requests came on the one connection the origin accepted");
    assert_eq!(transport.idle(), 1);
}

#[test]
fn a_kept_connection_the_origin_closed_is_dialled_again() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let upstream = listener.local_addr().unwrap().to_string();

    thread::spawn(move || {
        for answer in [b"a", b"b"] {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            read_one(&mut reader);
            (&stream).write_all(&[b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\n".as_slice(), answer].concat()).unwrap();
        }
    });

    let transport = Transport::default();
    for want in ["a", "b"] {
        let mut out = Vec::new();
        through(&mut request("GET", "/", &[], "", 1), &upstream, &mut out, &transport);
        let text = String::from_utf8(out).unwrap();
        assert!(text.ends_with(want), "{text}");
        thread::sleep(Duration::from_millis(50));
    }
}

/// A body whose bytes arrive one by one, so the origin's early answer can be told from a body sent whole first.
struct Slow {
    left: usize,
}

impl Read for Slow {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.left == 0 || buf.is_empty() {
            return Ok(0);
        }

        thread::sleep(Duration::from_millis(20));
        buf[0] = b'x';
        self.left -= 1;

        Ok(1)
    }
}

impl BufRead for Slow {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        Ok(&[])
    }

    fn consume(&mut self, _: usize) {}
}

impl crate::http::Source for Slow {
    fn buffered(&self) -> &[u8] {
        &[]
    }
}

#[test]
fn an_answer_reaches_the_client_while_the_body_still_goes_out() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let upstream = listener.local_addr().unwrap().to_string();

    thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        (&stream).write_all(b"HTTP/1.1 413 Request Entity Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        thread::sleep(Duration::from_secs(1));
    });

    let body = Body::new(Box::new(Slow { left: 1000 }), Framing::Length(1000));
    let mut r = with_body("POST", "/upload", &[], body, 1);

    let started = Instant::now();
    let mut out = Vec::new();
    through(&mut r, &upstream, &mut out, &Transport::default());

    assert!(String::from_utf8(out).unwrap().starts_with("HTTP/1.1 413"));
    assert!(started.elapsed() < Duration::from_secs(5), "the answer must not wait for 20 s of body: {:?}", started.elapsed());
}

#[test]
fn a_client_that_hangs_up_cancels_the_round_trip() {
    let origin_side = TcpListener::bind("127.0.0.1:0").unwrap();
    let upstream = origin_side.local_addr().unwrap().to_string();
    let (closed, seen_closed) = channel();

    thread::spawn(move || {
        let (stream, _) = origin_side.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        read_one(&mut reader);

        let _ = closed.send(reader.read(&mut [0u8; 1]).map_or(true, |read| read == 0));
    });

    let client_side = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(client_side.local_addr().unwrap()).unwrap();
    let (served, _) = client_side.accept().unwrap();

    let hangup = Hangup::new(served.try_clone().ok());
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        drop(client);
    });

    let mut out = Vec::new();
    let result = forward(&mut request("GET", "/poll", &[], "", 1), &upstream, Headers::default(), &mut out, &Transport::default(), &hangup);

    assert!(result.is_err(), "nothing is answered to a client that is gone");
    assert_eq!(seen_closed.recv_timeout(Duration::from_secs(5)), Ok(true), "the origin must see its request cancelled");
}

#[test]
fn a_web_socket_switches_with_the_origins_answer() {
    let (upstream, heard) = origin(one(
        b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-Websocket-Accept: abc\r\n\r\nfirst frame",
    ));
    let mut r = request("GET", "/ws", &[("Connection", "Upgrade"), ("Upgrade", "websocket")], "", 1);

    let mut out = Vec::new();
    let Forwarded::Upgraded { pending, .. } = through(&mut r, &upstream, &mut out, &Transport::default()) else {
        panic!("a 101 switches the connection");
    };

    let request = heard.recv().unwrap();
    assert!(request.contains("Connection: Upgrade\r\n") && request.contains("Upgrade: websocket\r\n"), "{request}");

    let text = String::from_utf8(out).unwrap();
    assert!(
        text.starts_with(
            "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nSec-Websocket-Accept: abc\r\nUpgrade: websocket\r\n\r\n"
        ),
        "{text}"
    );
    assert_eq!(pending, b"first frame");
}

#[test]
fn an_origin_switching_to_another_protocol_is_refused() {
    let (upstream, _heard) = origin(one(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: h2c\r\nConnection: Upgrade\r\n\r\n"));

    let text = answered(&mut request("GET", "/ws", &[("Connection", "Upgrade"), ("Upgrade", "websocket")], "", 1), &upstream);

    assert!(text.starts_with("HTTP/1.1 502 Bad Gateway\r\n"), "{text}");
}

#[test]
fn a_query_go_cannot_parse_is_reencoded_without_the_bad_pairs() {
    assert_eq!(clean_query("b=2&a=1"), "b=2&a=1");
    assert_eq!(clean_query("b=2;x&a=%zz&c=d e"), "c=d+e");
    assert_eq!(clean_query("a=%4"), "");
    assert_eq!(clean_query(&"a=1&".repeat(10000)), "", "past Go's cap nothing survives");
}

#[test]
fn the_origin_hears_the_name_routed_on_never_a_forwarded_host_the_client_chose() {
    let (upstream, heard) = origin(one(b"HTTP/1.1 204 No Content\r\n\r\n"));

    answered(&mut request("GET", "/", &[("X-Forwarded-Host", "evil.test"), ("Connection", "X-Forwarded-Host")], "", 1), &upstream);
    let request = heard.recv().unwrap();

    assert!(request.contains("X-Forwarded-Host: shop.example.dev\r\n") && !request.contains("evil"), "{request}");
}

/// Each answer is one Go's transport refuses: relayed, it would hand the front proxy a framing of the origin's choosing.
#[test]
fn an_answer_framed_as_go_refuses_is_never_relayed() {
    for answer in [
        &b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Length: 7\r\n\r\nhelloXY"[..],
        b"HTTP/1.1 200 OK\r\nContent-Length: +5\r\n\r\nhello",
        b"HTTP/1.1 200 OK\r\nContent-Length: 18446744073709551615\r\n\r\nhello",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n",
        b"HTTP/1.1 204 No Content\r\nContent-Length: x\r\n\r\n",
    ] {
        let (upstream, _heard) = origin(one(answer));

        let text = answered(&mut request("GET", "/", &[("Accept-Encoding", "identity")], "", 1), &upstream);

        assert!(text.starts_with("HTTP/1.1 502 Bad Gateway\r\n"), "{}\n{text}", String::from_utf8_lossy(answer));
    }
}

#[test]
fn a_chunk_go_refuses_from_the_origin_cuts_the_answer() {
    let (upstream, _heard) = origin(one(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n+5\r\nhello\r\n0\r\n\r\n"));

    let mut out = Vec::new();
    let error =
        forward(&mut request("GET", "/", &[], "", 1), &upstream, Headers::default(), &mut out, &Transport::default(), &Hangup::new(None));

    assert!(error.is_err(), "the answer broke off once begun: {}", String::from_utf8_lossy(&out));
    assert!(!String::from_utf8_lossy(&out).contains("hello"));
}

#[test]
fn an_old_origin_answer_is_framed_by_its_length_not_its_encoding() {
    let (upstream, _heard) = origin(one(b"HTTP/1.0 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 3\r\n\r\nabc"));

    let text = answered(&mut request("GET", "/", &[("Accept-Encoding", "identity")], "", 1), &upstream);

    assert!(text.contains("Content-Length: 3\r\n") && text.ends_with("\r\n\r\nabc"), "{text}");
}

#[test]
fn a_body_whose_framing_breaks_ends_the_connection_and_says_so() {
    let (upstream, _heard) = origin(one(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n"));
    let body = Body::new(Box::new(Cursor::new(b"0x3\r\nabc\r\n0\r\n\r\n".to_vec())), Framing::Chunked);
    let mut r = with_body("POST", "/", &[], body, 1);

    let mut out = Vec::new();
    let forwarded = through(&mut r, &upstream, &mut out, &Transport::default());
    let text = String::from_utf8(out).unwrap();

    assert!(matches!(forwarded, Forwarded::Answered { reusable: false }), "{text}");
    assert!(r.body.broken() && !r.body.drain(1 << 20), "what follows the break is never read as a request");
    assert!(text.starts_with("HTTP/1.1 502 Bad Gateway\r\n") && text.contains("Connection: close\r\n"), "{text}");
}
