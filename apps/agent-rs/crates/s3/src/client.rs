use std::io::Read;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use time::OffsetDateTime;
use ureq::config::RedirectAuthHeaders;
use ureq::http::Response;
use ureq::tls::{Certificate, RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, Body, Proxy};

use crate::error::{self, Error, Refused};
use crate::sign::{self, Credentials, EMPTY_PAYLOAD};
use crate::url::Endpoint;
use crate::xml::Element;

/// R2 wants every part but the last equal; ten thousand parts of this size carry 80 GB.
pub const DEFAULT_PART_BYTES: usize = 8 << 20;

const ATTEMPTS: u32 = 3;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const HEADER_TIMEOUT: Duration = Duration::from_secs(2 * 60);
const DIAL_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_ANSWER_BYTES: u64 = 16 << 20;
const MAX_DETAIL_BYTES: u64 = 64 << 10;
const FIRST_RETRY_DELAY: Duration = Duration::from_secs(1);

pub type Clock = Arc<dyn Fn() -> OffsetDateTime + Send + Sync>;
pub type Backoff = Arc<dyn Fn(u32) -> Duration + Send + Sync>;

/// Never follows a redirect: the signature names one host, and a bucket in another region says so in its refusal.
static AGENT: LazyLock<Agent> = LazyLock::new(|| {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::Specific(Arc::new(system_roots())))
        .unversioned_rustls_crypto_provider(Arc::new(rustls_graviola::default_provider()))
        .build();

    Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .max_redirects(0)
        .redirect_auth_headers(RedirectAuthHeaders::Never)
        .proxy(Proxy::try_from_env())
        .timeout_connect(Some(DIAL_TIMEOUT))
        .timeout_recv_response(Some(HEADER_TIMEOUT))
        .build()
        .new_agent()
});

fn system_roots() -> Vec<Certificate<'static>> {
    rustls_native_certs::load_native_certs().certs.iter().map(|der| Certificate::from_der(der).to_owned()).collect()
}

#[derive(Clone, Default)]
pub struct Client {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub access_key_id: String,
    pub secret_access_key: String,
    pub path_style: bool,

    /// None reaches the endpoint over TLS against the system's roots.
    pub agent: Option<Agent>,
    pub now: Option<Clock>,
    pub part_bytes: usize,
    /// None doubles from one second.
    pub backoff: Option<Backoff>,
    /// Every call and retry wait of this client ends by then, as under a Go context's deadline.
    pub until: Option<Instant>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    pub key: String,
    pub size: i64,
    pub last_modified: OffsetDateTime,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Upload {
    pub key: String,
    pub upload_id: String,
    pub initiated: OffsetDateTime,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Uploaded {
    pub bytes: i64,
    pub sha256: String,
}

pub(crate) struct Call<'a> {
    pub(crate) op: &'static str,
    pub(crate) method: &'static str,
    pub(crate) key: &'a str,
    pub(crate) bucket: bool,
    pub(crate) query: Vec<(String, String)>,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: &'a [u8],
    pub(crate) payload: String,
}

impl<'a> Call<'a> {
    pub(crate) fn new(op: &'static str, method: &'static str, key: &'a str) -> Call<'a> {
        Call { op, method, key, bucket: false, query: Vec::new(), headers: Vec::new(), body: &[], payload: String::new() }
    }

    fn on_bucket(op: &'static str, method: &'static str) -> Call<'a> {
        Call { bucket: true, ..Call::new(op, method, "") }
    }

    pub(crate) fn query(mut self, pairs: &[(&str, &str)]) -> Call<'a> {
        self.query.extend(pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())));

        self
    }

    pub(crate) fn header(mut self, name: &str, value: &str) -> Call<'a> {
        self.headers.push((name.to_string(), value.to_string()));

        self
    }

    pub(crate) fn body(mut self, body: &'a [u8], payload: String) -> Call<'a> {
        self.body = body;
        self.payload = payload;

        self
    }
}

pub(crate) struct Answer {
    pub(crate) body: Vec<u8>,
    pub(crate) etag: String,
}

pub(crate) struct Target {
    pub(crate) scheme: String,
    pub(crate) host: String,
    pub(crate) path: String,
}

impl Client {
    pub fn head_bucket(&self) -> Result<(), Error> {
        self.exchange(&Call::on_bucket("HeadBucket", "HEAD")).map(drop)
    }

    pub fn put(&self, key: &str, body: &[u8], content_type: &str) -> Result<(), Error> {
        let mut call = Call::new("PutObject", "PUT", key).body(body, sign::hash_hex(body));

        if !content_type.is_empty() {
            call = call.header("Content-Type", content_type);
        }

        self.exchange(&call).map(drop)
    }

    pub fn delete(&self, key: &str) -> Result<(), Error> {
        self.exchange(&Call::new("DeleteObject", "DELETE", key)).map(drop)
    }

