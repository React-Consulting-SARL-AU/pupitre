use std::{fmt, io};

use crate::xml::Element;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Other,
    Unreachable,
    NoBucket,
    NoKey,
    Denied,
    BadKey,
    BadSecret,
    Skewed,
    WrongRegion,
}

pub type Cause = Box<dyn std::error::Error + Send + Sync>;

/// A refusal of the bucket, or a call that never got a status back when `cause` is set and `status` is zero.
#[derive(Debug, Default)]
pub struct Error {
    pub op: &'static str,
    pub status: u16,
    pub code: String,
    pub message: String,
    pub region: String,
    pub cause: Option<Cause>,
}

impl Error {
    pub(crate) fn cause(op: &'static str, cause: impl Into<Cause>) -> Error {
        Error { op, cause: Some(cause.into()), ..Error::default() }
    }

    pub fn kind(&self) -> Kind {
        if self.cause.is_some() && self.status == 0 {
            return Kind::Unreachable;
        }

        match self.code.as_str() {
            "NoSuchBucket" => Kind::NoBucket,
            "NoSuchKey" | "NoSuchUpload" => Kind::NoKey,
            "InvalidAccessKeyId" => Kind::BadKey,
            "SignatureDoesNotMatch" => Kind::BadSecret,
            "RequestTimeTooSkewed" => Kind::Skewed,
            "PermanentRedirect" | "AuthorizationHeaderMalformed" | "IllegalLocationConstraintException" => Kind::WrongRegion,
            "AccessDenied" | "AllAccessDisabled" | "Forbidden" => Kind::Denied,
            _ => Kind::Other,
        }
    }

    pub(crate) fn transient(&self) -> bool {
        if self.status == 0 {
            return true;
        }

        matches!(self.code.as_str(), "SlowDown" | "RequestTimeout" | "InternalError" | "ServiceUnavailable")
            || self.status >= 500
            || self.status == 429
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.cause, self.message.is_empty()) {
            (Some(cause), _) => write!(f, "{}: {cause}", self.op),
            (None, false) => write!(f, "{}: {} ({}): {}", self.op, self.code, self.status, self.message),
            (None, true) => write!(f, "{}: {} ({})", self.op, self.code, self.status),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.cause.as_deref().map(|cause| cause as &(dyn std::error::Error + 'static))
    }
}

/// An upload fails on the bucket, on the stream it reads, or on a stream longer than ten thousand parts.
#[derive(Debug)]
pub enum UploadError {
    Bucket(Error),
    Source(io::Error),
    TooLarge,
}

impl UploadError {
    pub fn kind(&self) -> Kind {
        match self {
            UploadError::Bucket(error) => error.kind(),
            UploadError::Source(_) | UploadError::TooLarge => Kind::Other,
        }
    }
}

impl From<Error> for UploadError {
    fn from(error: Error) -> UploadError {
        UploadError::Bucket(error)
    }
}

impl fmt::Display for UploadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UploadError::Bucket(error) => error.fmt(f),
            UploadError::Source(error) => error.fmt(f),
            UploadError::TooLarge => f.write_str("the object is larger than ten thousand parts"),
        }
    }
}

impl std::error::Error for UploadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            UploadError::Bucket(error) => Some(error),
            UploadError::Source(error) => Some(error),
            UploadError::TooLarge => None,
        }
    }
}

pub(crate) struct Refused<'a> {
    pub(crate) op: &'static str,
    pub(crate) bucket: bool,
    pub(crate) status: u16,
    pub(crate) region: Option<&'a str>,
    pub(crate) body: &'a [u8],
}

/// A HEAD has no body to say why: the status is all there is, and the bucket's region rides on a header.
pub(crate) fn refusal(refused: Refused<'_>) -> Error {
    let mut failure =
        Error { op: refused.op, status: refused.status, region: refused.region.unwrap_or_default().to_string(), ..Error::default() };

    if !refused.body.trim_ascii().is_empty()
        && let Ok(parsed) = Element::parse(refused.body)
    {
        failure.code = parsed.text_of("Code");
        failure.message = parsed.text_of("Message");

        let region = parsed.text_of("Region");
        if !region.is_empty() {
            failure.region = region;
        }
    }

    if failure.code.is_empty() {
        failure.code = code_of(refused.bucket, refused.status);
    }

    failure
}

fn code_of(bucket: bool, status: u16) -> String {
    match status {
        404 if bucket => "NoSuchBucket".into(),
        404 => "NoSuchKey".into(),
        403 => "AccessDenied".into(),
        301 => "PermanentRedirect".into(),
        _ => status_text(status).into(),
    }
}

/// Go's http.StatusText for the statuses a bucket answers with.
fn status_text(status: u16) -> &'static str {
    match status {
        300 => "Multiple Choices",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        411 => "Length Required",
        412 => "Precondition Failed",
        413 => "Request Entity Too Large",
        414 => "Request URI Too Long",
        415 => "Unsupported Media Type",
        416 => "Requested Range Not Satisfiable",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "",
    }
}

/// A completion or a copy can fail after the 200 headers have left, so the error rides in the body.
pub(crate) fn embedded(op: &'static str, body: &[u8]) -> Option<Error> {
    let parsed = Element::parse(body).ok()?;

    if parsed.name != "Error" {
        return None;
    }

    Some(Error { op, status: 200, code: parsed.text_of("Code"), message: parsed.text_of("Message"), ..Error::default() })
}
