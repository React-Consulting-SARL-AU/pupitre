use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use rustls::CertificateError;
use rustls::pki_types::UnixTime;
use time::OffsetDateTime;
use ureq::config::RedirectAuthHeaders;
use ureq::tls::{Certificate, RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, Body, Proxy, Timeout};

use crate::error::Failure;

/// Go's CheckRedirect refuses once five requests were made: four redirects are followed, the fifth fails.
const MAX_REDIRECTS: u32 = 4;

/// net.Dialer's timeout in Go's default transport.
const DIAL_TIMEOUT: Duration = Duration::from_secs(30);

/// TLS 1.2 and 1.3 only, verified against the system's roots as Go's default transport is.
static AGENT: LazyLock<Agent> = LazyLock::new(|| {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::Specific(Arc::new(system_roots())))
        .unversioned_rustls_crypto_provider(Arc::new(rustls_graviola::default_provider()))
        .build();

    Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .max_redirects(MAX_REDIRECTS)
        .redirect_auth_headers(RedirectAuthHeaders::Never)
        .proxy(None)
        .timeout_connect(Some(DIAL_TIMEOUT))
        .build()
        .new_agent()
});

/// The files and folders Go's crypto/x509 reads on Linux, SSL_CERT_FILE and SSL_CERT_DIR included; an empty pool refuses every certificate.
fn system_roots() -> Vec<Certificate<'static>> {
    rustls_native_certs::load_native_certs().certs.iter().map(|der| Certificate::from_der(der).to_owned()).collect()
}

