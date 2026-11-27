use gocompat::sprintf;
use i18n::t;

use crate::error::{Cause, Error, Failure};

/// The platform error somewhere in a chain, as errors.As finds it.
fn find<'a>(error: &'a (dyn std::error::Error + 'static)) -> Option<&'a Error> {
    let mut current = Some(error);

    while let Some(candidate) = current {
        if let Some(found) = candidate.downcast_ref::<Error>() {
            return Some(found);
        }

        current = candidate.source();
    }

    None
}

/// Leaves the path out: the reader needs to know what failed, not which endpoint was hit.
pub fn describe(error: &(dyn std::error::Error + 'static)) -> String {
    let Some(failure) = find(error) else {
        return error.to_string();
    };

    if let Some(cause) = &failure.cause {
        return describe_cause(cause);
    }

    if !failure.message.is_empty() {
        return sprintf!("%s (%d)", &failure.message, failure.status);
    }

    if failure.down() {
        return t!("platform.down", failure.status);
    }

    t!("platform.answered", failure.status)
}

pub fn down(error: &(dyn std::error::Error + 'static)) -> bool {
    find(error).is_some_and(Error::down)
}

fn describe_cause(cause: &Cause) -> String {
    let failure = match cause {
        Cause::Request { failure, .. } | Cause::Body(failure) => Some(failure),
        _ => None,
    };

    match (cause, failure) {
        (_, Some(Failure::Dns { name })) => t!("platform.unresolved", name),
        (_, Some(Failure::Timeout { .. } | Failure::DialTimeout { .. })) => t!("platform.timeout"),
        (_, Some(Failure::Refused { .. })) => t!("platform.connection.refused"),
        (_, Some(Failure::Certificate(verdict))) => t!("platform.certificate", verdict),
        (_, Some(Failure::TooManyRedirects)) => t!("platform.redirects"),
        (Cause::NoToken, _) => t!("platform.token.none"),
        (Cause::UnreadableAnswer | Cause::OversizedAnswer(_), _) => t!("platform.answer.unreadable"),
        (Cause::IncompleteAnswer(_), _) => t!("platform.answer.incomplete"),
        _ => t!("platform.unreachable", cause.to_string()),
    }
}
