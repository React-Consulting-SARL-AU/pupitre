use agent_client::{CallError, Refusal};
use gpui::{App, ElementId, SharedString};
use platform::{AccountError, PlatformError};
use ui::ErrorNotice;

use crate::i18n::{Strings, fill, t};

/// A refusal where it happened: the sentence and the `fix` as the agent wrote it; the caller adds the retry.
pub fn refused(id: impl Into<ElementId>, error: &CallError, cx: &App) -> ErrorNotice {
    let (message, fix) = said(t(cx), error);

    ErrorNotice::new(id, message).fix(fix)
}

/// The platform's and the account's refusals, in the reader's language; the console's own words as it wrote them.
pub fn account_said(strings: &Strings, error: &AccountError) -> (String, Option<String>) {
    let words = &strings.account;
    let line = |message: &str, fix: Option<&str>| (message.to_owned(), fix.map(str::to_owned));

    match error {
        AccountError::SignedOut => {
            line(words.refused_signed_out, Some(words.refused_signed_out_fix))
        }
        AccountError::Suspended { support } => (
            words.refused_suspended.to_owned(),
            Some(fill(words.refused_suspended_fix, &[("support", support)])),
        ),
        AccountError::Unlicensed {
            used,
            free,
            support,
        } => {
            let (used, free) = (used.to_string(), free.to_string());

            (
                fill(
                    words.refused_unlicensed,
                    &[("used", &used), ("free", &free)],
                ),
                Some(fill(
                    words.refused_unlicensed_fix,
                    &[("free", &free), ("support", support)],
                )),
            )
        }
        AccountError::Stale { console } => (
            words.refused_stale.to_owned(),
            Some(fill(words.refused_stale_fix, &[("console", console)])),
        ),
        AccountError::Required { console } => (
            words.refused_required.to_owned(),
            Some(fill(words.refused_required_fix, &[("console", console)])),
        ),
        AccountError::Cancelled => line(words.refused_cancelled, None),
        AccountError::Denied => line(words.refused_denied, Some(words.refused_denied_fix)),
        AccountError::Expired => line(words.refused_expired, Some(words.refused_expired_fix)),
        AccountError::NoSession { console } => (
            words.refused_no_session.to_owned(),
            Some(fill(words.refused_no_session_fix, &[("console", console)])),
        ),
        AccountError::Reauthenticate | AccountError::DeviceKey(_) => (
            error.to_string(),
            Some(words.refused_platform_fix.to_owned()),
        ),
        AccountError::OwnDevice => {
            line(words.refused_own_device, Some(words.refused_own_device_fix))
        }
        AccountError::Platform(failure) => platform_said(strings, failure),
    }
}

fn platform_said(strings: &Strings, error: &PlatformError) -> (String, Option<String>) {
    let words = &strings.account;

    match error {
        PlatformError::Offline { reason, local } => (
            fill(words.refused_offline, &[("reason", reason)]),
            Some(
                if *local {
                    words.refused_offline_local_fix
                } else {
                    words.refused_offline_fix
                }
                .to_owned(),
            ),
        ),
        PlatformError::Refused { message, fix, .. } => (
            message.clone(),
            Some(
                fix.clone()
                    .unwrap_or_else(|| words.refused_platform_fix.to_owned()),
            ),
        ),
        PlatformError::ConsentRequired { console } => (
            words.refused_consent.to_owned(),
            Some(fill(words.refused_consent_fix, &[("console", console)])),
        ),
        PlatformError::Unreadable { path } => (
            fill(words.refused_unreadable, &[("path", path)]),
            Some(words.refused_unreadable_fix.to_owned()),
        ),
        PlatformError::DeviceFlow { message, .. } => {
            (message.clone(), Some(words.refused_platform_fix.to_owned()))
        }
        PlatformError::Unpublished { .. } | PlatformError::Storage { .. } => (
            error.to_string(),
            Some(words.refused_unreadable_fix.to_owned()),
        ),
    }
}

/// What failed and what repairs it: the agent's own words as it wrote them, this side's in the reader's language.
pub fn said(strings: &Strings, error: &CallError) -> (SharedString, Option<SharedString>) {
    let words = &strings.refusals;

    let (message, fix): (String, Option<&str>) = match error {
        CallError::Agent(error) => {
            return (
                error.message.clone().into(),
                error.fix.clone().map(Into::into),
            );
        }
        CallError::Shape { cmd, .. } => (
            fill(words.agent_shape, &[("cmd", cmd)]),
            Some(words.agent_shape_fix),
        ),
        CallError::Refused(refusal) => match refusal {
            Refusal::Dropped { detail } if detail.is_empty() => (
                words.agent_dropped.to_owned(),
                Some(words.agent_dropped_fix),
            ),
            Refusal::Dropped { detail } => (
                fill(words.agent_dropped_detail, &[("detail", detail)]),
                Some(words.agent_dropped_fix),
            ),
            Refusal::Timeout { cmd, after } => (
                fill(
                    words.command_timeout,
                    &[("cmd", cmd), ("seconds", &after.as_secs().to_string())],
                ),
                Some(words.command_timeout_fix),
            ),
            Refusal::Cancelled { cmd } => (fill(words.command_cancelled, &[("cmd", cmd)]), None),
            Refusal::Unopened => (
                words.channel_unopened.to_owned(),
                Some(words.channel_unopened_fix),
            ),
            Refusal::Flooded { limit_mib } => (
                fill(words.channel_flooded, &[("limit", &limit_mib.to_string())]),
                Some(words.channel_flooded_fix),
            ),
            Refusal::Missing { cmd, agent } => (
                fill(words.capability_missing, &[("cmd", cmd), ("agent", agent)]),
                None,
            ),
            Refusal::Closed => (
                words.channel_closed.to_owned(),
                Some(words.channel_closed_fix),
            ),
            Refusal::UnknownServer => (
                words.server_unknown.to_owned(),
                Some(words.server_unknown_fix),
            ),
            Refusal::SudoRefused { held: true } => {
                (words.sudo_refused.to_owned(), Some(words.sudo_refused_fix))
            }
            Refusal::SudoRefused { held: false } => {
                (words.sudo_absent.to_owned(), Some(words.sudo_absent_fix))
            }
        },
    };

    (message.into(), fix.map(SharedString::new_static))
}
