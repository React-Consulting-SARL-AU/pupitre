use std::sync::Arc;

use i18n::t;
use modules::{Engine, emitter, refusal};
use protocol::Server;
use serde::Deserialize;

use super::ID;
use super::harden::harden;
use super::sudo::{set_sudo_password, sudo_password_hash};

#[derive(Deserialize)]
struct SudoParams {
    #[serde(default)]
    user: String,
}

pub fn register_commands(server: &mut Server, engine: Arc<Engine>) {
    // No user param: the contract pins it to dev, the one account AllowUsers names.
    let shared = engine.clone();
    server.register("harden", move |ctx, _| shared.command(ID, emitter(ctx), |mctx| Ok(harden(mctx))).map_err(refusal));

    server.register("harden.sudo", move |ctx, raw| {
        let params: SudoParams = gocompat::json::unmarshal(raw.as_bytes())
            .map_err(|err| protocol::Error::bad_request(t!("command.params.unreadable", err.to_string())))?;

        let hash = sudo_password_hash(ctx.secrets.as_deref().unwrap_or_default())?;

        engine.command(ID, emitter(ctx), |mctx| set_sudo_password(mctx, &params.user, &hash)).map_err(refusal)
    });
}
