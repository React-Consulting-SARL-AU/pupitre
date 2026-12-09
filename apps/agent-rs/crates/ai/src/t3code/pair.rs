use std::time::Duration;

use contract::ErrorCode;
use i18n::t;
use modules::{Context, Module as _, Result, not_installed};
use runtime::shell;
use serde::Serialize;
use sys::{Command, systemd, user};

use super::ID;
use super::module::{CLI, Module, UNIT};

/// Long enough to cross a forward and a confirmation dialog; the token is single-use either way.
const TOKEN_TTL: &str = "5m";

const TIMEOUT: Duration = Duration::from_secs(30);

const URL_LINE: &str = "Pairing URL:";
const EXPIRES_LINE: &str = "Expires:";

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct PairResult {
    pub url: String,
    pub expires_at: String,
}

/// The output carries a one-time token: run quiet, so the journal keeps its size and exit only.
pub fn pair(ctx: &Context, label: &str) -> Result<PairResult> {
    if !Module.check(ctx)?.installed {
        return Err(not_installed(ID, &ctx.manifest().name).into());
    }

    if !systemd::active(ctx, UNIT) {
        return Err(protocol::Error::bad_request(t!("modules.t3code.pair.stopped")).with_fix(t!("modules.t3code.pair.stopped.fix")).into());
    }

    let command = Command {
        user: shell::USER.into(),
        dir: shell::HOME.into(),
        env: user::environment(shell::USER),
        timeout: Some(TIMEOUT),
        ..Command::new(&[CLI.path().as_str(), "pair", "--ttl", TOKEN_TTL, "--label", label])
    };

    let out = modules::quiet(ctx, command).map_err(|error| {
        let said = error.output().map(|out| first_line(&out.stderr)).unwrap_or_default();

        protocol::Error::new(ErrorCode::Internal, t!("modules.t3code.pair.failed", said))
    })?;

    read_pairing(&format!("{}\n{}", out.stdout, out.stderr))
        .ok_or_else(|| protocol::Error::new(ErrorCode::Internal, t!("modules.t3code.pair.unreadable")).into())
}

/// Only an address on the server's loopback with its token is taken: the app opens nothing else.
pub(super) fn read_pairing(output: &str) -> Option<PairResult> {
    let value_of = |prefix: &str| output.lines().find_map(|line| line.trim().strip_prefix(prefix)).map(|rest| rest.trim().to_string());

    let url = value_of(URL_LINE).filter(|url| url.starts_with("http://127.0.0.1:") && url.contains("/pair#token="))?;
    let expires_at = value_of(EXPIRES_LINE).filter(|at| !at.is_empty())?;

    Some(PairResult { url, expires_at })
}

fn first_line(text: &str) -> String {
    text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default().to_string()
}
