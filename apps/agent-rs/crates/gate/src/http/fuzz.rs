//! Mutation fuzzing of every parser that reads network bytes, bounded so it runs with the ordinary suite.

use std::io::{self, Cursor, Read};
use std::time::{Duration, Instant};

use super::media::parse_media_type;
use super::multipart::form_values;
use super::sniff::detect_content_type;
use super::{
    Body, Exchange, Framing, Headers, encode_query, escaped_path, frame, parse_query, read_request, unescape_path, valid_reference,
};
use crate::handler::{Answer, Gate, safe_next, split_host_port};
use crate::{Access, COOKIE, Key, QUERY, Route, hash};

const KEY: &str = "ppk_shopkey00001_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

const BUDGET: Duration = Duration::from_secs(3);

const SEEDS: [&str; 8] = [
    "GET /a%2Fb/./c?x=1&pupitre_key=ppk_shopkey00001_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa HTTP/1.1\r\nHost: prot.test\r\nSec-Fetch-Mode: navigate\r\n\r\n",
    "POST /up HTTP/1.1\r\nHost: pub.test\r\nTransfer-Encoding: chunked\r\nTrailer: X-Sum\r\n\r\n5;ext=1\r\nhello\r\n0\r\nX-Sum: 1\r\n\r\n",
    "POST /.pupitre/login HTTP/1.1\r\nHost: prot.test\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 70\r\n\r\nkey=ppk_shopkey00001_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa&next=%2Fa%3Fb%3Dc",
    "POST /.pupitre/login HTTP/1.1\r\nHost: prot.test\r\nContent-Type: multipart/form-data; boundary=B\r\nContent-Length: 96\r\n\r\n--B\r\nContent-Disposition: form-data; name=\"key\"\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nk=5F\r\n--B--\r\n",
    "GET http://prot.test:443/x?y HTTP/1.1\r\nHost: pub.test\r\nCookie: a=1; __Host-pupitre=shopkey00001.AAAA; b=\"q\"\r\nExpect: 100-continue\r\n\r\n",
    "OPTIONS /api HTTP/1.1\r\nHost: prot.test\r\nOrigin: https://x.test\r\nAccess-Control-Request-Method: POST\r\n\r\n",
    "GET /ws HTTP/1.0\r\nHost: Prot.Test.:8443\r\nConnection: keep-alive, Upgrade\r\nUpgrade: websocket\r\nPupitre-Key: ppk_shopkey00001_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\r\n\r\n",
    "PUT /x HTTP/1.1\r\nHost: pub.test\r\nContent-Length: 3\r\nContent-Type: application/x-www-form-urlencoded;;\r\n\r\na=b",
];

const PIECES: [&[u8]; 20] = [
    b"\r\n",
    b"\n",
    b"\r",
    b":",
    b";",
    b"%",
    b"%zz",
    b"=",
    b"&",
    b" ",
    b"\t",
    b"0",
    b"ffffffffffffffffff",
    b"\r\nTransfer-Encoding: chunked",
    b"\r\nContent-Length: 18446744073709551616",
    b"\r\nContent-Type: multipart/form-data; boundary=\"",
    b"--B",
    b"\xff\xfe",
    b"\x00",
    b"\"",
];

/// xorshift64*: reproducible from its seed, which a failure prints.
struct Draw(u64);

impl Draw {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;

        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.next() % bound.max(1) as u64).unwrap_or(0)
    }
}

fn mutate(draw: &mut Draw, seed: &[u8]) -> Vec<u8> {
    let mut wire = seed.to_vec();

    for _ in 0..=draw.below(4) {
        let at = draw.below(wire.len() + 1);

        match draw.below(5) {
            0 if at < wire.len() => wire[at] = u8::try_from(draw.below(256)).unwrap_or(0),
            1 => {
                let piece = PIECES[draw.below(PIECES.len())];
                wire.splice(at..at, piece.iter().copied());
            }
            2 => {
                let end = (at + draw.below(16)).min(wire.len());
                wire.drain(at..end);
            }
            3 => {
                let end = (at + draw.below(32)).min(wire.len());
                let span = wire[at..end].to_vec();
                wire.splice(at..at, span);
            }
            _ => wire.truncate(at),
        }
    }

    wire
}