    /// A missing key refuses with `Kind::NoKey`; -1 when the bucket names no length.
    pub fn size(&self, key: &str) -> Result<i64, Error> {
        let response = self.open(&Call::new("HeadObject", "HEAD", key), None)?;

        Ok(response.headers().get("content-length").and_then(|value| value.to_str().ok()?.parse().ok()).unwrap_or(-1))
    }

    /// The deadline covers the whole body: past it, a read fails rather than hang on a stalled bucket.
    pub fn get(&self, key: &str, deadline: Duration) -> Result<Box<dyn Read + Send>, Error> {
        let response = self.open(&Call::new("GetObject", "GET", key), Some(deadline))?;

        Ok(Box::new(response.into_body().into_reader()))
    }

    /// The objects under `prefix`, and with a delimiter the prefixes one level down; every page is walked.
    pub fn list(&self, prefix: &str, delimiter: &str) -> Result<(Vec<Object>, Vec<String>), Error> {
        let mut objects = Vec::new();
        let mut prefixes = Vec::new();
        let mut token = String::new();

        loop {
            let mut call = Call::on_bucket("ListObjectsV2", "GET").query(&[("list-type", "2"), ("prefix", prefix)]);

            if !delimiter.is_empty() {
                call = call.query(&[("delimiter", delimiter)]);
            }

            if !token.is_empty() {
                call = call.query(&[("continuation-token", &token)]);
            }

            let page = self.decode(&call)?;
            let malformed = |cause| Error { op: "ListObjectsV2", status: 200, cause: Some(cause), ..Error::default() };

            for entry in page.children("Contents") {
                objects.push(Object {
                    key: entry.text_of("Key"),
                    size: entry.int_of("Size").map_err(malformed)?,
                    last_modified: entry.time_of("LastModified").map_err(malformed)?,
                });
            }

            prefixes.extend(page.children("CommonPrefixes").map(|common| common.text_of("Prefix")));

            let next = page.text_of("NextContinuationToken");
            if !page.bool_of("IsTruncated").map_err(malformed)? || next.is_empty() {
                return Ok((objects, prefixes));
            }

            token = next;
        }
    }

    pub fn uploads(&self, prefix: &str) -> Result<Vec<Upload>, Error> {
        let mut uploads = Vec::new();
        let mut markers = (String::new(), String::new());

        loop {
            let mut call = Call::on_bucket("ListMultipartUploads", "GET").query(&[("uploads", ""), ("prefix", prefix)]);

            if !markers.0.is_empty() {
                call = call.query(&[("key-marker", &markers.0), ("upload-id-marker", &markers.1)]);
            }

            let page = self.decode(&call)?;
            let malformed = |cause| Error { op: "ListMultipartUploads", status: 200, cause: Some(cause), ..Error::default() };

            for entry in page.children("Upload") {
                uploads.push(Upload {
                    key: entry.text_of("Key"),
                    upload_id: entry.text_of("UploadId"),
                    initiated: entry.time_of("Initiated").map_err(malformed)?,
                });
            }

            let next_key = page.text_of("NextKeyMarker");
            if !page.bool_of("IsTruncated").map_err(malformed)? || next_key.is_empty() {
                return Ok(uploads);
            }

            markers = (next_key, page.text_of("NextUploadIdMarker"));
        }
    }

    pub fn abort(&self, key: &str, upload_id: &str) -> Result<(), Error> {
        self.exchange(&Call::new("AbortMultipartUpload", "DELETE", key).query(&[("uploadId", upload_id)])).map(drop)
    }

    /// S3 may answer an error inside a 200 body.
    pub(crate) fn decode(&self, call: &Call<'_>) -> Result<Element, Error> {
        let answer = self.exchange(call)?;

        if let Some(failure) = error::embedded(call.op, &answer.body) {
            return Err(failure);
        }

        Element::parse(&answer.body).map_err(|cause| Error { op: call.op, status: 200, cause: Some(cause), ..Error::default() })
    }

    pub(crate) fn exchange(&self, call: &Call<'_>) -> Result<Answer, Error> {
        self.retried(|| self.once(call))
    }

    fn once(&self, call: &Call<'_>) -> Result<Answer, Error> {
        let response = self.send(call, Some(REQUEST_TIMEOUT))?;
        let etag = response.headers().get("etag").and_then(|value| value.to_str().ok()).unwrap_or_default().to_string();

        let mut body = Vec::new();
        response.into_body().into_reader().take(MAX_ANSWER_BYTES).read_to_end(&mut body).map_err(|cause| Error::cause(call.op, cause))?;

        Ok(Answer { body, etag })
    }

    /// The answer is streamed, so only the request is retried, never a body half read.
    fn open(&self, call: &Call<'_>, deadline: Option<Duration>) -> Result<Response<Body>, Error> {
        self.retried(|| self.send(call, deadline))
    }

