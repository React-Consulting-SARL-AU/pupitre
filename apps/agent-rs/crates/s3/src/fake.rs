use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use time::macros::datetime;
use ureq::Agent;
use ureq::config::Config;
use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

use crate::sign::{self, Request, UNSIGNED_PAYLOAD};
use crate::url::unescape;
use crate::xml::escape_text;
use crate::{Client, verify};

pub const ACCESS_KEY: &str = "AKIAPUPITRETEST";
pub const SECRET: &str = "secret-of-the-test-bucket";
pub const REGION: &str = "auto";

/// The fake's clock: every object it writes is dated then, and so is every signature its clients make.
pub const NOW: OffsetDateTime = datetime!(2026-09-24 3:00 UTC);

const DOMAIN: &str = "s3.pupitre.test";

/// Two entries a page, so every listing walks its pages.
const PAGE_SIZE: usize = 2;

struct Pending {
    key: String,
    parts: BTreeMap<usize, Vec<u8>>,
    initiated: OffsetDateTime,
}

#[derive(Default)]
struct State {
    objects: BTreeMap<String, Vec<u8>>,
    modified: BTreeMap<String, OffsetDateTime>,
    uploads: BTreeMap<String, Pending>,
    next: usize,
    calls: HashMap<String, usize>,
    refusals: HashMap<String, VecDeque<(u16, String)>>,
    lost: HashMap<String, usize>,
}

/// A bucket over plain HTTP on 127.0.0.1 that checks every signature, as R2 would.
pub struct Fake {
    pub bucket: String,
    address: SocketAddr,
    state: Arc<Mutex<State>>,
    stopped: Arc<AtomicBool>,
}

impl Fake {
    pub fn new(bucket: &str) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").expect("the fake bucket binds a loopback port");
        let address = listener.local_addr().expect("a bound listener has an address");

        let fake = Fake { bucket: bucket.to_string(), address, state: Arc::default(), stopped: Arc::default() };
        let (state, stopped, name) = (fake.state.clone(), fake.stopped.clone(), fake.bucket.clone());

        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if stopped.load(Ordering::SeqCst) {
                    return;
                }

                let (state, name) = (state.clone(), name.clone());
                std::thread::spawn(move || answer(stream, &state, &name));
            }
        });

        fake
    }

    /// Dials the fake whatever host a request names, so virtual-hosted buckets resolve.
    pub fn client(&self, path_style: bool) -> Client {
        let config = Config::builder().http_status_as_error(false).max_redirects(0).proxy(None).build();

        Client {
            endpoint: format!("http://{DOMAIN}:{}", self.address.port()),
            region: REGION.into(),
            bucket: self.bucket.clone(),
            access_key_id: ACCESS_KEY.into(),
            secret_access_key: SECRET.into(),
            path_style,
            agent: Some(Agent::with_parts(config, DefaultConnector::default(), Loopback(self.address))),
            now: Some(Arc::new(|| NOW)),
            part_bytes: 0,
            backoff: Some(Arc::new(|_| Duration::ZERO)),
            until: None,
        }
    }

    /// Refuses only the next call of `op`.
    pub fn refuse(&self, op: &str, status: u16, code: &str) {
        self.state().refusals.entry(op.into()).or_default().push_back((status, code.into()));
    }

    /// Carries out the next call of `op` but answers 500, as when the answer dies on the way back.
    pub fn lose(&self, op: &str) {
        *self.state().lost.entry(op.into()).or_default() += 1;
    }

    pub fn calls(&self, op: &str) -> usize {
        self.state().calls.get(op).copied().unwrap_or_default()
    }

    pub fn object(&self, key: &str) -> Option<Vec<u8>> {
        self.state().objects.get(key).cloned()
    }

    pub fn put_object(&self, key: &str, content: &[u8], modified: OffsetDateTime) {
        let mut state = self.state();

        state.objects.insert(key.into(), content.to_vec());
        state.modified.insert(key.into(), modified);
    }

    pub fn keys(&self) -> Vec<String> {
        self.state().objects.keys().cloned().collect()
    }

    pub fn begin(&self, key: &str, initiated: OffsetDateTime) -> String {
        self.state().begin(key, initiated)
    }

    pub fn open_uploads(&self) -> usize {
        self.state().uploads.len()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.address);
    }
}

