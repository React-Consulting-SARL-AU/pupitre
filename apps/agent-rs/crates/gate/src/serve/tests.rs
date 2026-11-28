use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use super::{Deadline, Paced, connection};
use crate::handler::Gate;
use crate::http::{Refused, read_head};
use crate::proxy::Hangup;
use crate::{Access, Route};

/// One end of a loopback connection, and the other as the gate would hold it.
fn pair() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (server, _) = listener.accept().unwrap();

    (client, server)
}

/// An origin that answers every request on every connection with 200 and the request line it read.
fn origin() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();

    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut writer = stream;

                while let Ok(Some(head)) = read_head(&mut reader) {
                    let line = String::from_utf8_lossy(&head).lines().next().unwrap_or_default().to_string();
                    let length = String::from_utf8_lossy(&head)
                        .lines()
                        .find_map(|header| header.strip_prefix("Content-Length: ").map(|length| length.parse::<u64>().unwrap()))
                        .unwrap_or(0);
                    std::io::copy(&mut (&mut reader).take(length), &mut std::io::sink()).unwrap();

                    if write!(writer, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{line}", line.len()).is_err() {
                        return;
                    }
                }
            });
        }
    });

    address
}

/// The gate with one public name in front of a fresh origin, serving one connection; the client end is returned.
fn gate() -> TcpStream {
    let gate = Gate::new();
    gate.load(
        Access { secret: "s".into(), keys: Vec::new() },
        vec![Route { hostname: "pub.test".into(), upstream: origin(), project: "p".into(), protected: false }],
    );

    let (client, server) = pair();
    thread::spawn(move || connection(&gate, server));

    client
}

fn read_all(mut client: TcpStream) -> String {
    client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();

    let mut text = Vec::new();
    let _ = client.read_to_end(&mut text);

    String::from_utf8_lossy(&text).into_owned()
}

#[test]
fn a_head_dripped_byte_by_byte_still_meets_its_deadline() {
    let (mut client, server) = pair();
    let deadline = Deadline::default();
    deadline.set(Some(Instant::now() + Duration::from_millis(400)));

    let dripping = thread::spawn(move || {
        for byte in b"GET / HTTP/1.1\r\nHost: pub.test\r\nX-A: b\r\n" {
            if client.write_all(&[*byte]).is_err() {
                return;
            }

            thread::sleep(Duration::from_millis(100));
        }
    });

    let started = Instant::now();
    let mut reader = BufReader::new(Paced { stream: server, deadline });

    assert_eq!(read_head(&mut reader), Err(Refused::Broken));
    assert!(started.elapsed() < Duration::from_millis(900), "every read alone was short; the head as a whole was not");

    drop(reader);
    dripping.join().unwrap();
}

/// What the gate reads for its own answer keeps the head's budget; a body it forwards is the site's to wait for.
#[test]
fn only_a_forwarded_body_outlives_the_head_s_budget() {
    for forwarded in [false, true] {
        let (mut client, server) = pair();
        let deadline = Deadline::default();
        deadline.set(Some(Instant::now() + Duration::from_millis(200)));

        let hangup = Hangup::new(server.try_clone().ok()).lifting(deadline.clone());
        let mut reader = BufReader::new(Paced { stream: server, deadline });
        if forwarded {
            hangup.forwarding();
        }

        let late = thread::spawn(move || {
            thread::sleep(Duration::from_millis(400));
            let _ = client.write_all(b"late body\n");
        });

        let mut line = String::new();
        assert_eq!(reader.read_line(&mut line).is_ok(), forwarded, "forwarded {forwarded}: {line:?}");

        late.join().unwrap();
    }
}

#[test]
fn a_few_line_ends_after_a_post_are_forgiven_as_go_forgives_them() {
    let mut client = gate();
    client
        .write_all(b"POST /a HTTP/1.1\r\nHost: pub.test\r\nContent-Length: 3\r\n\r\nabc\r\nGET /b HTTP/1.1\r\nHost: pub.test\r\nConnection: close\r\n\r\n")
        .unwrap();

    let text = read_all(client);
    assert!(text.contains("POST /a HTTP/1.1") && text.contains("GET /b HTTP/1.1"), "{text}");

    let mut client = gate();
    client.write_all(b"GET /a HTTP/1.1\r\nHost: pub.test\r\n\r\n\r\nGET /b HTTP/1.1\r\nHost: pub.test\r\n\r\n").unwrap();

    let text = read_all(client);
    assert!(text.contains("GET /a HTTP/1.1") && text.ends_with("400 Bad Request") && !text.contains("GET /b"), "{text}");
}

#[test]
fn bytes_after_a_broken_chunk_are_never_read_as_a_request() {
    let mut client = gate();
    client
        .write_all(b"POST /a HTTP/1.1\r\nHost: pub.test\r\nTransfer-Encoding: chunked\r\n\r\n3\nabc\r\n0\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: pub.test\r\n\r\n")
        .unwrap();

    let text = read_all(client);
    let refused = text.starts_with("HTTP/1.1 502 Bad Gateway\r\n") && text.contains("Connection: close\r\n");
    // The origin answers on the head alone, so its answer may leave before the gate reaches the broken chunk.
    let answered_then_closed = text.starts_with("HTTP/1.1 200 OK\r\n") && text.ends_with("POST /a HTTP/1.1");

    assert!(refused || answered_then_closed, "{text}");
    assert!(!text.contains("smuggled"), "{text}");
}

#[test]
fn an_unknown_expectation_is_refused_and_ends_the_connection() {
    let mut client = gate();
    client
        .write_all(
            b"POST /a HTTP/1.1\r\nHost: pub.test\r\nExpect: x-go\r\nContent-Length: 3\r\n\r\nabcGET /b HTTP/1.1\r\nHost: pub.test\r\n\r\n",
        )
        .unwrap();

    let text = read_all(client);
    assert!(text.starts_with("HTTP/1.1 417 Expectation Failed\r\nConnection: close\r\n") && !text.contains("GET /b"), "{text}");
}
