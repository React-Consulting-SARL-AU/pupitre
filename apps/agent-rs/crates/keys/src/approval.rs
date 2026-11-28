use std::sync::LazyLock;

use contract::{KEY_APPROVAL_RULES, KeyApproval};
use regex::Regex;
use time::macros::format_description;
use time::{Duration, OffsetDateTime, PrimitiveDateTime};

use crate::authorized::Key;
use crate::encoding;
use crate::error::Error;
use crate::sshsig::{APPROVAL_HEADER, APPROVAL_NAMESPACE, parse_public_key, parse_signature};

static APPROVED_KEY: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(&KEY_APPROVAL_RULES.key_pattern));
static SERVER_ID: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(&KEY_APPROVAL_RULES.server_id_pattern));

/// Only a platform-drawn id may become a file name, a bucket prefix or a signed field.
pub fn valid_server_id(id: &str) -> bool {
    SERVER_ID.is_match(id)
}

impl Key {
    pub fn bare(&self) -> String {
        format!("{} {}", self.key_type, self.blob)
    }
}

pub fn parse_approved(line: &str) -> Result<Key, Error> {
    if !APPROVED_KEY.is_match(line) {
        return Err(Error::KeyRefused);
    }

    let (key_type, body) = line.split_once(' ').unwrap_or((line, ""));

    let blob = encoding::decode_strict(body).ok_or(Error::KeyRefused)?;
    match parse_public_key(&blob) {
        Ok(parsed) if parsed.key_type == key_type => Ok(Key { key_type: key_type.to_string(), blob: body.to_string(), ..Key::default() }),
        _ => Err(Error::KeyRefused),
    }
}

/// The exact bytes a device signs: five lines, each ended by a line feed.
pub fn approval_message(approval: &KeyApproval) -> Vec<u8> {
    [
        APPROVAL_HEADER.to_string(),
        format!("server_id:{}", approval.server_id),
        format!("public_key:{}", approval.public_key),
        format!("user_id:{}", approval.user_id),
        format!("issued_at:{}", approval.issued_at),
        String::new(),
    ]
    .join("\n")
    .into_bytes()
}

/// When a fingerprint was last removed from the trust, if it was.
pub type Removed<'a> = &'a dyn Fn(&str) -> Option<OffsetDateTime>;

pub struct Verifier<'a> {
    pub server_id: String,
    pub trusted: Vec<Key>,
    pub removed: Option<Removed<'a>>,
    pub now: OffsetDateTime,
}

impl Verifier<'_> {
    pub fn admits(&self, key: &Key, user_id: &str, approval: &KeyApproval) -> Result<(), Error> {
        if contract::validate_value("KeyApproval", approval).is_err() {
            return Err(Error::ApprovalShape);
        }

        if !valid_server_id(&self.server_id) || approval.server_id != self.server_id {
            return Err(Error::ApprovalServer);
        }

        if approval.public_key != key.bare() {
            return Err(Error::ApprovalKey);
        }

        if approval.user_id != user_id {
            return Err(Error::ApprovalUser);
        }

        let issued = self.dated(&approval.issued_at)?;
        let signer = self.signer(&approval.signer).ok_or(Error::ApprovalSigner)?;
        let envelope = parse_signature(&approval.signature)?;

        if envelope.public_key != signer {
            return Err(Error::ApprovalSignerKey);
        }

        envelope.verify(APPROVAL_NAMESPACE, &approval_message(approval))?;

        if let Some(removed) = self.removed.and_then(|removed| removed(&key.fingerprint()))
            && issued <= removed
        {
            return Err(Error::ApprovalAfterwards);
        }

        Ok(())
    }

    fn dated(&self, issued_at: &str) -> Result<OffsetDateTime, Error> {
        let issued = PrimitiveDateTime::parse(issued_at, format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]Z"))
            .map_err(|_| Error::ApprovalShape)?
            .assume_utc();

        if self.now - issued > Duration::seconds(KEY_APPROVAL_RULES.max_age_seconds) {
            return Err(Error::ApprovalExpired);
        }

        if issued - self.now > Duration::seconds(KEY_APPROVAL_RULES.future_skew_seconds) {
            return Err(Error::ApprovalEarly);
        }

        Ok(issued)
    }

    /// The first trusted key with that fingerprint decides, even when its body cannot be decoded.
    fn signer(&self, fingerprint: &str) -> Option<Vec<u8>> {
        let trusted = self.trusted.iter().find(|trusted| trusted.fingerprint() == fingerprint)?;

        encoding::decode(&trusted.blob)
    }
}
