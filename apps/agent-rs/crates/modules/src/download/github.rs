use i18n::t;
use serde::Deserialize;
use sys::{Command, exec, file};

use super::{DIR, forget, install, latest_version, record, recorded, text, verified};
use crate::{Context, Outcome, Result};

/// The digest comes from the vendor's checksum document or, when there is none, from the one GitHub computes per asset.
#[derive(Clone, Copy)]
pub struct GitHubRelease {
    pub repo: &'static str,
    /// The file inside the archive, and the name it is installed under.
    pub program: &'static str,
    /// Empty when the vendor publishes no checksum document.
    pub checksums: &'static str,
    pub asset: fn(&str) -> String,
}

#[derive(Deserialize)]
struct Release {
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    #[serde(default)]
    name: String,
    #[serde(default)]
    digest: String,
}

/// Removes the unpacked folder however the install ends.
struct Unpacked<'a> {
    path: String,
    ctx: &'a Context,
}

impl Drop for Unpacked<'_> {
    fn drop(&mut self) {
        let _ = exec(self.ctx, Command::new(&["rm", "-rf", &self.path]));
    }
}

impl GitHubRelease {
    pub fn latest(&self, ctx: &Context) -> Result<String> {
        latest_version(ctx, &format!("https://github.com/{}/releases/latest/download/{}", self.repo, self.asset_hint()))
    }

    fn asset_hint(&self) -> String {
        if !self.checksums.is_empty() {
            return self.checksums.to_string();
        }

        (self.asset)("latest")
    }

    fn asset_url(&self, version: &str, name: &str) -> String {
        format!("https://github.com/{}/releases/download/v{version}/{name}", self.repo)
    }

    /// For an asset that is the program itself rather than an archive.
    pub fn binary(&self, ctx: &Context, version: &str, destination: &str) -> Result<()> {
        let name = (self.asset)(version);
        let expected = self.digest(ctx, version, &name)?;

        let staged = verified(ctx, &name, &self.asset_url(version, &name), &expected)?;

        install(ctx, &staged.path, destination, 0o755, "root")
    }

    pub fn digest(&self, ctx: &Context, version: &str, name: &str) -> Result<String> {
        if !self.checksums.is_empty() {
            let document = text(ctx, &self.asset_url(version, self.checksums))?;

            return super::published(&document, name)
                .ok_or_else(|| t!("modules.download.checksum_unpublished", name, self.checksums).into());
        }

        let raw = text(ctx, &format!("https://api.github.com/repos/{}/releases/tags/v{version}", self.repo))?;

        let Ok(release) = gocompat::json::unmarshal::<Release>(raw.as_bytes()) else {
            return Err(t!("modules.download.version_unreadable", self.repo, raw.trim()).into());
        };

        release
            .assets
            .iter()
            .find_map(|asset| if asset.name == name { asset.digest.strip_prefix("sha256:") } else { None })
            .map(str::to_string)
            .ok_or_else(|| t!("modules.download.checksum_unpublished", name, format!("v{version}")).into())
    }

    pub fn install(&self, ctx: &Context, version: &str, destination: &str) -> Result<()> {
        let name = (self.asset)(version);
        let expected = self.digest(ctx, version, &name)?;

        let staged = verified(ctx, &name, &self.asset_url(version, &name), &expected)?;

        let unpacked = Unpacked { path: format!("{DIR}/{}-{version}", self.program), ctx };

        ctx.sys().mkdir_all(&unpacked.path, 0o700)?;
        super::extract(ctx, &staged.path, &unpacked.path, 0, "")?;

        let binary = format!("{}/{}", unpacked.path, self.program);
        if !file::exists(ctx, &binary) {
            return Err(t!("modules.download.missing_after_extract", self.program, name).into());
        }

        install(ctx, &binary, destination, 0o755, "root")
    }

    pub fn install_step(&self, ctx: &Context, id: &str, destination: &str) -> Result<()> {
        ctx.step(&format!("install-{}", self.program), || {
            if !recorded(ctx, id).is_empty() && file::exists(ctx, destination) {
                return Ok(Outcome::Skipped);
            }

            let version = self.latest(ctx)?;
            self.install(ctx, &version, destination)?;
            record(ctx, id, &version)?;

            Ok(Outcome::Done)
        })
    }

    pub fn upgrade_step(&self, ctx: &Context, id: &str, destination: &str) -> Result<()> {
        ctx.step(&format!("upgrade-{}", self.program), || {
            let installed = recorded(ctx, id);
            if installed.is_empty() {
                return Ok(Outcome::Skipped);
            }

            let version = self.latest(ctx)?;
            if version == installed {
                return Ok(Outcome::Skipped);
            }

            self.install(ctx, &version, destination)?;
            record(ctx, id, &version)?;

            Ok(Outcome::Done)
        })
    }

    pub fn remove_step(&self, ctx: &Context, id: &str, destination: &str) -> Result<()> {
        ctx.step(&format!("remove-{}", self.program), || {
            let removed = file::remove(ctx, destination)?;
            let forgotten = forget(ctx, id)?;

            Ok(if removed || forgotten { Outcome::Done } else { Outcome::Skipped })
        })
    }
}
