use std::io::{Cursor, Read};
use std::sync::{Arc, Mutex};

use super::{Body, Exchange, Framing, Headers, Refused, Request, Response, canonical, frame, read_request};

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Shared {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);

        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

const HTTP11: Exchange = Exchange { is11: true, head: false, wants_close: false, wants10_keep_alive: false };

fn parse(wire: &str) -> Result<Option<Request<'static>>, Refused> {
    read_request(Box::new(Cursor::new(wire.as_bytes().to_vec())), Box::new(Shared::default()), "192.0.2.1:1234")
}

/// The headers of an answer with its Date cut out, which changes every second.
fn undated(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).lines().filter(|line| !line.starts_with("Date: ")).collect::<Vec<_>>().join("\n")
}

#[test]
fn a_request_reads_its_target_host_and_headers() {
    let r = parse("GET /a%2Fb?x=1 HTTP/1.1\r\nhost: Shop.Example.Dev\r\nx-forwarded-for: 1.2.3.4\r\nCookie: a=1\r\nCookie: b=2\r\n\r\n")
        .unwrap()
        .unwrap();

    assert_eq!((r.method.as_str(), r.path.as_str(), r.query.as_str(), r.host.as_str()), ("GET", "/a%2Fb", "x=1", "Shop.Example.Dev"));
    assert_eq!(r.decoded_path(), "/a/b");
    assert_eq!(r.headers.get("X-Forwarded-For"), "1.2.3.4");
    assert_eq!(r.headers.values("Cookie"), ["a=1", "b=2"]);
    assert!(!r.headers.has("Host"), "Go moves Host out of the headers");
    assert_eq!(r.exchange(), HTTP11);
}

#[test]
fn an_absolute_target_names_the_host_and_a_lone_question_mark_stays() {
    let r = parse("GET http://shop.example.dev/x? HTTP/1.1\r\nHost: other\r\n\r\n").unwrap().unwrap();

    assert_eq!(r.host, "shop.example.dev");
    assert_eq!(r.uri(), "/x?");
}

#[test]
fn what_go_refuses_to_read_is_refused_as_go_says_it() {
    for (wire, refused) in [
        ("GET /a%zz HTTP/1.1\r\nHost: x\r\n\r\n", Refused::Malformed),
        ("GET /a HTTP/1.1\r\n\r\n", Refused::BadRequest("missing required Host header")),
        ("GET /a HTTP/1.1\r\nHost: x y\r\n\r\n", Refused::BadRequest("malformed Host header")),
        ("GET /a HTTP/1.1\r\nHost: x\r\nHost: y\r\n\r\n", Refused::Malformed),
        ("GET /a HTTP/1.1\r\nHost: x\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n", Refused::Malformed),
        ("GET /a HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: gzip\r\n\r\n", Refused::UnsupportedEncoding),
    ] {
        assert_eq!(parse(wire).err(), Some(refused), "{wire:?}");
    }

    assert!(matches!(parse(""), Ok(None)), "a closed connection is no request");
    assert_eq!(
        Refused::BadRequest("missing required Host header").answer().unwrap(),
        "HTTP/1.1 400 Bad Request: missing required Host header\r\nContent-Type: text/plain; charset=utf-8\r\nConnection: close\r\n\r\n400 Bad Request: missing required Host header"
    );
}

#[test]
fn a_chunked_body_reads_whole_and_ends_on_its_trailer() {
    let mut r = parse(
        "POST /a HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n5;ext=1\r\nhello\r\n6\r\n world\r\n0\r\nTrailer: x\r\n\r\nNEXT",
    )
    .unwrap()
    .unwrap();

    assert_eq!(r.body.framing(), Framing::Chunked);

    let mut first = [0u8; 64];
    let read = r.body.read(&mut first).unwrap();
    assert_eq!(&first[..read], b"hello world", "chunks already at hand fill one read, as Go's chunkedReader does");
    assert!(r.body.drain(10), "the body ended at its last chunk");
}

