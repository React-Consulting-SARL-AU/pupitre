#![allow(dead_code)]

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

#[derive(Debug, Clone)]
pub struct Seen {
    pub method: String,
    pub path: String,
    pub authorization: Option<String>,
    pub body: String,
}

pub struct Answer {
    pub status: u16,
    /// `{url}` stands for the fake platform's own address.
    pub headers: String,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn json(status: u16, body: &str) -> Self {
        Self {
            status,
            headers: String::new(),
            body: body.as_bytes().to_vec(),
        }
    }

    pub fn with(status: u16, headers: &str, body: &[u8]) -> Self {
        Self {
            status,
            headers: headers.to_owned(),
            body: body.to_vec(),
        }
    }
}

type Handler = Box<dyn FnMut(&Seen) -> Answer + Send>;

/// A local HTTP/1.1 server answering each connection through a handler the test can swap.
pub struct FakePlatform {
    pub url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
    handler: Arc<Mutex<Handler>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn read_request(reader: &mut BufReader<std::net::TcpStream>) -> Option<Seen> {
    let mut request_line = String::new();
    reader.read_line(&mut request_line).ok()?;
    let mut length = 0;
    let mut authorization = None;

    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap_or(0) == 0 || header.trim().is_empty() {
            break;
        }
        let (name, value) = header.split_once(':').unwrap_or_default();
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.trim().parse().unwrap_or(0),
            "authorization" => authorization = Some(value.trim().to_owned()),
            _ => {}
        }
    }

    let mut sent = vec![0; length];
    reader.read_exact(&mut sent).ok()?;
    let mut parts = request_line.split_whitespace();

    Some(Seen {
        method: parts.next()?.to_owned(),
        path: parts.next()?.to_owned(),
        authorization,
        body: String::from_utf8_lossy(&sent).into_owned(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stall {
    BeforeHeaders,
    AfterHeaders,
}

/// A server that takes each request and never finishes answering it; its address is returned.
pub fn stalling(stall: Stall) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|error| panic!("{error}"));
    let url = format!(
        "http://{}",
        listener
            .local_addr()
            .unwrap_or_else(|error| panic!("{error}"))
    );

    thread::spawn(move || {
        let mut held = Vec::new();

        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                return;
            };
            let mut reader = BufReader::new(stream);
            let _ = read_request(&mut reader);
            let mut stream = reader.into_inner();

            if stall == Stall::AfterHeaders {
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 4096\r\n\r\n{{\"da"
                );
            }

            held.push(stream);
        }
    });

    url
}

impl FakePlatform {
    pub fn start(handler: impl FnMut(&Seen) -> Answer + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|error| panic!("{error}"));
        let url = format!(
            "http://{}",
            listener
                .local_addr()
                .unwrap_or_else(|error| panic!("{error}"))
        );
        let seen = Arc::new(Mutex::new(Vec::new()));
        let handler: Arc<Mutex<Handler>> = Arc::new(Mutex::new(Box::new(handler)));
        let (kept, answering, own) = (seen.clone(), handler.clone(), url.clone());

        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else {
                    return;
                };
                let mut reader = BufReader::new(stream);
                let Some(request) = read_request(&mut reader) else {
                    continue;
                };
                let answer = (locked(&answering))(&request);

                locked(&kept).push(request);

                let mut stream = reader.into_inner();
                let headers = answer.headers.replace("{url}", &own);
                let _ = write!(
                    stream,
                    "HTTP/1.1 {} X\r\ncontent-type: application/json\r\n{headers}content-length: {}\r\nconnection: close\r\n\r\n",
                    answer.status,
                    answer.body.len()
                );
                let _ = stream.write_all(&answer.body);
            }
        });

        Self { url, seen, handler }
    }

    /// Answers the connections in order, then refuses with a 599.
    pub fn script(answers: Vec<Answer>) -> Self {
        let mut queue: VecDeque<Answer> = answers.into();

        Self::start(move |_| queue.pop_front().unwrap_or_else(|| Answer::json(599, "{}")))
    }

    pub fn answer_with(&self, handler: impl FnMut(&Seen) -> Answer + Send + 'static) {
        *locked(&self.handler) = Box::new(handler);
    }

    pub fn seen(&self) -> Vec<Seen> {
        locked(&self.seen).clone()
    }
}
