use i18n::t;
use modules::{Context, Result, download};
use serde::{Deserialize, Serialize};
use sys::file;

use super::module::{BIN_ROOT, CLI_SERVERS, POINTER_PATH};

const UPDATE_URL: &str = "https://update.code.visualstudio.com";

/// The server folder is named after the build's commit, which Remote SSH looks for before downloading its own.
#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Release {
    #[serde(default)]
    pub commit: String,
    #[serde(default)]
    pub version: String,
    #[serde(skip)]
    pub url: String,
    #[serde(skip)]
    pub sha256: String,
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    url: String,
    #[serde(default)]
    version: String,
    #[serde(rename = "productVersion", default)]
    product_version: String,
    #[serde(rename = "sha256hash", default)]
    sha256: String,
}

fn latest(ctx: &Context, build: &str) -> Result<Release> {
    let out = download::text(ctx, &format!("{UPDATE_URL}/api/update/{build}/stable/latest"))?;

    match gocompat::json::unmarshal::<Answer>(out.as_bytes()) {
        Ok(answer) if !answer.version.is_empty() && !answer.url.is_empty() && answer.sha256.len() == 64 => {
            Ok(Release { commit: answer.version, version: answer.product_version, url: answer.url, sha256: answer.sha256 })
        }
        _ => Err(t!("modules.vscode.update_unreadable", UPDATE_URL).into()),
    }
}

pub(super) fn resolve(ctx: &Context) -> Result<Release> {
    latest(ctx, &format!("server-linux-{}", arch()))
}

/// A replay keeps the build on the machine; only upgrade fetches a newer one.
pub(super) fn pinned(ctx: &Context) -> Result<Release> {
    let kept = recorded(ctx);
    if !kept.commit.is_empty() && file::exists(ctx, &kept.server_cli()) {
        return Ok(kept);
    }

    resolve(ctx)
}

pub(super) fn cli(ctx: &Context) -> Result<Release> {
    latest(ctx, &format!("cli-linux-{}", arch()))
}

pub(super) fn recorded(ctx: &Context) -> Release {
    let Ok(raw) = file::read(ctx, POINTER_PATH) else {
        return Release::default();
    };

    gocompat::json::unmarshal(&raw).unwrap_or_default()
}

impl Release {
    pub fn record(&self) -> Vec<u8> {
        let mut content = gocompat::json::marshal(self);
        content.push(b'\n');

        content
    }

    pub fn server_dir(&self) -> String {
        format!("{BIN_ROOT}/{}", self.commit)
    }

    pub fn server_cli(&self) -> String {
        format!("{}/bin/code-server", self.server_dir())
    }

    /// Recent Remote SSH looks under cli/servers, older ones under bin: one extraction serves both.
    pub fn server_link(&self) -> String {
        format!("{CLI_SERVERS}/Stable-{}/server", self.commit)
    }
}

fn arch() -> &'static str {
    if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" }
}

pub(super) fn extensions(ctx: &Context) -> Vec<String> {
    ctx.string_list("extensions").iter().map(|entry| entry.trim()).filter(|entry| !entry.is_empty()).map(str::to_string).collect()
}