#[test]
fn a_client_that_expects_continue_hears_it_before_its_body_is_read() {
    let said = Shared::default();
    let wire = "POST /a HTTP/1.1\r\nHost: x\r\nExpect: 100-continue\r\nContent-Length: 2\r\n\r\nok";
    let mut r = read_request(Box::new(Cursor::new(wire.as_bytes().to_vec())), Box::new(said.clone()), "").unwrap().unwrap();

    assert!(said.0.lock().unwrap().is_empty(), "nothing is owed before the body is asked for");

    let mut body = String::new();
    r.body.read_to_string(&mut body).unwrap();

    assert_eq!(body, "ok");
    assert_eq!(String::from_utf8_lossy(&said.0.lock().unwrap()), "HTTP/1.1 100 Continue\r\n\r\n");
}

#[test]
fn a_form_reads_only_when_url_encoded() {
    let mut posted = parse(
        "POST /l HTTP/1.1\r\nHost: x\r\nContent-Type: application/x-www-form-urlencoded; charset=utf-8\r\nContent-Length: 13\r\n\r\nkey=a+b&next=",
    )
    .unwrap()
    .unwrap();
    assert_eq!(posted.post_form(), vec![("key".into(), "a b".into()), ("next".into(), String::new())]);

    let mut json = parse("POST /l HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}").unwrap().unwrap();
    assert!(json.post_form().is_empty());
}

#[test]
fn a_cookie_is_found_by_name_and_value_go_accepts() {
    let r = parse("GET / HTTP/1.1\r\nHost: x\r\nCookie: a=1; __Host-pupitre=\"id.sig\"; b=2\r\n\r\n").unwrap().unwrap();

    assert_eq!(r.cookie("__Host-pupitre").as_deref(), Some("id.sig"));
    assert_eq!(r.cookie("missing"), None);
}

#[test]
fn a_header_name_is_canonical_unless_it_is_no_token() {
    assert_eq!(canonical("x-forwarded-for"), "X-Forwarded-For");
    assert_eq!(canonical("cf-connecting-ip"), "Cf-Connecting-Ip");
    assert_eq!(canonical("bad header"), "bad header");

    let mut headers = Headers::default();
    headers.add("connection", "keep-alive, Upgrade");
    assert!(headers.contains_token("Connection", "upgrade"));
}

#[test]
fn a_response_puts_the_headers_set_first_then_what_go_adds() {
    let mut out = Vec::new();
    let close = Response::error(404, "unknown host").write(&mut out, Exchange { wants_close: true, ..HTTP11 }).unwrap();

    assert!(close);
    assert_eq!(
        undated(&out),
        "HTTP/1.1 404 Not Found\nContent-Type: text/plain; charset=utf-8\nX-Content-Type-Options: nosniff\nContent-Length: 13\nConnection: close\n\nunknown host"
    );

    let mut head = Vec::new();
    Response::new(303).write(&mut head, Exchange { head: true, ..HTTP11 }).unwrap();
    assert!(!String::from_utf8(head).unwrap().contains("Content-Length"), "Go sends no length for an empty answer to HEAD");
}

#[test]
fn a_page_longer_than_go_buffers_goes_out_chunked() {
    let mut response = Response::new(401);
    response.headers.set("Content-Type", "text/html; charset=utf-8");
    response.body = vec![b'x'; 2091];

    let mut out = Vec::new();
    response.write(&mut out, HTTP11).unwrap();
    let text = undated(&out);

    assert!(
        text.starts_with("HTTP/1.1 401 Unauthorized\nContent-Type: text/html; charset=utf-8\nTransfer-Encoding: chunked\n\n800\n"),
        "{text}"
    );
    assert!(text.ends_with("\n2b\nxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\n0\n"), "{text}");
}