#[derive(Debug)]
struct Loopback(SocketAddr);

impl Resolver for Loopback {
    fn resolve(&self, _: &ureq::http::Uri, _: &Config, _: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let mut addresses = self.empty();
        addresses.push(self.0);

        Ok(addresses)
    }
}

struct Received {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Received {
    fn header(&self, name: &str) -> &str {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map_or("", |(_, value)| value.as_str())
    }
}

struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    length: Option<usize>,
}

impl Reply {
    fn status(status: u16) -> Reply {
        Reply { status, headers: Vec::new(), body: Vec::new(), length: None }
    }

    fn xml(body: String) -> Reply {
        Reply { headers: vec![("Content-Type".into(), "application/xml".into())], body: body.into_bytes(), ..Reply::status(200) }
    }

    fn fail(status: u16, code: &str) -> Reply {
        Reply {
            body: format!("<Error><Code>{code}</Code><Message>refused by the fake bucket</Message></Error>").into_bytes(),
            ..Reply::status(status)
        }
    }
}

fn answer(mut stream: TcpStream, state: &Mutex<State>, bucket: &str) {
    let Some(received) = read(&stream) else {
        return;
    };

    let reply = {
        let mut state = state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        state.serve(&received, bucket)
    };

    let length = reply.length.unwrap_or(reply.body.len());
    let mut head = format!("HTTP/1.1 {} Fake\r\nContent-Length: {length}\r\nConnection: close\r\n", reply.status);
    for (name, value) in &reply.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");

    let _ = stream.write_all(head.as_bytes());
    if received.method != "HEAD" {
        let _ = stream.write_all(&reply.body);
    }
}

fn read(stream: &TcpStream) -> Option<Received> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;

    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next()?.to_string(), parts.next()?.to_string());
    let mut headers = Vec::new();

    loop {
        line.clear();
        reader.read_line(&mut line).ok()?;

        let header = line.trim_end();
        if header.is_empty() {
            break;
        }

        let (name, value) = header.split_once(':')?;
        headers.push((name.trim().to_string(), value.trim().to_string()));
    }

    let mut received = Received { method, target, headers, body: Vec::new() };

    let length = received.header("content-length").parse().unwrap_or(0);
    received.body = vec![0; length];
    reader.read_exact(&mut received.body).ok()?;

    Some(received)
}

impl State {
    fn begin(&mut self, key: &str, initiated: OffsetDateTime) -> String {
        self.next += 1;
        let id = format!("upload-{}", self.next);

        self.uploads.insert(id.clone(), Pending { key: key.into(), parts: BTreeMap::new(), initiated });

        id
    }

    fn serve(&mut self, received: &Received, bucket: &str) -> Reply {
        let (raw_path, raw_query) = received.target.split_once('?').unwrap_or((&received.target, ""));
        let query = parse_query(raw_query);

        let signed = Request {
            method: received.method.clone(),
            host: received.header("host").into(),
            path: raw_path.into(),
            query: query.clone(),
            headers: received.headers.clone(),
        };

        if verify(&signed, ACCESS_KEY, SECRET, REGION).is_err() {
            return Reply::fail(403, "SignatureDoesNotMatch");
        }

        let payload = received.header("x-amz-content-sha256");
        if payload != UNSIGNED_PAYLOAD && payload != sign::hex(&Sha256::digest(&received.body)) {
            return Reply::fail(400, "XAmzContentSHA256Mismatch");
        }

        let Some(key) = key_of(received.header("host"), raw_path, bucket) else {
            return Reply::fail(404, "NoSuchBucket");
        };

        let op = operation(received, &query, &key);
        *self.calls.entry(op.into()).or_default() += 1;

        if let Some((status, code)) = self.refusals.get_mut(op).and_then(VecDeque::pop_front) {
            return Reply::fail(status, &code);
        }

        if let Some(lost) = self.lost.get_mut(op).filter(|lost| **lost > 0) {
            *lost -= 1;
            self.answer(received, &query, op, &key, bucket);

            return Reply::fail(500, "InternalError");
        }

        self.answer(received, &query, op, &key, bucket)
    }