pub(crate) struct Call {
    pub(crate) method: &'static str,
    pub(crate) url: String,
    pub(crate) hostname: String,
    pub(crate) address: String,
    pub(crate) headers: Vec<(&'static str, String)>,
    pub(crate) body: Option<Vec<u8>>,
    pub(crate) timeout: Duration,
    pub(crate) proxy: Option<String>,
    pub(crate) limit: u64,
}

pub(crate) enum Outcome {
    Answer(Vec<u8>),
    Refused {
        status: u16,
        detail: Vec<u8>,
    },
    Oversized,
    /// The call failed before a status came back.
    Unsent(Failure),
    /// The status came back, the body broke off.
    Broken(Failure),
}

const MAX_DETAIL_BYTES: u64 = 8 << 10;

/// `answered` is raised once the headers are in, so a deadline met afterwards reads as Go's "while reading body".
pub(crate) fn perform(call: Call, answered: &AtomicBool) -> Outcome {
    let response = match send(&call) {
        Ok(response) => response,
        Err(error) => return Outcome::Unsent(classify(error, &call, false)),
    };

    answered.store(true, Ordering::SeqCst);

    let status = response.status().as_u16();
    let refused = !(200..=299).contains(&status);
    let limit = if refused { MAX_DETAIL_BYTES } else { call.limit.saturating_add(1) };

    let mut body = Vec::new();
    let read = response.into_body().into_reader().take(limit).read_to_end(&mut body);

    if refused {
        if read.is_err() {
            body.clear();
        }

        return Outcome::Refused { status, detail: body };
    }

    if let Err(error) = read {
        return Outcome::Broken(classify(ureq::Error::from(error), &call, true));
    }

    if body.len() as u64 > call.limit {
        return Outcome::Oversized;
    }

    Outcome::Answer(body)
}

fn send(call: &Call) -> Result<ureq::http::Response<Body>, ureq::Error> {
    let proxy = call.proxy.as_deref().map(Proxy::new).transpose()?;

    let mut builder = ureq::http::Request::builder().method(call.method).uri(&call.url);
    for (name, value) in &call.headers {
        builder = builder.header(*name, value);
    }

    match &call.body {
        Some(body) => {
            let request = AGENT.configure_request(builder.body(body.as_slice())?).timeout_global(Some(call.timeout)).proxy(proxy).build();
            AGENT.run(request)
        }
        None => {
            let request = AGENT.configure_request(builder.body(())?).timeout_global(Some(call.timeout)).proxy(proxy).build();
            AGENT.run(request)
        }
    }
}

fn classify(error: ureq::Error, call: &Call, reading_body: bool) -> Failure {
    match error {
        ureq::Error::Timeout(Timeout::Connect) => Failure::DialTimeout { address: call.address.clone() },
        ureq::Error::Timeout(_) => Failure::Timeout { reading_body },
        ureq::Error::HostNotFound => Failure::Dns { name: call.hostname.clone() },
        ureq::Error::TooManyRedirects => Failure::TooManyRedirects,
        ureq::Error::Rustls(tls) => tls_failure(&tls),
        ureq::Error::Io(io) => io_failure(&io, call, reading_body),
        other => Failure::Other(other.to_string()),
    }
}

fn io_failure(io: &io::Error, call: &Call, reading_body: bool) -> Failure {
    if let Some(tls) = io.get_ref().and_then(|inner| inner.downcast_ref::<rustls::Error>()) {
        return tls_failure(tls);
    }

    match io.kind() {
        io::ErrorKind::ConnectionRefused => Failure::Refused { address: call.address.clone() },
        io::ErrorKind::TimedOut => Failure::Timeout { reading_body },
        _ if io.to_string().starts_with("failed to lookup address information") => Failure::Dns { name: call.hostname.clone() },
        _ => Failure::Other(gocompat::errno::io_text(io)),
    }
}

fn tls_failure(error: &rustls::Error) -> Failure {
    match error {
        rustls::Error::InvalidCertificate(certificate) => Failure::Certificate(x509_verdict(certificate)),
        rustls::Error::AlertReceived(alert) => Failure::Other(format!("remote error: {}", alert_text(u8::from(*alert)))),
        other => Failure::Other(format!("tls: {other}")),
    }
}

/// crypto/x509's wording for the verdicts a client meets.
fn x509_verdict(error: &CertificateError) -> String {
    match error {
        CertificateError::UnknownIssuer => "x509: certificate signed by unknown authority".to_string(),
        CertificateError::ExpiredContext { time, not_after } => {
            format!("x509: certificate has expired or is not yet valid: current time {} is after {}", stamp(*time), stamp(*not_after))
        }
        CertificateError::NotValidYetContext { time, not_before } => {
            format!("x509: certificate has expired or is not yet valid: current time {} is before {}", stamp(*time), stamp(*not_before))
        }
        CertificateError::Expired | CertificateError::NotValidYet => "x509: certificate has expired or is not yet valid".to_string(),
        CertificateError::NotValidForNameContext { expected, presented } if !presented.is_empty() => {
            format!("x509: certificate is valid for {}, not {}", presented.join(", "), expected.to_str())
        }
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
            "x509: certificate is not valid for any names".to_string()
        }
        other => format!("x509: {other:?}"),
    }
}

fn stamp(moment: UnixTime) -> String {
    OffsetDateTime::from_unix_timestamp(moment.as_secs() as i64).map(gocompat::time::rfc3339).unwrap_or_default()
}

/// crypto/tls's alert.String().
fn alert_text(code: u8) -> String {
    let text = match code {
        0 => "close notify",
        10 => "unexpected message",
        20 => "bad record MAC",
        21 => "decryption failed",
        22 => "record overflow",
        30 => "decompression failure",
        40 => "handshake failure",
        42 => "bad certificate",
        43 => "unsupported certificate",
        44 => "revoked certificate",
        45 => "expired certificate",
        46 => "unknown certificate",
        47 => "illegal parameter",
        48 => "unknown certificate authority",
        49 => "access denied",
        50 => "error decoding message",
        51 => "error decrypting message",
        60 => "export restriction",
        70 => "protocol version not supported",
        71 => "insufficient security level",
        80 => "internal error",
        86 => "inappropriate fallback",
        90 => "user canceled",
        100 => "no renegotiation",
        109 => "missing extension",
        110 => "unsupported extension",
        111 => "certificate unobtainable",
        112 => "unrecognized name",
        113 => "bad certificate status response",
        114 => "bad certificate hash value",
        115 => "unknown PSK identity",
        116 => "certificate required",
        120 => "no application protocol",
        121 => "encrypted client hello required",
        unknown => return format!("tls: alert({unknown})"),
    };

    format!("tls: {text}")
}
