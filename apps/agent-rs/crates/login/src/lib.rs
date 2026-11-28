use std::time::Duration;

use contract::{Login, LoginState};
use runtime::shell;
use sys::{Command, Output, user};

/// The check reaches the provider; service.status must answer within it, signed in or not.
pub const TIMEOUT: Duration = Duration::from_secs(20);

/// The CLI's own check (gh auth status…) is the only judge: never read a credential file to guess.
pub fn ask<S: AsRef<str>>(ctx: &dyn sys::Context, env: &[String], argv: &[S]) -> sys::Result<Output> {
    let mut environment = user::environment(shell::USER);
    environment.extend_from_slice(env);

    modules::quiet(
        ctx,
        Command { user: shell::USER.into(), dir: shell::HOME.into(), env: environment, timeout: Some(TIMEOUT), ..Command::new(argv) },
    )
}

pub fn signed_in(account: &str) -> Option<Login> {
    Some(Login { state: LoginState::SignedIn, account: account.into(), ..Login::default() })
}

pub fn signed_out(fix: &str) -> Option<Login> {
    Some(Login { state: LoginState::SignedOut, fix: fix.into(), ..Login::default() })
}

pub fn unknown(fix: &str) -> Option<Login> {
    Some(Login { state: LoginState::Unknown, fix: fix.into(), ..Login::default() })
}

#[cfg(test)]
mod tests;
