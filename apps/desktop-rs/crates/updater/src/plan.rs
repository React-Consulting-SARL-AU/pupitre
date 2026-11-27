use std::time::Duration;

use crate::verify::{Refusal, ReleaseKey};

pub const CHECK_EVERY: Duration = Duration::from_secs(4 * 60 * 60);

const CHANNELS: [&str; 2] = ["stable", "beta"];

const DEFAULT_CHANNEL: &str = "stable";

/// Fixed when the release is built, as `MAIN_VITE_UPDATE_CHANNEL` and `PUPITRE_DOWNLOADS_URL` are for Electron.
#[derive(Clone, Debug, Default)]
pub struct BuildConfig {
    pub downloads_url: Option<&'static str>,
    pub channel: Option<&'static str>,
    pub public_key: Option<&'static str>,
}

impl BuildConfig {
    pub fn from_build_env() -> Self {
        Self {
            downloads_url: option_env!("PUPITRE_DOWNLOADS_URL"),
            channel: option_env!("PUPITRE_UPDATE_CHANNEL"),
            public_key: option_env!("PUPITRE_RELEASE_PUBLIC_KEY"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Installed {
    Development,
    MacBundle,
    WindowsInstaller,
    AppImage,
    /// A `.deb` belongs to apt: replacing its files would leave the package manager describing a missing version.
    Deb,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Off {
    Development,
    Unsupported,
    Unconfigured,
}

#[derive(Debug)]
pub enum UpdatePlan {
    Off(Off),
    On {
        channel: &'static str,
        downloads_url: &'static str,
        key: Box<ReleaseKey>,
    },
}

impl UpdatePlan {
    pub fn channel(&self) -> Option<&'static str> {
        match self {
            Self::On { channel, .. } => Some(channel),
            Self::Off(_) => None,
        }
    }
}

pub fn update_plan(installed: Installed, config: &BuildConfig) -> UpdatePlan {
    match installed {
        Installed::Development => return UpdatePlan::Off(Off::Development),
        Installed::Deb => return UpdatePlan::Off(Off::Unsupported),
        Installed::MacBundle | Installed::WindowsInstaller | Installed::AppImage => {}
    }

    let downloads_url = config
        .downloads_url
        .map(str::trim)
        .filter(|url| !url.is_empty());
    let key = config
        .public_key
        .ok_or(Refusal::BadKey)
        .and_then(ReleaseKey::from_base64);

    let (Some(downloads_url), Ok(key)) = (downloads_url, key) else {
        return UpdatePlan::Off(Off::Unconfigured);
    };

    let channel = config
        .channel
        .and_then(|wanted| CHANNELS.into_iter().find(|channel| *channel == wanted))
        .unwrap_or(DEFAULT_CHANNEL);

    UpdatePlan::On {
        channel,
        downloads_url,
        key: Box::new(key),
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;

    use super::*;
    use crate::verify::tests::signing_key;

    fn key() -> &'static str {
        let encoded = STANDARD.encode(signing_key().verifying_key().as_bytes());

        Box::leak(encoded.into_boxed_str())
    }

    fn config(channel: Option<&'static str>) -> BuildConfig {
        BuildConfig {
            downloads_url: Some("https://downloads.test"),
            channel,
            public_key: Some(key()),
        }
    }

    fn off(plan: UpdatePlan) -> Option<Off> {
        match plan {
            UpdatePlan::Off(reason) => Some(reason),
            UpdatePlan::On { .. } => None,
        }
    }

    #[test]
    fn a_development_build_or_a_deb_never_updates() {
        assert_eq!(
            off(update_plan(Installed::Development, &config(None))),
            Some(Off::Development)
        );
        assert_eq!(
            off(update_plan(Installed::Deb, &config(None))),
            Some(Off::Unsupported)
        );
    }

    #[test]
    fn installed_builds_follow_their_channel_or_stable() {
        assert_eq!(
            update_plan(Installed::MacBundle, &config(Some("beta"))).channel(),
            Some("beta")
        );
        assert_eq!(
            update_plan(Installed::AppImage, &config(Some("nightly"))).channel(),
            Some("stable")
        );
        assert_eq!(
            update_plan(Installed::WindowsInstaller, &config(None)).channel(),
            Some("stable")
        );
    }

    #[test]
    fn a_build_without_feed_or_key_does_not_update() {
        let no_feed = BuildConfig {
            downloads_url: Some(" "),
            ..config(None)
        };
        let bad_key = BuildConfig {
            public_key: Some("short"),
            ..config(None)
        };

        assert_eq!(
            off(update_plan(Installed::MacBundle, &no_feed)),
            Some(Off::Unconfigured)
        );
        assert_eq!(
            off(update_plan(Installed::MacBundle, &bad_key)),
            Some(Off::Unconfigured)
        );
        assert_eq!(
            off(update_plan(Installed::MacBundle, &BuildConfig::default())),
            Some(Off::Unconfigured)
        );
    }
}
