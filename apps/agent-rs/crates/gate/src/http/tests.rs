use std::io::{self, Cursor, Read};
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

fn chunked(wire: &[u8]) -> Body<'static> {
    Body::new(Box::new(Cursor::new(wire.to_vec())), Framing::Chunked)
}

/// Each body is one Go 1.26's chunkedReader refuses; the gate must neither accept it nor read past the break.
#[test]
fn chunk_framing_go_refuses_breaks_the_body_for_good() {
    for wire in [
        &b"3\nabc\r\n0\r\n\r\n"[..],
        b"3\r\nabc\r\n0\n\r\n",
        b"3\rx\r\nabc\r\n0\r\n\r\n",
        b"+3\r\nabc\r\n0\r\n\r\n",
        b" 3\r\nabc\r\n0\r\n\r\n",
        b"3 ;ext\r\nabc\r\n0\r\n\r\n",
        b"0x3\r\nabc\r\n0\r\n\r\n",
        b"00000000000000003\r\nabc\r\n0\r\n\r\n",
        b"fffffffffffffffff\r\nabc\r\n0\r\n\r\n",
        b"\r\nabc\r\n0\r\n\r\n",
        b"3\r\nabc\n0\r\n\r\n",
        b"3\r\nabc\r\n0\r\nbad trailer\r\n\r\n",
        b"3\r\nabc\r\n0\r\nX-T: a\x01b\r\n\r\n",
    ] {
        let mut body = chunked(wire);

        assert!(io::copy(&mut body, &mut io::sink()).is_err(), "{:?}", String::from_utf8_lossy(wire));
        assert!(body.broken() && !body.done());
        assert!(body.read(&mut [0u8; 8]).is_err(), "nothing after the break is read as the next chunk");
        assert!(!body.drain(1 << 20));
    }

    for wire in [&b"3;ext=1\r\nabc\r\n0\r\n\r\n"[..], b"3\t\r\nabc\r\n0\r\n\r\n", b"3; a b\r\nabc\r\n0\r\n\r\n"] {
        let mut text = String::new();
        chunked(wire).read_to_string(&mut text).unwrap();

        assert_eq!(text, "abc", "{:?}", String::from_utf8_lossy(wire));
    }
}

#[test]
fn an_endless_trailer_is_refused_before_it_is_stored() {
    let mut wire = b"0\r\n".to_vec();
    wire.extend(b"X-A: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\r\n".repeat(100_000));
    wire.extend_from_slice(b"\r\n");

    let mut body = chunked(&wire);

    assert!(io::copy(&mut body, &mut io::sink()).is_err());
    assert!(body.trailers().values("X-A").len() < 200, "Go reads a trailer only within its 4 KB buffer");
}

#[test]
fn chunks_that_carry_more_framing_than_data_are_refused() {
    let mut wire = format!("1;{}\r\na\r\n", "x".repeat(4000)).repeat(10).into_bytes();
    wire.extend_from_slice(b"0\r\n\r\n");

    assert!(io::copy(&mut chunked(&wire), &mut io::sink()).is_err());

    let mut wire = b"1\r\na\r\n".repeat(10_000);
    wire.extend_from_slice(b"0\r\n\r\n");
    assert_eq!(io::copy(&mut chunked(&wire), &mut io::sink()).unwrap(), 10_000, "one byte a chunk stays allowed");
}

#[test]
fn lengths_go_refuses_are_refused_even_beside_chunked() {
    for length in ["+3", "-1", "", "0x3", "3, 3", "3 3", "9223372036854775808", "18446744073709551616", "3\u{a0}"] {
        for encoding in ["", "Transfer-Encoding: chunked\r\n"] {
            let wire = format!("POST /a HTTP/1.1\r\nHost: x\r\nContent-Length: {length}\r\n{encoding}\r\n0\r\n\r\n");

            assert_eq!(parse(&wire).err(), Some(Refused::Malformed), "{wire:?}");
        }
    }

    let two = "POST /a HTTP/1.1\r\nHost: x\r\nContent-Length: 1\r\nContent-Length: 2\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n";
    assert_eq!(parse(two).err(), Some(Refused::Malformed));

    let same = parse("POST /a HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\nContent-Length: 3\r\n\r\nabc").unwrap().unwrap();
    assert_eq!((same.body.framing(), same.headers.values("Content-Length")), (Framing::Length(3), &["3".to_string()][..]));

    let largest = parse("POST /a HTTP/1.1\r\nHost: x\r\nContent-Length: 9223372036854775807\r\n\r\n").unwrap().unwrap();
    assert_eq!(largest.body.framing(), Framing::Length(i64::MAX as u64));
}

