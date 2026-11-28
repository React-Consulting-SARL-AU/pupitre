use std::collections::BTreeMap;
use std::time::Duration;

use agent_client::agent_binary::sha256_hex;
use contract::instant::format_millis;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use ureq::http::Request;

use crate::http::{ANSWER_LIMIT, Http, never};

const ALGORITHM: &str = "AWS4-HMAC-SHA256";

const SERVICE: &str = "s3";

const CALL_TIMEOUT: Duration = Duration::from_secs(15);

/// Where backups go: the person's own bucket, never Pupitre's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupStorage {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub prefix: String,
    pub path_style: bool,
    pub access_key_id: String,
}

pub struct SignedRequest<'a> {
    pub method: &'a str,
    /// The canonical URI, already encoded: `/bucket/key` or `/key`.
    pub path: &'a str,
    pub host: &'a str,
    /// Lower-case names; `host`, `x-amz-date` and `x-amz-content-sha256` are added.
    pub headers: BTreeMap<String, String>,
    pub payload_hash: &'a str,
    pub region: &'a str,
    pub access_key_id: &'a str,
    pub secret_access_key: &'a str,
    /// `20130524T000000Z`.
    pub amz_date: &'a str,
}

fn hmac(key: &[u8], value: &str) -> Vec<u8> {
    let mut mac =
        <Hmac<Sha256> as Mac>::new_from_slice(key).expect("HMAC takes a key of any length");
    mac.update(value.as_bytes());

    mac.finalize().into_bytes().to_vec()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// RFC 3986 unreserved characters stay; everything else is percent-encoded, as SigV4 wants it.
pub fn encode_segment(segment: &str) -> String {
    segment
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect()
}

/// Every header the request must carry, `authorization` included.
pub fn sign_v4(request: &SignedRequest<'_>) -> BTreeMap<String, String> {
    let date = &request.amz_date[..8];
    let mut headers = request.headers.clone();

    headers.insert("host".to_owned(), request.host.to_owned());
    headers.insert(
        "x-amz-content-sha256".to_owned(),
        request.payload_hash.to_owned(),
    );
    headers.insert("x-amz-date".to_owned(), request.amz_date.to_owned());

    let signed_headers = headers.keys().cloned().collect::<Vec<_>>().join(";");
    let canonical_headers: Vec<String> = headers
        .iter()
        .map(|(name, value)| format!("{name}:{}", value.trim()))
        .collect();
    let canonical = [
        request.method.to_owned(),
        request.path.to_owned(),
        String::new(),
        canonical_headers.join("\n"),
        String::new(),
        signed_headers.clone(),
        request.payload_hash.to_owned(),
    ]
    .join("\n");
    let scope = format!("{date}/{}/{SERVICE}/aws4_request", request.region);
    let to_sign = [
        ALGORITHM.to_owned(),
        request.amz_date.to_owned(),
        scope.clone(),
        sha256_hex(canonical.as_bytes()),
    ]
    .join("\n");
    let key = [request.region, SERVICE, "aws4_request"].iter().fold(
        hmac(
            format!("AWS4{}", request.secret_access_key).as_bytes(),
            date,
        ),
        |key, part| hmac(&key, part),
    );
    let signature = hex(&hmac(&key, &to_sign));

    headers.insert(
        "authorization".to_owned(),
        format!(
            "{ALGORITHM} Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
            request.access_key_id
        ),
    );

    headers
}

/// `20260924T100000Z`, from milliseconds since the epoch.
pub fn amz_date_of(millis: i64) -> String {
    let stamp = format_millis(millis);

    format!("{}Z", stamp[..19].replace(['-', ':'], ""))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectAddress {
    pub url: String,
    pub host: String,
    pub path: String,
}

pub fn object_address(storage: &BackupStorage, key: &str) -> ObjectAddress {
    let (scheme, rest) = storage
        .endpoint
        .split_once("://")
        .unwrap_or(("https", &storage.endpoint));
    let (authority, base) = rest
        .split_once('/')
        .map_or((rest, ""), |(authority, base)| (authority, base));
    let base = if base.is_empty() {
        String::new()
    } else {
        format!("/{}", base.trim_end_matches('/'))
    };
    let encoded_key = key
        .split('/')
        .map(encode_segment)
        .collect::<Vec<_>>()
        .join("/");
    let (host, path) = if storage.path_style {
        (
            authority.to_owned(),
            format!("{base}/{}/{encoded_key}", encode_segment(&storage.bucket)),
        )
    } else {
        (
            format!("{}.{authority}", storage.bucket),
            format!("{base}/{encoded_key}"),
        )
    };

    ObjectAddress {
        url: format!("{scheme}://{host}{path}"),
        host,
        path,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProbeRefusal {
    #[error("the bucket does not exist or cannot be named so")]
    Bucket,
    #[error("the key may not write there")]
    Denied,
    #[error("the key may write but not delete, and pruning old backups needs it")]
    Delete,
    #[error("the storage does not know this access key")]
    KeyId,
    #[error("the secret does not match the access key")]
    Secret,
    #[error("this computer's clock is too far from the storage's")]
    Clock,
    #[error("the storage refused: {code}")]
    Refused { code: String },
    #[error("{endpoint} does not respond: {reason}")]
    Unreachable { endpoint: String, reason: String },
}

fn s3_code(body: &str) -> String {
    body.split_once("<Code>")
        .and_then(|(_, rest)| rest.split_once("</Code>"))
        .map(|(code, _)| code.to_owned())
        .unwrap_or_default()
}

/// R2 answers `Unauthorized` for an unknown access key, where AWS says `InvalidAccessKeyId`.
fn refusal_of(status: u16, body: &str, deleting: bool) -> ProbeRefusal {
    let code = s3_code(body);
    let known = match code.as_str() {
        "AccessDenied" | "AllAccessDisabled" => Some(ProbeRefusal::Denied),
        "InvalidAccessKeyId" | "Unauthorized" => Some(ProbeRefusal::KeyId),
        "InvalidBucketName" | "NoSuchBucket" => Some(ProbeRefusal::Bucket),
        "RequestTimeTooSkewed" => Some(ProbeRefusal::Clock),
        "SignatureDoesNotMatch" => Some(ProbeRefusal::Secret),
        _ => None,
    };

    match known {
        Some(ProbeRefusal::Denied) if deleting => ProbeRefusal::Delete,
        Some(refusal) => refusal,
        None if status == 404 => ProbeRefusal::Bucket,
        None if status == 403 => ProbeRefusal::Denied,
        None => ProbeRefusal::Refused {
            code: if code.is_empty() {
                status.to_string()
            } else {
                code
            },
        },
    }
}

pub struct ProbeDeps<'a> {
    pub now_ms: &'a dyn Fn() -> i64,
    /// A few hex characters naming the probe object.
    pub random: &'a dyn Fn() -> String,
}

fn send(
    http: &Http,
    storage: &BackupStorage,
    secret: &str,
    address: &ObjectAddress,
    method: &str,
    payload: &[u8],
    now_ms: i64,
) -> Result<(u16, String), String> {
    let payload_hash = sha256_hex(payload);
    let amz_date = amz_date_of(now_ms);
    let headers = sign_v4(&SignedRequest {
        method,
        path: &address.path,
        host: &address.host,
        headers: BTreeMap::new(),
        payload_hash: &payload_hash,
        region: &storage.region,
        access_key_id: &storage.access_key_id,
        secret_access_key: secret,
        amz_date: &amz_date,
    });
    let mut request = Request::builder().method(method).uri(&address.url);

    for (name, value) in headers.iter().filter(|(name, _)| name.as_str() != "host") {
        request = request.header(name, value);
    }

    let request = request
        .body(payload.to_vec())
        .map_err(|error| error.to_string())?;
    let answer = http
        .exchange(request, &never)
        .map_err(|unanswered| unanswered.reason())?;

    Ok((answer.status, answer.text()))
}

/// Writes then deletes a small object under the prefix: the delete matters as much as the write, pruning needs it.
pub fn probe_bucket(
    storage: &BackupStorage,
    secret_access_key: &str,
    deps: &ProbeDeps<'_>,
) -> Result<(), ProbeRefusal> {
    let http = Http::new(CALL_TIMEOUT, ANSWER_LIMIT);
    let key = format!("{}/.pupitre-probe-{}", storage.prefix, (deps.random)());
    let address = object_address(storage, &key);
    let unreachable = |reason: String| ProbeRefusal::Unreachable {
        endpoint: storage.endpoint.clone(),
        reason,
    };
    let ok = |status: u16| (200..300).contains(&status);

    let (status, body) = send(
        &http,
        storage,
        secret_access_key,
        &address,
        "PUT",
        b"pupitre\n",
        (deps.now_ms)(),
    )
    .map_err(unreachable)?;

    if !ok(status) {
        return Err(refusal_of(status, &body, false));
    }

    let (status, body) = send(
        &http,
        storage,
        secret_access_key,
        &address,
        "DELETE",
        b"",
        (deps.now_ms)(),
    )
    .map_err(unreachable)?;

    if ok(status) || status == 404 {
        Ok(())
    } else {
        Err(refusal_of(status, &body, true))
    }
}
