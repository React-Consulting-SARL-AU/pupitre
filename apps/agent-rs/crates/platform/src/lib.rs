use std::time::Duration;

mod client;
mod describe;
mod error;
mod proxy;
mod token;
mod transport;
mod url;

pub use client::{Client, Enrollment, Heartbeat, ReleaseInfo, State};
pub use describe::{describe, down};
pub use error::{CODE_INVALID_SERVER_TOKEN, Cause, Error, Failure, StoreError};
pub use token::{
    enrolled, forget_server_id, load_base_url, load_server_id, load_token, located, save_base_url, save_server_id, save_token, stored,
};

pub const DEFAULT_BASE_URL: &str = "https://app.pupitre.studio/api/v1";
pub const DEFAULT_TOKEN_PATH: &str = "/etc/pupitre/server.token";

/// Written at enrolment: heartbeat, license and keys later run with no one else to ask.
pub const DEFAULT_BASE_URL_PATH: &str = "/etc/pupitre/platform.url";

/// Also the prefix of this server's backups in the client's bucket.
pub const DEFAULT_SERVER_ID_PATH: &str = "/etc/pupitre/server.id";

pub const DEFAULT_MAX_BYTES: u64 = 128 << 20;
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Two exchanges must fit under the app's command timeout, so the agent answers before the app gives up.
pub const DEFAULT_CONTROL_TIMEOUT: Duration = Duration::from_secs(20);

/// Falls back to the shared default so a refusal always names a console the client can open.
pub fn console(base_url: &str) -> String {
    origin(base_url).or_else(|| origin(DEFAULT_BASE_URL)).unwrap_or_default()
}

/// scheme://host of a URL, as url.Parse reads them; None without either.
fn origin(url: &str) -> Option<String> {
    let address = url::parse(url)?;

    Some(format!("{}://{}", address.scheme, address.host))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_console_is_the_origin_of_the_platform() {
        assert_eq!(console(""), "https://app.pupitre.studio");
        assert_eq!(console("https://staging.example.com:8443/api/v1"), "https://staging.example.com:8443");
        assert_eq!(console("not a url"), "https://app.pupitre.studio");
        assert_eq!(console("https://user:pw@host.test/x"), "https://host.test");
    }
}
