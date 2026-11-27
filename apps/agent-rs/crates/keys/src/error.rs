use std::fmt;

/// Go's sentinel errors of the keys package, matched as errors.Is matches them and worded as Go words them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    KeyRefused,
    ApprovalShape,
    ApprovalServer,
    ApprovalKey,
    ApprovalUser,
    ApprovalExpired,
    ApprovalEarly,
    ApprovalSigner,
    ApprovalSignerKey,
    ApprovalAfterwards,
    SignatureUnreadable,
    SignatureNamespace,
    SignatureHash,
    SignatureInvalid,
    KeyUnsupported,
}

impl Error {
    fn text(self) -> &'static str {
        match self {
            Error::KeyRefused => "the key is not a bare ed25519 or ecdsa key",
            Error::ApprovalShape => "the approval is not the shape the contract fixes",
            Error::ApprovalServer => "the approval names another server",
            Error::ApprovalKey => "the approval names another key",
            Error::ApprovalUser => "the approval names another user",
            Error::ApprovalExpired => "the approval is too old",
            Error::ApprovalEarly => "the approval is dated in the future",
            Error::ApprovalSigner => "the approval is signed by a key this server does not trust",
            Error::ApprovalSignerKey => "the signature carries another key than the signer it names",
            Error::ApprovalAfterwards => "the key was removed after the approval was issued",
            Error::SignatureUnreadable => "unreadable SSH signature",
            Error::SignatureNamespace => "the signature was made for another namespace",
            Error::SignatureHash => "the signature uses a hash the agent does not accept",
            Error::SignatureInvalid => "the signature does not verify",
            Error::KeyUnsupported => "the key type is refused",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text())
    }
}

impl std::error::Error for Error {}

/// The errors ParseLine words for an authorized_keys line it cannot read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineError {
    Incomplete,
    UnknownType,
    BodyMismatch,
}

impl fmt::Display for LineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            LineError::Incomplete => "a type and a key are expected",
            LineError::UnknownType => "unknown key type",
            LineError::BodyMismatch => "unreadable key: the body does not match its type",
        })
    }
}

impl std::error::Error for LineError {}
