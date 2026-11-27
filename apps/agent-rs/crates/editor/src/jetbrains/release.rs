use std::collections::BTreeMap;

use i18n::t;
use modules::{Context, Result, download};
use serde::Deserialize;

pub(super) const LATEST: &str = "latest";
const RELEASES_URL: &str = "https://data.services.jetbrains.com/products/releases";

pub(super) struct Ide {
    pub code: &'static str,
    pub product: &'static str,
}

pub(super) struct Release {
    pub version: String,
    pub build: String,
    pub link: String,
    pub checksum: String,
}

#[derive(Deserialize)]
struct IndexEntry {
    #[serde(default)]
    version: String,
    #[serde(default)]
    build: String,
    #[serde(default)]
    downloads: BTreeMap<String, Download>,
}

#[derive(Deserialize)]
struct Download {
    #[serde(default)]
    link: String,
    #[serde(rename = "checksumLink", default)]
    checksum_link: String,
}

/// code keys the release index; product names the launcher and its .vmoptions inside the archive.
pub(super) fn ide(name: &str) -> Option<Ide> {
    let (code, product) = match name {
        "idea" => ("IIU", "idea"),
        "webstorm" => ("WS", "webstorm"),
        "pycharm" => ("PCP", "pycharm"),
        "phpstorm" => ("PS", "phpstorm"),
        "goland" => ("GO", "goland"),
        _ => return None,
    };

    Some(Ide { code, product })
}

/// The engine validates the field against the manifest's options first, so the key is always known.
pub(super) fn chosen(ctx: &Context) -> Ide {
    ide(&ctx.string("ide")).unwrap_or(Ide { code: "", product: "" })
}

pub(super) fn wanted_version(ctx: &Context) -> String {
    let version = ctx.string("version");
    let version = version.trim();

    if version.is_empty() { LATEST.into() } else { version.into() }
}

pub(super) fn resolve(ctx: &Context) -> Result<Release> {
    let selected = chosen(ctx);
    let wanted = wanted_version(ctx);

    let out = download::text(ctx, &index_url(&selected, &wanted))?;

    let Ok(mut index) = gocompat::json::unmarshal::<BTreeMap<String, Vec<IndexEntry>>>(out.as_bytes()) else {
        return Err(t!("modules.jetbrains.index_unreadable", selected.code).into());
    };

    for mut entry in index.remove(selected.code).unwrap_or_default() {
        if wanted != LATEST && entry.version != wanted && !entry.version.starts_with(&format!("{wanted}.")) {
            continue;
        }

        let Some(found) = entry.downloads.remove(platform()).filter(|found| !found.link.is_empty()) else {
            continue;
        };

        return Ok(Release { version: entry.version, build: entry.build, link: found.link, checksum: found.checksum_link });
    }

    Err(t!("modules.jetbrains.version_missing", wanted, selected.code).into())
}

/// An entry without its published .sha256 is refused rather than trusted on the transport alone.
pub(super) fn published_digest(ctx: &Context, found: &Release) -> Result<String> {
    if found.checksum.is_empty() {
        return Err(t!("modules.download.checksum_unpublished", base(&found.link), RELEASES_URL).into());
    }

    let document = download::text(ctx, &found.checksum)?;

    download::published(&document, "")
        .ok_or_else(|| t!("modules.download.checksum_unpublished", base(&found.link), found.checksum.as_str()).into())
}

fn index_url(selected: &Ide, wanted: &str) -> String {
    let url = format!("{RELEASES_URL}?code={}&type=release", selected.code);

    if wanted == LATEST { url + "&latest=true" } else { url }
}

fn platform() -> &'static str {
    if cfg!(target_arch = "aarch64") { "linuxARM64" } else { "linux" }
}

/// path.Base: the last element, trailing slashes dropped.
pub(super) fn base(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return if path.is_empty() { "." } else { "/" };
    }

    trimmed.rsplit('/').next().unwrap_or(trimmed)
}
