use contract::schema::{ORIGIN_APP, ORIGIN_DEV_CONSOLE, ORIGIN_DEV_TUNNEL};

/// The address the refusals name, from the app contract.
pub use contract::schema::{PLATFORM_API_PATH, SUPPORT_CONTACT};

const LOOPBACK_HOSTS: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];

mod shared {
    include!(concat!(env!("OUT_DIR"), "/shared.rs"));
}

/// `PUPITRE_ORIGINS.site`: the public docs and the legal pages.
pub use shared::ORIGIN_SITE as SITE_ORIGIN;

/// The addresses the app contract names; given by configuration, never written in this crate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origins {
    pub app: String,
    /// The named tunnel `bun dev` publishes the local console under, for a remote agent to reach.
    pub dev_tunnel: String,
    pub dev_console: String,
}

impl Origins {
    /// The origins of `app.json`, read when the contract crate was built.
    pub fn shared() -> Self {
        Self {
            app: ORIGIN_APP.to_owned(),
            dev_tunnel: ORIGIN_DEV_TUNNEL.to_owned(),
            dev_console: ORIGIN_DEV_CONSOLE.to_owned(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildKind {
    Production,
    Development,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformAddress {
    pub packaged: bool,
    pub origins: Origins,
    /// `PUPITRE_PLATFORM_URL`, read by the caller.
    pub asked: Option<String>,
    /// `PUPITRE_AGENT_PLATFORM_URL`, read by the caller.
    pub asked_for_agent: Option<String>,
}

fn host_of(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);

    if authority.starts_with('[') {
        return authority.split_inclusive(']').next();
    }

    authority.split(':').next()
}

fn origin_of(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.trim_end_matches('/').to_owned();
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();

    format!("{scheme}://{authority}")
}

fn filled(value: Option<&String>) -> Option<&str> {
    value.map(String::as_str).filter(|value| !value.is_empty())
}

pub fn is_local(url: &str) -> bool {
    host_of(url).is_some_and(|host| LOOPBACK_HOSTS.contains(&host.to_ascii_lowercase().as_str()))
}

impl PlatformAddress {
    /// A packaged app ignores its environment: no variable may redirect the bearer token to another address.
    pub fn platform_url(&self) -> String {
        if self.packaged {
            return self.origins.app.clone();
        }

        filled(self.asked.as_ref()).map_or_else(|| self.origins.dev_console.clone(), str::to_owned)
    }

    /// A dev build on a hosted platform behaves as production: only a local console grants developer shortcuts.
    pub fn build_kind(&self) -> BuildKind {
        if self.packaged || !is_local(&self.platform_url()) {
            BuildKind::Production
        } else {
            BuildKind::Development
        }
    }

    /// The VPS cannot reach a dev console on this computer, so the agent gets the tunnel publishing it.
    pub fn agent_platform_url(&self) -> String {
        let platform = self.platform_url();
        let base = match filled(self.asked_for_agent.as_ref()) {
            Some(asked) if !self.packaged => asked.to_owned(),
            _ => platform,
        };
        let base = if is_local(&base) {
            self.origins.dev_tunnel.clone()
        } else {
            base
        };

        format!("{}{PLATFORM_API_PATH}", origin_of(&base))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origins() -> Origins {
        Origins {
            app: "https://platform.test".to_owned(),
            dev_tunnel: "https://tunnel.test".to_owned(),
            dev_console: "http://localhost:3000".to_owned(),
        }
    }

    fn address(packaged: bool, asked: Option<&str>, for_agent: Option<&str>) -> PlatformAddress {
        PlatformAddress {
            packaged,
            origins: origins(),
            asked: asked.map(str::to_owned),
            asked_for_agent: for_agent.map(str::to_owned),
        }
    }

    #[test]
    fn the_shared_origins_and_support_come_from_packages_shared() {
        let shared = Origins::shared();

        assert!(shared.app.starts_with("https://"));
        assert!(shared.dev_tunnel.starts_with("https://"));
        assert!(is_local(&shared.dev_console));
        assert!(SUPPORT_CONTACT.contains('@'));
    }

    #[test]
    fn a_packaged_app_ignores_the_environment() {
        let packaged = address(true, Some("https://evil.test"), Some("https://evil.test"));

        assert_eq!(packaged.platform_url(), "https://platform.test");
        assert_eq!(
            packaged.agent_platform_url(),
            "https://platform.test/api/v1"
        );
        assert_eq!(packaged.build_kind(), BuildKind::Production);
    }

    #[test]
    fn a_dev_build_defaults_to_the_local_console_and_hands_the_agent_the_tunnel() {
        let local = address(false, None, None);

        assert_eq!(local.platform_url(), "http://localhost:3000");
        assert_eq!(local.build_kind(), BuildKind::Development);
        assert_eq!(local.agent_platform_url(), "https://tunnel.test/api/v1");
    }

    #[test]
    fn a_dev_build_on_a_hosted_platform_behaves_as_production() {
        let hosted = address(false, Some("https://platform.test"), None);

        assert_eq!(hosted.build_kind(), BuildKind::Production);
        assert_eq!(hosted.agent_platform_url(), "https://platform.test/api/v1");
    }

    #[test]
    fn the_agent_address_can_be_asked_for_apart() {
        let split = address(false, None, Some("https://other.test/whatever"));

        assert_eq!(split.agent_platform_url(), "https://other.test/api/v1");
    }

    #[test]
    fn loopback_hosts_are_local() {
        assert!(is_local("http://127.0.0.1:3000"));
        assert!(is_local("http://[::1]:3000/x"));
        assert!(is_local("http://LOCALHOST"));
        assert!(!is_local("https://localhost.evil.test"));
        assert!(!is_local("not a url"));
    }
}
