use agent_client::CallError;
use gpui::{App, ElementId};
use platform::{AccountError, ProbeRefusal};
use ui::ErrorNotice;

use crate::i18n::{Strings, fill, t};
use crate::views::backups::connect::PASSPHRASE_MIN;
use crate::views::scaffold::{account_said, said};

/// Every refusal a backups gesture can meet: the agent's, the console's, the bucket's, and this computer's own.
#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    Call(CallError),
    Account(AccountError),
    Probe(ProbeRefusal),
    Field(&'static str),
    SecretNone,
    PassphraseShort,
    PassphraseNone,
    PassphraseWrong,
    PassphraseNeeded,
    Unknown(String),
    Unenrolled,
    PartsNone,
    InstallFailed(Vec<String>),
    ConnectionAbsent,
    /// The keychain or the connection file refused; its own sentence.
    Kept(String),
}

impl From<CallError> for Problem {
    fn from(error: CallError) -> Self {
        Self::Call(error)
    }
}

impl From<AccountError> for Problem {
    fn from(error: AccountError) -> Self {
        Self::Account(error)
    }
}

impl From<ProbeRefusal> for Problem {
    fn from(refusal: ProbeRefusal) -> Self {
        Self::Probe(refusal)
    }
}

/// What failed and what repairs it, in the reader's language; the agent's and the console's words as they wrote them.
pub fn worded(strings: &Strings, problem: &Problem) -> (String, Option<String>) {
    let words = &strings.backups;
    let line = |message: &str, fix: &str| (message.to_owned(), Some(fix.to_owned()));

    match problem {
        Problem::Call(error) => {
            let (message, fix) = said(strings, error);

            (message.to_string(), fix.map(|fix| fix.to_string()))
        }
        Problem::Account(error) => account_said(strings, error),
        Problem::Probe(refusal) => probe_worded(strings, refusal),
        Problem::Field(field) => (
            fill(words.refusal_field, &[("field", field)]),
            Some(words.refusal_field_fix.to_owned()),
        ),
        Problem::SecretNone => line(words.refusal_secret_none, words.refusal_secret_none_fix),
        Problem::PassphraseShort => (
            words.refusal_passphrase_short.to_owned(),
            Some(fill(
                words.refusal_passphrase_short_fix,
                &[("min", &PASSPHRASE_MIN.to_string())],
            )),
        ),
        Problem::PassphraseNone => line(
            words.refusal_passphrase_none,
            words.refusal_passphrase_none_fix,
        ),
        Problem::PassphraseWrong => line(
            words.refusal_passphrase_wrong,
            words.refusal_passphrase_wrong_fix,
        ),
        Problem::PassphraseNeeded => line(
            words.refusal_passphrase_needed,
            words.refusal_passphrase_needed_fix,
        ),
        Problem::Unknown(id) => (
            fill(words.refusal_unknown, &[("id", id)]),
            Some(words.refusal_unknown_fix.to_owned()),
        ),
        Problem::Unenrolled => line(words.refusal_unenrolled, words.refusal_unenrolled_fix),
        Problem::PartsNone => line(words.refusal_parts_none, words.refusal_parts_none_fix),
        Problem::InstallFailed(modules) => (
            fill(
                words.refusal_install_failed,
                &[("modules", &modules.join(", "))],
            ),
            Some(words.refusal_install_failed_fix.to_owned()),
        ),
        Problem::ConnectionAbsent => (
            fill(strings.install.connection_absent, &[("kind", "backup")]),
            Some(strings.install.connection_absent_fix.to_owned()),
        ),
        Problem::Kept(reason) => (reason.clone(), None),
    }
}

fn probe_worded(strings: &Strings, refusal: &ProbeRefusal) -> (String, Option<String>) {
    let words = &strings.backups;
    let line = |message: &str, fix: &str| (message.to_owned(), Some(fix.to_owned()));

    match refusal {
        ProbeRefusal::Bucket => line(words.refusal_probe_bucket, words.refusal_probe_bucket_fix),
        ProbeRefusal::Denied => line(words.refusal_probe_denied, words.refusal_probe_denied_fix),
        ProbeRefusal::Delete => line(words.refusal_probe_delete, words.refusal_probe_delete_fix),
        ProbeRefusal::KeyId => line(words.refusal_probe_key_id, words.refusal_probe_key_id_fix),
        ProbeRefusal::Secret => line(words.refusal_probe_secret, words.refusal_probe_secret_fix),
        ProbeRefusal::Clock => line(words.refusal_probe_clock, words.refusal_probe_clock_fix),
        ProbeRefusal::Unreachable { endpoint, reason } => (
            fill(
                words.refusal_probe_unreachable,
                &[("endpoint", endpoint), ("reason", reason)],
            ),
            Some(words.refusal_probe_unreachable_fix.to_owned()),
        ),
        ProbeRefusal::Refused { code } => (
            fill(words.refusal_probe_refused, &[("code", code)]),
            Some(words.refusal_probe_refused_fix.to_owned()),
        ),
    }
}

pub fn notice(id: impl Into<ElementId>, problem: &Problem, cx: &App) -> ErrorNotice {
    let (message, fix) = worded(t(cx), problem);

    ErrorNotice::new(id, message).fix(fix)
}
