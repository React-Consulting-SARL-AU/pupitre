use contract::compat::is_semver;
use contract::schema::{RELEASE_ARCHITECTURES, RELEASE_SYSTEMS, UPDATE_FORMATS};
use serde::Deserialize;

use crate::verify::Refusal;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub os: String,
    pub arch: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Build {
    pub os: String,
    pub arch: String,
    pub format: String,
    pub url: String,
    pub bytes: u64,
    pub sha256: String,
    pub signature: String,
}

/// `release.json` in the channel folder: the feed is unsigned, each build's signature binds version, system and chip.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Manifest {
    pub version: String,
    pub notes: String,
    pub builds: Vec<Build>,
}

const MAX_NOTES: usize = 20_000;
const MAX_VERSION: usize = 64;
const MAX_BYTES: u64 = 4_000_000_000;
const SHA256_HEX: usize = 64;
/// Ed25519's 64 bytes in base64: 86 characters, then the padding.
const SIGNATURE_BODY: usize = 86;

fn base64_body(text: &str) -> bool {
    text.bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/')
}

impl Build {
    /// `AppUpdateBuild` of the app contract.
    fn holds(&self) -> bool {
        let signed = self
            .signature
            .strip_suffix("==")
            .is_some_and(|body| body.len() == SIGNATURE_BODY && base64_body(body));

        RELEASE_SYSTEMS.contains(&self.os.as_str())
            && RELEASE_ARCHITECTURES.contains(&self.arch.as_str())
            && UPDATE_FORMATS.contains(&self.format.as_str())
            && self.url.contains("://")
            && (1..=MAX_BYTES).contains(&self.bytes)
            && self.sha256.len() == SHA256_HEX
            && self
                .sha256
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            && signed
    }
}

impl Manifest {
    /// `AppUpdateManifest` of the app contract, then the rule its schema cannot say: one build per system and chip.
    pub fn parse(bytes: &[u8]) -> Result<Self, Refusal> {
        let manifest: Self = serde_json::from_slice(bytes).map_err(|_| Refusal::BadFeed)?;
        let mut machines: Vec<(&str, &str)> = manifest
            .builds
            .iter()
            .map(|build| (build.os.as_str(), build.arch.as_str()))
            .collect();

        machines.sort_unstable();
        machines.dedup();

        let holds = manifest.version.len() <= MAX_VERSION
            && is_semver(&manifest.version)
            && manifest.notes.chars().count() <= MAX_NOTES
            && !manifest.builds.is_empty()
            && manifest.builds.iter().all(Build::holds)
            && machines.len() == manifest.builds.len();

        if holds {
            Ok(manifest)
        } else {
            Err(Refusal::BadFeed)
        }
    }

    pub fn build_for(&self, target: &Target) -> Result<&Build, Refusal> {
        let ours = |arch: &str| {
            self.builds
                .iter()
                .find(|build| build.os == target.os && build.arch == arch)
        };

        ours(&target.arch)
            .or_else(|| ours("universal"))
            .ok_or(Refusal::NoBuild)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::verify::{ReleaseKey, signed_app_message};

    const FIXTURES: &str = include_str!("../../../contract/release-manifest.fixtures.json");

    fn manifest() -> Manifest {
        let build = |os: &str, arch: &str, format: &str, url: &str| {
            serde_json::json!({
                "os": os, "arch": arch, "format": format, "url": url, "bytes": 1,
                "sha256": "a".repeat(64), "signature": format!("{}==", "s".repeat(86)),
            })
        };
        let feed = serde_json::json!({
            "version": "3.0.0",
            "notes": "n",
            "builds": [
                build("macos", "universal", "tar.gz", "https://dl.test/u1"),
                build("linux", "x64", "AppImage", "https://dl.test/u2"),
            ],
        });

        Manifest::parse(feed.to_string().as_bytes()).expect("manifest")
    }

    fn cases(fixtures: &Value, group: &str) -> Vec<(String, String)> {
        fixtures[group]
            .as_array()
            .into_iter()
            .flatten()
            .map(|case| {
                (
                    case["name"].as_str().unwrap_or_default().to_owned(),
                    case["manifest"].to_string(),
                )
            })
            .collect()
    }

    fn vouched(key: &ReleaseKey, manifest: &Manifest) -> bool {
        manifest.builds.iter().all(|build| {
            key.holds(
                &signed_app_message(&manifest.version, &build.os, &build.arch, &build.sha256),
                &build.signature,
            )
        })
    }

    #[test]
    fn the_contract_fixtures_are_read_as_the_release_pipeline_writes_them() {
        let fixtures: Value = serde_json::from_str(FIXTURES).expect("fixtures");
        let key = ReleaseKey::from_base64(fixtures["public_key"].as_str().unwrap_or_default())
            .expect("the fixtures' key");

        for (name, feed) in cases(&fixtures, "valid") {
            let manifest = Manifest::parse(feed.as_bytes())
                .unwrap_or_else(|refusal| panic!("{name}: {refusal}"));

            assert!(vouched(&key, &manifest), "{name}");
        }

        for (name, feed) in cases(&fixtures, "invalid") {
            assert_eq!(
                Manifest::parse(feed.as_bytes()).err(),
                Some(Refusal::BadFeed),
                "{name}"
            );
        }

        for (name, feed) in cases(&fixtures, "forged") {
            let vouched = Manifest::parse(feed.as_bytes())
                .map(|manifest| vouched(&key, &manifest))
                .unwrap_or(false);

            assert!(!vouched, "{name}");
        }
    }

    fn target(os: &str, arch: &str) -> Target {
        Target {
            os: os.into(),
            arch: arch.into(),
        }
    }

    #[test]
    fn a_chip_falls_back_to_the_universal_build() {
        assert_eq!(
            manifest()
                .build_for(&target("macos", "arm64"))
                .map(|b| b.url.as_str()),
            Ok("https://dl.test/u1")
        );
        assert_eq!(
            manifest()
                .build_for(&target("linux", "x64"))
                .map(|b| b.url.as_str()),
            Ok("https://dl.test/u2")
        );
    }

    #[test]
    fn a_system_without_a_build_is_refused() {
        assert_eq!(
            manifest().build_for(&target("linux", "arm64")),
            Err(Refusal::NoBuild)
        );
        assert_eq!(
            manifest().build_for(&target("windows", "x64")),
            Err(Refusal::NoBuild)
        );
    }

    #[test]
    fn garbage_is_a_bad_feed() {
        assert_eq!(Manifest::parse(b"<html>").err(), Some(Refusal::BadFeed));
    }
}