#[test]
fn an_old_client_gets_its_own_version_and_a_closed_connection() {
    let old = Exchange { is11: false, head: false, wants_close: true, wants10_keep_alive: false };
    let framed = frame(old, 200, &Headers::default(), None, &[]);

    assert!(framed.close && !framed.chunking);
    assert_eq!(undated(&framed.bytes), "HTTP/1.0 200 OK\n");

    let alive = Exchange { is11: false, head: false, wants_close: false, wants10_keep_alive: true };
    let framed = frame(alive, 200, &Headers::default(), Some(4), &[]);

    assert!(!framed.close);
    assert_eq!(undated(&framed.bytes), "HTTP/1.0 200 OK\nContent-Length: 4\nConnection: keep-alive\n");
}

#[test]
fn an_answer_without_a_type_is_sniffed_from_its_first_write_and_one_with_an_encoding_is_not() {
    let framed = frame(HTTP11, 200, &Headers::default(), None, b"<html><body>");
    assert_eq!(undated(&framed.bytes), "HTTP/1.1 200 OK\nContent-Type: text/html; charset=utf-8\nTransfer-Encoding: chunked\n");

    let mut encoded = Headers::default();
    encoded.set("Content-Encoding", "br");
    let framed = frame(HTTP11, 200, &encoded, None, b"<html><body>");
    assert!(!undated(&framed.bytes).contains("Content-Type"));
}

#[test]
fn a_request_announcing_trailers_keeps_their_names_and_refuses_forbidden_ones() {
    let r = parse("POST /a HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\nTrailer: x-sum, X-Other\r\n\r\n0\r\nX-Sum: 1\r\n\r\n")
        .unwrap()
        .unwrap();
    assert_eq!(r.trailers, ["X-Other", "X-Sum"]);
    assert!(!r.headers.has("Trailer"));

    let refused = parse("POST /a HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\nTrailer: Content-Length\r\n\r\n0\r\n\r\n");
    assert_eq!(refused.err(), Some(Refused::Malformed));
}

#[test]
fn a_chunked_body_keeps_its_trailer() {
    let mut body = Body::new(Box::new(Cursor::new(b"2\r\nok\r\n0\r\nx-sum: 42\r\n\r\n".to_vec())), Framing::Chunked);

    let mut text = String::new();
    body.read_to_string(&mut text).unwrap();

    assert_eq!(text, "ok");
    assert_eq!(body.trailers().get("X-Sum"), "42");
}

#[test]
fn a_multipart_login_reads_as_its_form() {
    let form = "--B\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\nk\r\n--B--\r\n";
    let mut r = parse(&format!(
        "POST /l HTTP/1.1\r\nHost: x\r\nContent-Type: multipart/form-data; boundary=B\r\nContent-Length: {}\r\n\r\n{form}",
        form.len()
    ))
    .unwrap()
    .unwrap();

    assert_eq!(r.post_form(), vec![("key".to_string(), "k".to_string())]);
}

#[test]
fn a_query_past_go_s_cap_reads_as_none() {
    let r = parse(&format!("GET /?{}pupitre_key=k HTTP/1.1\r\nHost: x\r\n\r\n", "a=1&".repeat(10000))).unwrap().unwrap();
    assert_eq!(r.query_value("pupitre_key"), "");

    let r = parse(&format!("GET /?{}pupitre_key=k HTTP/1.1\r\nHost: x\r\n\r\n", "a=1&".repeat(9999))).unwrap().unwrap();
    assert_eq!(r.query_value("pupitre_key"), "k");
}

#[test]
fn a_chunk_still_to_come_is_not_waited_for() {
    let mut body = Body::new(Box::new(Cursor::new(b"5\r\nhello\r\n".to_vec())), Framing::Chunked);

    let mut buffer = [0u8; 64];
    assert_eq!(body.read(&mut buffer).unwrap(), 5, "the next chunk header has not arrived: what is there is returned");
}
