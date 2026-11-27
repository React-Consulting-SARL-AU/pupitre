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

impl Manifest {
    pub fn parse(bytes: &[u8]) -> Result<Self, Refusal> {
        serde_json::from_slice(bytes).map_err(|_| Refusal::BadFeed)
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
    use super::*;

    fn manifest() -> Manifest {
        Manifest::parse(
            br#"{"version":"3.0.0","notes":"n","builds":[
              {"os":"macos","arch":"universal","format":"tar.gz","url":"u1","bytes":1,"sha256":"a","signature":"s"},
              {"os":"linux","arch":"x64","format":"AppImage","url":"u2","bytes":1,"sha256":"a","signature":"s"}]}"#,
        )
        .expect("manifest")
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
            Ok("u1")
        );
        assert_eq!(
            manifest()
                .build_for(&target("linux", "x64"))
                .map(|b| b.url.as_str()),
            Ok("u2")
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
