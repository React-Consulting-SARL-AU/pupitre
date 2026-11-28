use std::fmt::Write as _;

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;

const ALGORITHM: &str = "AWS4-HMAC-SHA256";
const SERVICE: &str = "s3";
const SCOPE_END: &str = "aws4_request";

#[cfg(any(test, feature = "fake"))]
const STAMP_BYTES: usize = "20060102T150405Z".len();
const DAY_BYTES: usize = "20060102".len();

const HEADER_DATE: &str = "X-Amz-Date";
const HEADER_PAYLOAD: &str = "X-Amz-Content-Sha256";

/// Leaves a part's body out of the signature: hashing 8 MiB twice buys nothing TLS does not already.
pub const UNSIGNED_PAYLOAD: &str = "UNSIGNED-PAYLOAD";

pub const EMPTY_PAYLOAD: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// What a signature covers: the escaped path, the decoded query and every header but the host's.
#[derive(Clone, Debug, Default)]
pub struct Request {
    pub method: String,
    pub host: String,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
}

impl Request {
    #[cfg(any(test, feature = "fake"))]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }

    pub fn set_header(&mut self, name: &str, value: &str) {
        self.headers.retain(|(key, _)| !key.eq_ignore_ascii_case(name));
        self.headers.push((name.to_string(), value.to_string()));
    }

    fn values(&self, name: &str) -> Vec<&str> {
        self.headers.iter().filter(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str()).collect()
    }
}

pub(crate) struct Credentials<'a> {
    pub(crate) access_key: &'a str,
    pub(crate) secret: &'a str,
    pub(crate) region: &'a str,
}

impl Credentials<'_> {
    /// Every header already set on the request gets signed, so set them all before calling.
    pub(crate) fn sign(&self, request: &mut Request, payload: &str, now: OffsetDateTime) {
        let stamp = amz_date(now);

        request.set_header(HEADER_DATE, &stamp);
        request.set_header(HEADER_PAYLOAD, payload);

        let names = signed_names(request);
        let signature = self.signature(request, &names, payload, &stamp);

        let authorization = format!(
            "{ALGORITHM} Credential={}/{}, SignedHeaders={}, Signature={signature}",
            self.access_key,
            self.scope(&stamp),
            names.join(";")
        );
        request.set_header("Authorization", &authorization);
    }

    fn scope(&self, stamp: &str) -> String {
        format!("{}/{}/{SERVICE}/{SCOPE_END}", &stamp[..DAY_BYTES], self.region)
    }

    fn signature(&self, request: &Request, names: &[String], payload: &str, stamp: &str) -> String {
        let canonical = [
            request.method.as_str(),
            request.path.as_str(),
            &canonical_query(&request.query),
            &canonical_headers(request, names),
            &names.join(";"),
            payload,
        ]
        .join("\n");

        let to_sign = [ALGORITHM, stamp, &self.scope(stamp), &hash_hex(canonical.as_bytes())].join("\n");

        let mut key = mac(format!("AWS4{}", self.secret).as_bytes(), &stamp[..DAY_BYTES]);
        key = mac(&key, self.region);
        key = mac(&key, SERVICE);
        key = mac(&key, SCOPE_END);

        hex(&mac(&key, &to_sign))
    }
}

#[cfg(any(test, feature = "fake"))]
#[derive(Debug, PartialEq, Eq)]
pub struct Unsigned;

#[cfg(any(test, feature = "fake"))]
impl std::fmt::Display for Unsigned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the request carries no signature this client would have made")
    }
}

#[cfg(any(test, feature = "fake"))]
impl std::error::Error for Unsigned {}

#[cfg(any(test, feature = "fake"))]
pub fn verify(request: &Request, access_key: &str, secret: &str, region: &str) -> Result<(), Unsigned> {
    let authorization = request.header("Authorization").unwrap_or_default();

    if !authorization.starts_with(&format!("{ALGORITHM} Credential={access_key}/")) {
        return Err(Unsigned);
    }

    let (_, signed) = authorization.split_once("SignedHeaders=").ok_or(Unsigned)?;
    let (names, signature) = signed.split_once(", Signature=").ok_or(Unsigned)?;

    let stamp = request.header(HEADER_DATE).unwrap_or_default();
    if stamp.len() != STAMP_BYTES || !stamp.is_char_boundary(DAY_BYTES) {
        return Err(Unsigned);
    }

    let holder = Credentials { access_key, secret, region };
    let names: Vec<String> = names.split(';').map(str::to_string).collect();
    let expected = holder.signature(request, &names, request.header(HEADER_PAYLOAD).unwrap_or_default(), stamp);

    let differences = expected.bytes().zip(signature.bytes()).fold(0, |found, (a, b)| found | (a ^ b));
    if expected.len() != signature.len() || differences != 0 {
        return Err(Unsigned);
    }

    Ok(())
}

fn amz_date(now: OffsetDateTime) -> String {
    let now = now.to_offset(time::UtcOffset::UTC);

    format!("{:04}{:02}{:02}T{:02}{:02}{:02}Z", now.year(), u8::from(now.month()), now.day(), now.hour(), now.minute(), now.second())
}

fn signed_names(request: &Request) -> Vec<String> {
    let mut names = vec!["host".to_string()];

    for (name, _) in &request.headers {
        let lower = name.to_ascii_lowercase();
        if matches!(lower.as_str(), "authorization" | "user-agent" | "accept-encoding") || names.contains(&lower) {
            continue;
        }

        names.push(lower);
    }

    names.sort();

    names
}

fn canonical_headers(request: &Request, names: &[String]) -> String {
    let mut lines = String::new();

    for name in names {
        let value = if name == "host" { request.host.clone() } else { request.values(name).join(",") };

        let _ = writeln!(lines, "{name}:{}", value.split_whitespace().collect::<Vec<_>>().join(" "));
    }

    lines
}

pub(crate) fn canonical_query(values: &[(String, String)]) -> String {
    let mut pairs: Vec<String> = values.iter().map(|(key, value)| format!("{}={}", escape(key, true), escape(value, true))).collect();

    pairs.sort();

    pairs.join("&")
}

/// SigV4 URI encoding: every byte but the unreserved ones; `slash` false keeps '/' as in a path.
pub(crate) fn escape(value: &str, slash: bool) -> String {
    let mut encoded = String::with_capacity(value.len());

    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => encoded.push(byte as char),
            b'/' if !slash => encoded.push('/'),
            _ => {
                let _ = write!(encoded, "%{byte:02X}");
            }
        }
    }

    encoded
}

fn mac(key: &[u8], data: &str) -> Vec<u8> {
    let mut hash = <Hmac<Sha256>>::new_from_slice(key).expect("HMAC takes a key of any length");
    hash.update(data.as_bytes());

    hash.finalize().into_bytes().to_vec()
}

pub(crate) fn hash_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    let mut encoded = String::with_capacity(bytes.len() * 2);

    for byte in bytes {
        let _ = write!(encoded, "{byte:02x}");
    }

    encoded
}

#[cfg(test)]
mod tests;
