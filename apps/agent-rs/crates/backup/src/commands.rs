use std::sync::LazyLock;

use contract::{BACKUP, BACKUP_TRIGGER_MANUAL, BackupLocation, BackupSecrets};
use gocompat::json::nullable;
use i18n::t;
use protocol::{Context, Server};
use regex::Regex;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::run::Overrides;
use crate::service::Service;

#[derive(Serialize)]
struct DoneResult {
    done: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RunParams {
    name: String,
    databases: Option<bool>,
    projects: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct DeleteParams {
    id: String,
}

/// Credentials are never among the parameters: they arrive on the secret line.
#[derive(Default, Deserialize)]
#[serde(default)]
struct BucketParams {
    location: BackupLocation,
    revert: bool,
    #[serde(deserialize_with = "nullable")]
    parts: Vec<String>,
    start: Option<bool>,
}

pub fn register_commands(server: &mut Server, service: Service) {
    let shared = service.clone();
    server.register("backup.status", move |_, _| shared.status().map_err(modules::refusal));

    let shared = service.clone();
    server.register("backup.contents", move |_, _| shared.contents().map_err(modules::refusal));

    let shared = service.clone();
    server.register("backup.run", move |ctx, raw| {
        let params: RunParams = params(raw)?;

        if !params.name.is_empty() && !nameable(&params.name) {
            return Err(protocol::Error::bad_request(t!("backup.name.invalid", BACKUP.name_max)));
        }

        let overrides = Overrides { name: params.name, databases: params.databases, projects: params.projects };

        shared.run(modules::emitter(ctx), BACKUP_TRIGGER_MANUAL, &overrides).map_err(modules::refusal)
    });

    let shared = service.clone();
    server.register("backup.delete", move |_, raw| {
        let params: DeleteParams = params(raw)?;

        shared.delete(&params.id).map_err(modules::refusal)
    });

    let shared = service.clone();
    server.register("backup.inspect", move |ctx, raw| {
        let (params, secrets) = bucket_request(ctx, raw)?;

        shared.inspect(&params.location, &secrets).map_err(modules::refusal)
    });

    let shared = service.clone();
    server.register("backup.restore.setup", move |ctx, raw| {
        let (params, secrets) = bucket_request(ctx, raw)?;

        shared.restore_setup(modules::emitter(ctx), &params.location, &secrets, params.revert).map_err(modules::refusal)
    });

    let shared = service.clone();
    server.register("backup.restore.data", move |ctx, raw| {
        let (params, secrets) = bucket_request(ctx, raw)?;
        let start = params.start.unwrap_or(true);

        shared.restore_data(modules::emitter(ctx), &params.location, &secrets, &params.parts, start).map_err(modules::refusal)
    });

    server.register("backup.restore.abort", move |_, _| service.abort().map(|()| DoneResult { done: true }).map_err(modules::refusal));
}

fn bucket_request(ctx: &Context, raw: &str) -> Result<(BucketParams, BackupSecrets), protocol::Error> {
    let request: BucketParams = params(raw)?;
    let line = ctx.secrets.as_deref().unwrap_or_default();

    let checked = contract::decode(line.as_bytes())
        .map_err(|error| error.to_string())
        .and_then(|value| contract::validate("BackupSecrets", &value).map_err(|error| error.to_string()));

    if let Err(reason) = checked {
        return Err(protocol::Error::bad_request(t!("secrets.invalid", reason)).with_fix(t!("backup.secrets.fix")));
    }

    let secrets: BackupSecrets = params(line)?;

    Ok((request, secrets))
}

static NAME: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(&BACKUP.name_pattern));

/// Length counts UTF-16 units, as the platform does before taking the declaration.
pub fn nameable(name: &str) -> bool {
    NAME.is_match(name) && name.encode_utf16().count() as i64 <= BACKUP.name_max
}

fn params<T: DeserializeOwned>(raw: &str) -> Result<T, protocol::Error> {
    gocompat::json::unmarshal(raw.as_bytes())
        .map_err(|error| protocol::Error::bad_request(t!("command.params.unreadable", error.to_string())))
}