#[test]
fn http_1_0_ignores_a_transfer_encoding_as_go_does() {
    let r = parse("POST /a HTTP/1.0\r\nHost: x\r\nTransfer-Encoding: chunked\r\nContent-Length: 3\r\n\r\n3\r\nabc\r\n0\r\n\r\n")
        .unwrap()
        .unwrap();
    assert_eq!(r.body.framing(), Framing::Length(3));
    assert!(!r.headers.has("Transfer-Encoding"));

    let r = parse("POST /a HTTP/1.0\r\nHost: x\r\nTransfer-Encoding: gzip\r\n\r\n").unwrap().unwrap();
    assert_eq!(r.body.framing(), Framing::Length(0));

    for encoding in ["gzip, chunked", "chunked, chunked", "identity"] {
        let wire = format!("POST /a HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: {encoding}\r\n\r\n");
        assert_eq!(parse(&wire).err(), Some(Refused::UnsupportedEncoding), "{wire:?}");
    }
}

#[test]
fn targets_the_gate_cannot_route_safely_are_refused() {
    for target in [
        "1a://x/abs",
        "ht_tp://x/abs",
        "http://x:<y>/abs",
        "http://x:abc/abs",
        "http://u:p@x/abs",
        "http://a:b:c/abs",
        "x/abs",
        "http:x/abs",
    ] {
        let wire = format!("GET {target} HTTP/1.1\r\nHost: x\r\n\r\n");
        assert_eq!(parse(&wire).err(), Some(Refused::Malformed), "{wire:?}");
    }

    for wire in ["CONNECT x:443 HTTP/1.1\r\nHost: x\r\n\r\n", "CONNECT /x HTTP/1.1\r\nHost: x\r\n\r\n", "GET * HTTP/1.1\r\nHost: x\r\n\r\n"]
    {
        assert_eq!(parse(wire).err(), Some(Refused::Malformed), "{wire:?}");
    }

    for (target, host) in [("https://Shop.test:8443/a", "Shop.test:8443"), ("http://[::1]:80/a", "[::1]:80"), ("http://x/a", "x")] {
        let r = parse(&format!("GET {target} HTTP/1.1\r\nHost: other\r\n\r\n")).unwrap().unwrap();
        assert_eq!(r.host, host);
    }

    assert!(parse("OPTIONS * HTTP/1.1\r\nHost: x\r\n\r\n").unwrap().is_some());
}

#[test]
fn a_request_starting_on_a_blank_line_is_refused() {
    assert_eq!(parse("\r\nGET /a HTTP/1.1\r\nHost: x\r\n\r\n").err(), Some(Refused::Malformed));
    assert_eq!(parse("\nGET /a HTTP/1.1\r\nHost: x\r\n\r\n").err(), Some(Refused::Malformed));
}

#[test]
fn a_header_value_loses_only_spaces_and_tabs_around_it() {
    let r = parse("GET /a HTTP/1.1\r\nHost: x\r\nX-A: \t a b \t\r\nX-B: v\u{a0}\r\n\r\n").unwrap().unwrap();

    assert_eq!(r.headers.get("X-A"), "a b");
    assert_eq!(r.headers.get("X-B"), "v\u{a0}");
}

#[test]
fn an_expectation_other_than_continue_fails() {
    for (expect, failed) in [("100-continue", false), ("100-Continue, foo", false), ("foo", true), ("", false)] {
        let r = parse(&format!("POST /a HTTP/1.1\r\nHost: x\r\nExpect: {expect}\r\nContent-Length: 0\r\n\r\n")).unwrap().unwrap();
        assert_eq!(r.expectation_failed(), failed, "{expect:?}");
    }
}

#[test]
fn past_go_s_cookie_cap_no_cookie_is_read() {
    let crowded = format!("GET / HTTP/1.1\r\nHost: x\r\nCookie: {}__Host-pupitre=id.sig\r\n\r\n", "a=1; ".repeat(3000));
    assert_eq!(parse(&crowded).unwrap().unwrap().cookie("__Host-pupitre"), None);

    let fits = format!("GET / HTTP/1.1\r\nHost: x\r\nCookie: {}__Host-pupitre=id.sig\r\n\r\n", "a=1; ".repeat(2999));
    assert_eq!(parse(&fits).unwrap().unwrap().cookie("__Host-pupitre").as_deref(), Some("id.sig"));
}