    /// A copy whose calls all end within `limit` from now, the whole of a multi-call check bounded at once.
    pub fn within(&self, limit: Duration) -> Client {
        Client { until: Some(Instant::now() + limit), ..self.clone() }
    }

    fn retried<T>(&self, mut attempt: impl FnMut() -> Result<T, Error>) -> Result<T, Error> {
        let mut retry = 0;

        loop {
            match attempt() {
                Err(failure) if failure.transient() && retry + 1 < ATTEMPTS => {
                    retry += 1;

                    let delay = self.delay(retry);
                    if self.until.is_some_and(|until| Instant::now() + delay >= until) {
                        return Err(failure);
                    }

                    std::thread::sleep(delay);
                }
                outcome => return outcome,
            }
        }
    }

    fn send(&self, call: &Call<'_>, deadline: Option<Duration>) -> Result<Response<Body>, Error> {
        let deadline = match self.until {
            None => deadline,
            Some(until) => {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(Error::cause(call.op, "context deadline exceeded"));
                }

                Some(deadline.map_or(left, |own| own.min(left)))
            }
        };

        let target = self.address(call.key, call.bucket).map_err(|cause| Error::cause(call.op, cause))?;

        let mut signed = sign::Request {
            method: call.method.to_string(),
            host: target.host.clone(),
            path: target.path.clone(),
            query: call.query.clone(),
            headers: call.headers.clone(),
        };

        let payload = if call.payload.is_empty() { EMPTY_PAYLOAD } else { &call.payload };
        let credentials = Credentials { access_key: &self.access_key_id, secret: &self.secret_access_key, region: self.region() };

        credentials.sign(&mut signed, payload, self.now());
        signed.set_header("User-Agent", "pupitred");

        let query = sign::canonical_query(&call.query);
        let url = match query.is_empty() {
            true => format!("{}://{}{}", target.scheme, target.host, target.path),
            false => format!("{}://{}{}?{query}", target.scheme, target.host, target.path),
        };

        let mut builder = ureq::http::Request::builder().method(call.method).uri(&url).header("Host", &target.host);
        for (name, value) in &signed.headers {
            builder = builder.header(name, value);
        }

        let agent = self.agent.as_ref().unwrap_or(&AGENT);
        let sent = match call.method {
            "PUT" | "POST" => {
                let request = builder.body(call.body).map_err(|cause| Error::cause(call.op, cause))?;
                agent.run(agent.configure_request(request).timeout_global(deadline).build())
            }
            _ => {
                let request = builder.body(()).map_err(|cause| Error::cause(call.op, cause))?;
                agent.run(agent.configure_request(request).timeout_global(deadline).build())
            }
        };

        let response = sent.map_err(|cause| Error::cause(call.op, cause))?;
        let status = response.status().as_u16();

        if (200..=299).contains(&status) {
            return Ok(response);
        }

        let region = response.headers().get("x-amz-bucket-region").and_then(|value| value.to_str().ok()).map(str::to_string);

        let mut detail = Vec::new();
        let _ = response.into_body().into_reader().take(MAX_DETAIL_BYTES).read_to_end(&mut detail);

        Err(error::refusal(Refused { op: call.op, bucket: call.bucket, status, region: region.as_deref(), body: &detail }))
    }

    pub(crate) fn address(&self, key: &str, bucket_only: bool) -> Result<Target, String> {
        let endpoint = Endpoint::parse(self.endpoint.strip_suffix('/').unwrap_or(&self.endpoint))
            .filter(|endpoint| !endpoint.host.is_empty() && (endpoint.scheme == "https" || endpoint.scheme == "http"))
            .ok_or_else(|| format!("unreadable endpoint: {}", self.endpoint))?;

        let mut host = endpoint.host;
        let mut segments = vec![endpoint.path.strip_suffix('/').unwrap_or(&endpoint.path).to_string()];

        match self.path_style {
            true => segments.push(self.bucket.clone()),
            false => host = format!("{}.{host}", self.bucket),
        }

        if !bucket_only {
            segments.push(key.to_string());
        }

        let mut path = segments.join("/");
        if !self.path_style && bucket_only {
            path.push('/');
        }

        Ok(Target { scheme: endpoint.scheme, host, path: sign::escape(&path, false) })
    }

    fn delay(&self, retry: u32) -> Duration {
        match &self.backoff {
            Some(backoff) => backoff(retry),
            None => FIRST_RETRY_DELAY * (1 << (retry - 1)),
        }
    }

    fn region(&self) -> &str {
        if self.region.is_empty() { "auto" } else { &self.region }
    }

    fn now(&self) -> OffsetDateTime {
        self.now.as_ref().map_or_else(OffsetDateTime::now_utc, |now| now())
    }

    pub(crate) fn part_bytes(&self) -> usize {
        if self.part_bytes > 0 { self.part_bytes } else { DEFAULT_PART_BYTES }
    }
}

#[cfg(test)]
mod tests;
