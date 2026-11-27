use contract::ErrorCode;
use gocompat::json::nullable;
use i18n::t;
use protocol::Server;
use serde::Deserialize;

use crate::{Error, Options, Request, Upgrader};

#[derive(Default, Deserialize)]
#[serde(default)]
struct UpgradeParams {
    #[serde(deserialize_with = "nullable")]
    version: String,
    #[serde(deserialize_with = "nullable")]
    signature: String,
    #[serde(deserialize_with = "nullable")]
    allow_downgrade: bool,
}

pub fn register_commands(server: &mut Server, options: Options) {
    server.register("agent.upgrade", move |_, raw| {
        let params: UpgradeParams = gocompat::json::unmarshal(raw.as_bytes())
            .map_err(|error| protocol::Error::new(ErrorCode::BadRequest, t!("selfupdate.params.unreadable", error.to_string())))?;

        let request = Request { version: params.version, signature: params.signature, allow_downgrade: params.allow_downgrade };

        Upgrader::new(options.clone()).upgrade(&request).map_err(Error::into_protocol)
    });
}
