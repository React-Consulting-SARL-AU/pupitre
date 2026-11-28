use std::fmt;

use gocompat::sprintf;

pub const CODE_INVALID_SERVER_TOKEN: &str = "invalid_server_token";

const NOT_FOUND: u16 = 404;
const UNAUTHORIZED: u16 = 401;
const FORBIDDEN: u16 = 403;
const INTERNAL_SERVER_ERROR: u16 = 500;

/// *platform.Error: a call that failed, with the platform's own refusal when it gave one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Error {
    pub path: String,
    pub status: u16,
    pub code: String,
    pub message: String,
    pub cause: Option<Box<Cause>>,
    pub(crate) base: String,
}

/// What failed before the platform could refuse, worded as Go's wrapped error reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cause {
    NoToken,
    UnreadableAnswer,
    /// ErrIncompleteAnswer with what was missing.
    IncompleteAnswer(&'static str),
    /// ErrOversizedAnswer with the cap that was passed.
    OversizedAnswer(i64),
    /// The base address itself, refused before any call.
    Address(String),
    /// *url.Error: the method, the address and what the transport met.
    Request {
        op: String,
        url: String,
        failure: Failure,
    },
    /// The answer's body broke off once the status was read.
    Body(Failure),
}

/// The transport's own failures, each worded as net/http words it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Canceled,
    Timeout {
        reading_body: bool,
    },
    DialTimeout {
        address: String,
    },
    Dns {
        name: String,
    },
    Refused {
        address: String,
    },
    /// The x509 verdict, as tls.CertificateVerificationError.Err prints it.
    Certificate(String),
    TooManyRedirects,
    Other(String),
}

impl Error {
    pub(crate) fn caused(path: &str, cause: Cause) -> Error {
        Error { path: path.to_string(), cause: Some(Box::new(cause)), ..Error::default() }
    }

    pub fn console(&self) -> String {
        crate::console(&self.base)
    }

    pub fn not_found(&self) -> bool {
        self.status == NOT_FOUND
    }

    pub fn unauthorized(&self) -> bool {
        self.status == UNAUTHORIZED || self.status == FORBIDDEN
    }

    pub fn revoked(&self) -> bool {
        self.status == UNAUTHORIZED && self.code == CODE_INVALID_SERVER_TOKEN
    }

    /// A 5xx: the edge answering without the platform behind it, as during a deploy.
    pub fn down(&self) -> bool {
        self.cause.is_none() && self.status >= INTERNAL_SERVER_ERROR
    }

    /// errors.Is(err, context.Canceled).
    pub fn canceled(&self) -> bool {
        matches!(self.cause.as_deref(), Some(Cause::Request { failure: Failure::Canceled, .. } | Cause::Body(Failure::Canceled)))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(cause) = &self.cause {
            return f.write_str(&sprintf!("%s : %s", &self.path, cause.to_string()));
        }

        if !self.message.is_empty() {
            return f.write_str(&sprintf!("%s : %s (%d)", &self.path, &self.message, self.status));
        }

        f.write_str(&sprintf!("%s : the platform answered %d", &self.path, self.status))
    }
}

impl std::error::Error for Error {}

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Cause::NoToken => f.write_str("no server token: this server is not enrolled"),
            Cause::UnreadableAnswer => f.write_str("unreadable answer"),
            Cause::IncompleteAnswer(missing) => write!(f, "incomplete answer: {missing}"),
            Cause::OversizedAnswer(limit) => f.write_str(&sprintf!("answer beyond the cap of %d bytes", *limit)),
            Cause::Address(text) => f.write_str(text),
            Cause::Request { op, url, failure } => f.write_str(&sprintf!("%s %q: %s", op, url, failure.to_string())),
            Cause::Body(failure) => failure.fmt(f),
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Canceled => f.write_str("context canceled"),
            Failure::Timeout { reading_body: false } => {
                f.write_str("context deadline exceeded (Client.Timeout exceeded while awaiting headers)")
            }
            Failure::Timeout { reading_body: true } => {
                f.write_str("context deadline exceeded (Client.Timeout or context cancellation while reading body)")
            }
            Failure::DialTimeout { address } => write!(f, "dial tcp {address}: i/o timeout"),
            Failure::Dns { name } => write!(f, "dial tcp: lookup {name}: no such host"),
            Failure::Refused { address } => write!(f, "dial tcp {address}: connect: connection refused"),
            Failure::Certificate(verdict) => write!(f, "tls: failed to verify certificate: {verdict}"),
            Failure::TooManyRedirects => f.write_str("too many redirects"),
            Failure::Other(text) => f.write_str(text),
        }
    }
}

/// The token, address and server id files: errors that never reached the network.
#[derive(Debug)]
pub enum StoreError {
    NoToken,
    EmptyToken,
    ServerIdInvalid,
    ServerIdChanged,
    Sys(sys::Error),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::NoToken => Cause::NoToken.fmt(f),
            StoreError::EmptyToken => f.write_str("empty server token"),
            StoreError::ServerIdInvalid => f.write_str("the platform named this server with an identifier outside the contract"),
            StoreError::ServerIdChanged => f.write_str("the platform named this server otherwise than the identifier already kept"),
            StoreError::Sys(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<sys::Error> for StoreError {
    fn from(error: sys::Error) -> StoreError {
        StoreError::Sys(error)
    }
}