    fn answer(&mut self, received: &Received, query: &[(String, String)], op: &str, key: &str, bucket: &str) -> Reply {
        let param = |name: &str| query.iter().find(|(key, _)| key == name).map_or("", |(_, value)| value.as_str());

        match op {
            "HeadObject" => match self.objects.get(key) {
                Some(content) => Reply { length: Some(content.len()), ..Reply::status(200) },
                None => Reply::fail(404, "NoSuchKey"),
            },
            "DeleteObject" => {
                self.objects.remove(key);

                Reply::status(204)
            }
            "PutObject" => {
                self.objects.insert(key.into(), received.body.clone());
                self.modified.insert(key.into(), NOW);

                Reply { headers: vec![("ETag".into(), quoted(&received.body))], ..Reply::status(200) }
            }
            "GetObject" => match self.objects.get(key) {
                Some(content) => Reply { body: content.clone(), ..Reply::status(200) },
                None => Reply::fail(404, "NoSuchKey"),
            },
            "CopyObject" => match self.source(received, bucket) {
                Some(content) => {
                    let etag = quoted(&content);
                    self.objects.insert(key.into(), content);
                    self.modified.insert(key.into(), NOW);

                    Reply::xml(format!("<CopyObjectResult><ETag>{}</ETag></CopyObjectResult>", escape_text(&etag)))
                }
                None => Reply::fail(404, "NoSuchKey"),
            },
            "CreateMultipartUpload" => {
                let id = self.begin(key, NOW);

                Reply::xml(format!("<InitiateMultipartUploadResult><UploadId>{id}</UploadId></InitiateMultipartUploadResult>"))
            }
            "UploadPart" | "UploadPartCopy" => self.put_part(received, op, param("uploadId"), param("partNumber"), bucket),
            "CompleteMultipartUpload" => self.complete(param("uploadId"), key),
            "AbortMultipartUpload" => {
                self.uploads.remove(param("uploadId"));

                Reply::status(204)
            }
            "ListObjectsV2" => self.list(param("prefix"), param("delimiter"), param("continuation-token")),
            "ListMultipartUploads" => self.list_uploads(param("prefix")),
            _ => Reply::status(200),
        }
    }

    fn put_part(&mut self, received: &Received, op: &str, id: &str, number: &str, bucket: &str) -> Reply {
        let source = self.source(received, bucket);

        let Some(pending) = self.uploads.get_mut(id) else {
            return Reply::fail(404, "NoSuchUpload");
        };

        let number = number.parse().unwrap_or(0);
        if op == "UploadPart" {
            pending.parts.insert(number, received.body.clone());

            return Reply { headers: vec![("ETag".into(), quoted(&received.body))], ..Reply::status(200) };
        }

        let Some(content) = source else {
            return Reply::fail(404, "NoSuchKey");
        };

        let (start, end) = received
            .header("x-amz-copy-source-range")
            .strip_prefix("bytes=")
            .and_then(|range| range.split_once('-'))
            .and_then(|(start, end)| Some((start.parse::<usize>().ok()?, end.parse::<usize>().ok()?)))
            .unwrap_or_default();

        let part = content[start..=end].to_vec();
        let etag = quoted(&part);
        pending.parts.insert(number, part);

        Reply::xml(format!("<CopyPartResult><ETag>{}</ETag></CopyPartResult>", escape_text(&etag)))
    }

    /// Every part but the last must be the same size, as R2 enforces.
    fn complete(&mut self, id: &str, key: &str) -> Reply {
        let Some(pending) = self.uploads.get(id).filter(|pending| pending.key == key) else {
            return Reply::fail(404, "NoSuchUpload");
        };

        let count = pending.parts.len();
        let first = pending.parts.get(&1).map_or(0, Vec::len);
        let mut joined = Vec::new();

        for number in 1..=count {
            match pending.parts.get(&number) {
                Some(part) if number == count || part.len() == first => joined.extend_from_slice(part),
                _ => return Reply::fail(400, "InvalidPart"),
            }
        }

        self.objects.insert(key.into(), joined);
        self.modified.insert(key.into(), NOW);
        self.uploads.remove(id);

        Reply::xml(format!("<CompleteMultipartUploadResult><Key>{}</Key></CompleteMultipartUploadResult>", escape_text(key)))
    }

