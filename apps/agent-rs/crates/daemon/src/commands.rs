use std::sync::Arc;

use contract::{ErrorCode, License};
use gocompat::context::Context as Channel;
use gocompat::json::is_zero;
use i18n::t;
use protocol::Server;
use serde::{Deserialize, Serialize};

use crate::{Daemon, Error, Options};

#[derive(Serialize)]
struct AuthorizedKey {
    fingerprint: String,
    #[serde(skip_serializing_if = "is_zero")]
    comment: String,
    signer: bool,
}

#[derive(Serialize)]
struct KeysResult {
    keys: Vec<AuthorizedKey>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pending: Vec<String>,
    #[serde(skip_serializing_if = "is_zero")]
    synced_at: String,
}

#[derive(Serialize)]
struct PlatformSyncResult {
    synced_at: String,
    #[serde(skip_serializing_if = "is_zero")]
    heartbeat_at: String,
}

#[derive(Serialize)]
struct EnrollResult {
    enrolled: bool,
    license: License,
    #[serde(skip_serializing_if = "is_zero")]
    synced_at: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct EnrollParams {
    platform_url: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct TrustParams {
    public_key: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct EnrollSecrets {
    enrollment_token: String,
}

pub fn register_commands(server: &mut Server, options: Options) {
    let agent = Arc::new(Daemon::new(options));

    let shared = agent.clone();
    server.register("keys.list", move |_, _| Ok::<_, protocol::Error>(shared.listed()));

    let shared = agent.clone();
    server.register("enroll", move |ctx, raw| {
        let params: EnrollParams = params(raw)?;
        let token = enrollment_token(ctx.secrets.as_deref())?;
        let background = Channel::background();

        shared.enroll(&background, &token, &params.platform_url).map_err(|error| enroll_failed(&error))?;

        let mut result = EnrollResult { enrolled: true, license: License::Restricted, synced_at: String::new() };

        // The exchange alone enrols: a failed first read is retried by the daemon, never undone.
        if let Ok(synced) = shared.sync_at(&background, &params.platform_url) {
            result.license = synced.license;
            result.synced_at = gocompat::time::rfc3339(synced.synced_at);
        }

        Ok(result)
    });

    let shared = agent.clone();
    server.register("keys.sync", move |_, _| {
        shared.sync(&Channel::background()).map_err(|error| sync_failed(&error))?;

        Ok(shared.listed())
    });

    let shared = agent.clone();
    server.register("keys.trust", move |_, raw| {
        let params: TrustParams = params(raw)?;

        shared.trust(&params.public_key).map_err(|error| trust_failed(&error))?;

        Ok(shared.listed())
    });

    server.register("platform.sync", move |_, _| {
        let background = Channel::background();
        let (synced, _) = agent.read(&background, "").map_err(|error| sync_failed(&error))?;

        let mut result = PlatformSyncResult { synced_at: gocompat::time::rfc3339(synced.synced_at), heartbeat_at: String::new() };

        // A failed beat is not the command's failure: the state was read and the daemon beats again.
        if agent.beat(&background).is_ok() {
            result.heartbeat_at = gocompat::time::rfc3339((agent.options.now)());
        }

        Ok(result)
    });
}

impl Daemon {
    fn listed(&self) -> KeysResult {
        let trusted = self.signers();

        let keys = self
            .keys()
            .iter()
            .map(|key| {
                let fingerprint = key.fingerprint();
                let signer = trusted.contains(&fingerprint);

                AuthorizedKey { fingerprint, comment: key.comment.clone(), signer }
            })
            .collect();

        let (pending, known) = self.last_pending();
        let synced_at = self.synced_at();

        KeysResult {
            keys,
            pending: if known { pending } else { Vec::new() },
            synced_at: if synced_at == gocompat::time::ZERO { String::new() } else { gocompat::time::rfc3339(synced_at) },
        }
    }
}

fn params<T: for<'de> Deserialize<'de>>(raw: &str) -> Result<T, protocol::Error> {
    gocompat::json::unmarshal(raw.as_bytes())
        .map_err(|error| protocol::Error::bad_request(t!("command.params.unreadable", error.to_string())))
}

fn trust_failed(cause: &Error) -> protocol::Error {
    match cause {
        Error::Keys(keys::Error::KeyRefused) => {
            protocol::Error::bad_request(t!("keys.trust.refused")).with_fix(t!("keys.trust.refused.fix"))
        }
        Error::NotRoot => protocol::Error::bad_request(t!("keys.trust.root")).with_fix(t!("keys.trust.root.fix")),
        _ => protocol::Error::new(ErrorCode::Internal, t!("keys.trust.failed", cause.to_string())).with_fix(t!("keys.trust.failed.fix")),
    }
}

/// Read from the secret line only, never from params: it is a secret like an install password.
fn enrollment_token(line: Option<&str>) -> Result<String, protocol::Error> {
    let raw = line.unwrap_or_default().as_bytes();

    let checked = contract::decode(raw).and_then(|value| contract::validate("EnrollSecrets", &value).map_err(|error| error.to_string()));
    if let Err(reason) = checked {
        return Err(protocol::Error::bad_request(t!("secrets.invalid", reason)).with_fix(t!("daemon.enroll.token.fix")));
    }

    gocompat::json::unmarshal::<EnrollSecrets>(raw)
        .map(|secrets| secrets.enrollment_token)
        .map_err(|error| protocol::Error::new(ErrorCode::Internal, t!("secrets.unreadable", error.to_string())))
}

fn enroll_failed(cause: &Error) -> protocol::Error {
    if cause.platform().is_some_and(platform::Error::unauthorized) {
        return protocol::Error::new(ErrorCode::LicenseRequired, t!("daemon.enroll.refused", platform::describe(cause)))
            .with_fix(t!("daemon.enroll.refused.fix"));
    }

    let failed = protocol::Error::new(ErrorCode::Internal, t!("daemon.enroll.failed", platform::describe(cause)));
    if platform::down(cause) {
        return failed.with_fix(t!("platform.down.fix"));
    }

    failed.with_fix(t!("daemon.enroll.failed.fix"))
}

fn sync_failed(cause: &Error) -> protocol::Error {
    if cause.no_token() {
        return protocol::Error::bad_request(cause.to_string()).with_fix(t!("daemon.token.missing.fix"));
    }

    if let Some(failure) = cause.platform().filter(|failure| failure.unauthorized()) {
        return protocol::Error::new(ErrorCode::LicenseRequired, t!("daemon.token.refused", platform::describe(cause)))
            .with_fix(t!("daemon.token.refused.fix", failure.console()));
    }

    let failed = protocol::Error::new(ErrorCode::Internal, t!("daemon.keys.failed", platform::describe(cause)));
    if platform::down(cause) {
        return failed.with_fix(t!("platform.down.fix"));
    }

    failed.with_fix(t!("daemon.keys.failed.fix"))
}
