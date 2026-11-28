use std::sync::LazyLock;
use std::time::Duration;

use gocompat::json::{self, nullable};
use modules::{Context, Result, quiet};
use regex::Regex;
use runtime::shell;
use serde::Deserialize;
use sys::{Command, file, user};

use super::BIN_PATH;
use super::module::{PROGRAM, access_token, stored};

/// The order the CLI reads them in: the YAML file wins over the legacy JSON one.
pub const CONFIG_NAMES: [&str; 2] = [".infisical.yaml", ".infisical.json"];

const EXPORT_TIMEOUT: Duration = Duration::from_secs(60);

static PROJECT_ID_PATTERN: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"^[A-Za-z0-9-]+$"));
static YAML_PROJECT_ID: LazyLock<Regex> =
    LazyLock::new(|| gocompat::regex::must(r#"(?m)^\s+project-id:\s*["']?([A-Za-z0-9-]+)["']?\s*(#.*)?$"#));

pub fn ready(ctx: &Context) -> bool {
    file::exists(ctx, BIN_PATH) && stored(ctx).complete()
}

#[derive(Default, Deserialize)]
struct JsonConfig {
    #[serde(rename = "workspaceId", default, deserialize_with = "nullable")]
    workspace_id: String,
}

/// A machine identity's CLI ignores the file's project, so it is read here and handed over; environment, folder and branch overrides it still reads itself.
pub fn project_id(name: &str, raw: &[u8]) -> String {
    if name.ends_with(".json") {
        return match json::unmarshal::<Option<JsonConfig>>(raw) {
            Ok(config) => Some(config.unwrap_or_default().workspace_id).filter(|id| PROJECT_ID_PATTERN.is_match(id)).unwrap_or_default(),
            Err(_) => String::new(),
        };
    }

    YAML_PROJECT_ID.captures(&String::from_utf8_lossy(raw)).map(|found| found[1].to_string()).unwrap_or_default()
}

/// Run in the folder that holds the project's file; the secrets come back on stdout, never journalled, and the access token rides the environment, never argv.
pub fn export(ctx: &Context, dir: &str, project_id: &str) -> Result<Vec<u8>> {
    let held = stored(ctx);
    let access_token = access_token(ctx, &held)?;

    let mut environment = user::environment(shell::USER);
    environment.extend(held.environment());
    environment.push(format!("INFISICAL_TOKEN={access_token}"));
    environment.push(format!("INFISICAL_PROJECT_ID={project_id}"));

    let out = quiet(
        ctx,
        Command {
            user: shell::USER.into(),
            dir: dir.into(),
            env: environment,
            timeout: Some(EXPORT_TIMEOUT),
            ..Command::new(&[PROGRAM, "secrets-manager", "secrets", "export", "--format=dotenv", "--silent"])
        },
    )?;

    Ok(out.stdout.into_bytes())
}
