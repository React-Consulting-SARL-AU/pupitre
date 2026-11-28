use contract::ErrorCode;
use i18n::t;
use protocol::Error;

pub(crate) fn bad_signature(version: &str) -> Error {
    Error::new(ErrorCode::BadSignature, t!("selfupdate.signature.bad", version)).with_fix(t!("selfupdate.signature.bad.fix"))
}

pub(crate) fn unverifiable(cause: &dyn std::fmt::Display) -> Error {
    Error::new(ErrorCode::BadSignature, t!("selfupdate.signature.unverifiable", cause.to_string()))
        .with_fix(t!("selfupdate.signature.unverifiable.fix"))
}

pub(crate) fn unsigned_refused() -> Error {
    Error::new(ErrorCode::PrivilegeRequired, t!("selfupdate.unsigned.refused")).with_fix(t!("selfupdate.unsigned.refused.fix"))
}

pub(crate) fn corrupted(version: &str, announced: &str, computed: &str) -> Error {
    Error::new(ErrorCode::BadSignature, t!("selfupdate.corrupted", version, computed, announced)).with_fix(t!("selfupdate.corrupted.fix"))
}

pub(crate) fn refused_downgrade(version: &str, floor: &str) -> Error {
    Error::new(ErrorCode::DowngradeRefused, t!("selfupdate.downgrade.refused", version, floor))
        .with_fix(t!("selfupdate.downgrade.refused.fix", floor))
}

pub(crate) fn metadata_failed(version: &str, cause: &platform::Error) -> Error {
    if cause.not_found() || cause.unauthorized() {
        return download_failed(version, cause);
    }

    Error::new(ErrorCode::Internal, t!("selfupdate.metadata.unreadable", version, platform::describe(cause)))
        .with_fix(unreachable_fix(cause))
}

pub(crate) fn download_failed(version: &str, cause: &platform::Error) -> Error {
    if cause.not_found() {
        return Error::new(ErrorCode::BadRequest, t!("selfupdate.version.unpublished", version))
            .with_fix(t!("selfupdate.version.unpublished.fix"));
    }

    if cause.unauthorized() {
        return token_refused(cause);
    }

    Error::new(ErrorCode::Internal, t!("selfupdate.download.failed", platform::describe(cause))).with_fix(unreachable_fix(cause))
}

pub(crate) fn state_failed(cause: &platform::Error) -> Error {
    if cause.unauthorized() {
        return token_refused(cause);
    }

    Error::new(ErrorCode::Internal, t!("selfupdate.state.unreadable", platform::describe(cause)))
        .with_fix(t!("selfupdate.state.unreadable.fix"))
}

fn token_refused(failure: &platform::Error) -> Error {
    Error::new(ErrorCode::LicenseRequired, t!("selfupdate.token.refused", platform::describe(failure)))
        .with_fix(t!("selfupdate.token.refused.fix", failure.console()))
}

fn unreachable_fix(cause: &platform::Error) -> String {
    if platform::down(cause) {
        return t!("platform.down.fix");
    }

    t!("selfupdate.platform.unreachable.fix")
}

pub(crate) fn restart_failed(version: &str, cause: &sys::Error) -> Error {
    Error::new(ErrorCode::Internal, t!("selfupdate.restart.failed", version, cause.to_string()))
        .with_fix(t!("selfupdate.restart.failed.fix"))
}

pub(crate) fn upgrade_busy() -> Error {
    Error::new(ErrorCode::Busy, t!("selfupdate.busy")).with_fix(t!("selfupdate.busy.fix"))
}

pub(crate) fn install_busy() -> Error {
    Error::new(ErrorCode::Busy, t!("selfupdate.install.busy")).with_fix(t!("selfupdate.install.busy.fix"))
}

pub(crate) fn silent(version: &str, restored: &str, cause: &str) -> Error {
    Error::new(ErrorCode::Internal, t!("selfupdate.silent", version, cause, restored)).with_fix(t!("selfupdate.silent.fix"))
}
