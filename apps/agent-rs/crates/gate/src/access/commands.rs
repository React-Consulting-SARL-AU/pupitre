use std::sync::Arc;

use i18n::t;
use modules::refusal;
use protocol::Server;
use serde::{Deserialize, Deserializer, Serialize};

use super::{Listed, Store};

#[derive(Serialize)]
struct ListResult {
    keys: Vec<Listed>,
}

#[derive(Serialize)]
struct RevokeResult {
    id: String,
}

#[derive(Deserialize)]
struct CreateParams {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    hash: String,
    #[serde(default)]
    projects: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct UpdateParams {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: Option<String>,
    /// Absent keeps the scope; null opens the whole server.
    #[serde(default, deserialize_with = "present")]
    projects: Option<Option<Vec<String>>>,
}

#[derive(Deserialize)]
struct RevokeParams {
    #[serde(default)]
    id: String,
}

pub fn register_commands(server: &mut Server, store: Arc<Store>) {
    let shared = store.clone();
    server.register("access.list", move |_, _| shared.list().map(|keys| ListResult { keys }).map_err(refusal));

    let shared = store.clone();
    server.register("access.create", move |_, raw| {
        let params: CreateParams = decode(raw)?;

        shared.create(&params.id, &params.name, &params.hash, params.projects).map_err(refusal)
    });

    let shared = store.clone();
    server.register("access.update", move |_, raw| {
        let params: UpdateParams = decode(raw)?;

        shared.update(&params.id, params.name, params.projects).map_err(refusal)
    });

    server.register("access.revoke", move |_, raw| {
        let params: RevokeParams = decode(raw)?;

        store.revoke(&params.id).map_err(refusal)?;

        Ok(RevokeResult { id: params.id })
    });
}

fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Option<Vec<String>>>, D::Error> {
    Option::<Vec<String>>::deserialize(deserializer).map(Some)
}

fn decode<T: for<'de> Deserialize<'de>>(raw: &str) -> Result<T, protocol::Error> {
    gocompat::json::unmarshal(raw.as_bytes())
        .map_err(|error| protocol::Error::bad_request(t!("command.params.unreadable", error.to_string())))
}
