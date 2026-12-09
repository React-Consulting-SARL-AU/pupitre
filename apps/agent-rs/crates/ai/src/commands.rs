use std::sync::Arc;

use i18n::t;
use modules::{Engine, refusal};
use protocol::Server;
use serde::Deserialize;

use crate::t3code;

/// `kind` is held to the contract before the handler runs, and T3 Code is the only one it names.
#[derive(Deserialize)]
struct PairParams {
    label: String,
}

/// Inspect, not Command: minting a pairing token changes no configuration, so it neither waits on nor blocks an installation.
pub fn register_commands(server: &mut Server, engine: Arc<Engine>) {
    server.register("agent.pair", move |_, raw| {
        let params: PairParams = gocompat::json::unmarshal(raw.as_bytes())
            .map_err(|error| protocol::Error::bad_request(t!("command.params.unreadable", error.to_string())))?;

        engine.inspect(t3code::ID, |ctx| t3code::pair(ctx, &params.label)).map_err(refusal)
    });
}