fn gate() -> Gate {
    let gate = Gate::new();
    gate.load(
        Access {
            secret: "secret".into(),
            keys: vec![Key { id: "shopkey00001".into(), name: "n".into(), hash: hash(KEY), ..Key::default() }],
        },
        vec![
            Route { hostname: "prot.test".into(), upstream: "127.0.0.1:1".into(), project: "shop".into(), protected: true },
            Route { hostname: "pub.test".into(), upstream: "127.0.0.1:1".into(), project: "shop".into(), protected: false },
        ],
    );

    gate
}

/// Everything the gate does with a request before it would dial the origin, which must neither panic nor hang.
fn exercise(gate: &Gate, wire: Vec<u8>) {
    let Ok(Some(mut r)) = read_request(Box::new(Cursor::new(wire)), Box::new(io::sink()), "192.0.2.1:1") else {
        return;
    };

    if let Framing::Length(length) = r.body.framing() {
        assert!(i64::try_from(length).is_ok());
    }

    let _ = (r.decoded_path(), r.uri(), r.cookie(COOKIE), r.query_value(QUERY), r.exchange(), r.expectation_failed());

    if let Answer::Local(response) = gate.handle(&mut r) {
        let mut out = Vec::new();
        response.write(&mut out, r.exchange()).unwrap();
    }

    let _ = r.post_form();
    let _ = r.body.drain(1 << 20);
}

fn each_mutation(seed: u64, mut check: impl FnMut(&mut Draw)) {
    let started = Instant::now();
    let mut draw = Draw(seed);

    while started.elapsed() < BUDGET {
        check(&mut draw);
    }
}

#[test]
fn mutated_requests_never_panic_or_hang() {
    let gate = gate();

    each_mutation(0x9e37_79b9_7f4a_7c15, |draw| {
        let seed = SEEDS[draw.below(SEEDS.len())];
        exercise(&gate, mutate(draw, seed.as_bytes()));
    });
}

#[test]
fn mutated_bodies_never_panic_or_hang() {
    each_mutation(0xdead_beef_cafe_f00d, |draw| {
        let wire = mutate(draw, b"5;x\r\nhello\r\n10\r\n0123456789abcdef\r\n0\r\nX-Sum: 1\r\n\r\n");

        let mut chunked = Body::new(Box::new(Cursor::new(wire.clone())), Framing::Chunked);
        let mut sink = Vec::new();
        let _ = chunked.read_to_end(&mut sink);
        assert!(sink.len() <= wire.len());

        let boundary = ["B", "\"B\"", "", "B;x"][draw.below(4)];
        let mut form = mutate(draw, b"--B\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\nk\r\n--B\r\nContent-Disposition: form-data; name=f; filename=x\r\n\r\nfile\r\n--B--\r\n");
        let _ = form_values(&format!("multipart/form-data; boundary={boundary}"), &mut form.as_slice());

        form.truncate(64);
        let _ = detect_content_type(&form);
    });
}

#[test]
fn mutated_texts_never_panic() {
    each_mutation(0x0123_4567_89ab_cdef, |draw| {
        let raw = mutate(draw, b"/a%2F%C3%A9/b;c?d=%zz&e=f+g#h[::1]:80;q=\"x\\\"y\"");
        let text = String::from_utf8_lossy(&raw);

        let _ = (unescape_path(&text), escaped_path(&text), valid_reference(&text), safe_next(&text), split_host_port(&text));
        let _ = encode_query(parse_query(&text));
        let _ = parse_media_type(&text);

        let mut headers = Headers::default();
        headers.add("Content-Length", text.clone());
        headers.add(&text, "v");
        let exchange =
            Exchange { is11: draw.below(2) == 0, head: draw.below(2) == 0, wants_close: false, wants10_keep_alive: draw.below(2) == 0 };
        let _ = frame(exchange, u16::try_from(draw.below(700)).unwrap_or(200), &headers, Some(draw.below(4096)), &raw);
    });
}