    fn list(&self, prefix: &str, delimiter: &str, token: &str) -> Reply {
        let mut entries: Vec<String> = Vec::new();

        for key in self.objects.keys().filter(|key| key.starts_with(prefix)) {
            let rest = &key[prefix.len()..];

            let entry = match rest.find(delimiter).filter(|_| !delimiter.is_empty()) {
                Some(at) => format!("{prefix}{}", &rest[..at + delimiter.len()]),
                None => key.clone(),
            };

            if !entries.contains(&entry) {
                entries.push(entry);
            }
        }

        let start = token.parse().unwrap_or(0).min(entries.len());
        let end = (start + PAGE_SIZE).min(entries.len());

        let mut contents = String::new();
        let mut common = String::new();

        for entry in &entries[start..end] {
            match self.objects.get(entry) {
                Some(content) => contents.push_str(&format!(
                    "<Contents><Key>{}</Key><Size>{}</Size><LastModified>{}</LastModified></Contents>",
                    escape_text(entry),
                    content.len(),
                    gocompat::time::rfc3339(self.modified.get(entry).copied().unwrap_or(gocompat::time::ZERO))
                )),
                None => common.push_str(&format!("<CommonPrefixes><Prefix>{}</Prefix></CommonPrefixes>", escape_text(entry))),
            }
        }

        let truncated = end < entries.len();
        let next = if truncated { format!("<NextContinuationToken>{end}</NextContinuationToken>") } else { String::new() };

        Reply::xml(format!("<ListBucketResult>{contents}{common}<IsTruncated>{truncated}</IsTruncated>{next}</ListBucketResult>"))
    }

    fn list_uploads(&self, prefix: &str) -> Reply {
        let mut lines = String::from("<ListMultipartUploadsResult><IsTruncated>false</IsTruncated>");

        for (id, pending) in self.uploads.iter().filter(|(_, pending)| pending.key.starts_with(prefix)) {
            lines.push_str(&format!(
                "<Upload><Key>{}</Key><UploadId>{id}</UploadId><Initiated>{}</Initiated></Upload>",
                escape_text(&pending.key),
                gocompat::time::rfc3339(pending.initiated)
            ));
        }

        lines.push_str("</ListMultipartUploadsResult>");

        Reply::xml(lines)
    }

    fn source(&self, received: &Received, bucket: &str) -> Option<Vec<u8>> {
        let raw = unescape(received.header("x-amz-copy-source"), false)?;
        let (named, key) = raw.trim_start_matches('/').split_once('/').unwrap_or((raw.trim_start_matches('/'), ""));

        if named != bucket {
            return None;
        }

        self.objects.get(key).cloned()
    }
}

fn parse_query(raw: &str) -> Vec<(String, String)> {
    raw.split('&')
        .filter(|pair| !pair.is_empty())
        .filter_map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));

            Some((unescape(key, true)?, unescape(value, true)?))
        })
        .collect()
}

fn key_of(host: &str, raw_path: &str, bucket: &str) -> Option<String> {
    let host = host.rsplit_once(':').map_or(host, |(name, _)| name);
    let path = unescape(raw_path, false)?;
    let path = path.trim_start_matches('/');

    if let Some(named) = host.strip_suffix(&format!(".{DOMAIN}")) {
        return (named == bucket).then(|| path.to_string());
    }

    let (named, key) = path.split_once('/').unwrap_or((path, ""));

    (named == bucket).then(|| key.to_string())
}

fn operation(received: &Received, query: &[(String, String)], key: &str) -> &'static str {
    let has = |name: &str| query.iter().any(|(key, _)| key == name);
    let copying = !received.header("x-amz-copy-source").is_empty();

    match received.method.as_str() {
        "HEAD" if key.is_empty() => "HeadBucket",
        "HEAD" => "HeadObject",
        "GET" if has("uploads") => "ListMultipartUploads",
        "GET" if key.is_empty() => "ListObjectsV2",
        "GET" => "GetObject",
        "POST" if has("uploads") => "CreateMultipartUpload",
        "POST" => "CompleteMultipartUpload",
        "DELETE" if has("uploadId") => "AbortMultipartUpload",
        "DELETE" => "DeleteObject",
        _ if has("partNumber") && copying => "UploadPartCopy",
        _ if has("partNumber") => "UploadPart",
        _ if copying => "CopyObject",
        _ => "PutObject",
    }
}

fn quoted(body: &[u8]) -> String {
    format!("\"{}\"", sign::hex(&Sha256::digest(body)[..16]))
}
