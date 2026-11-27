use crate::i18n::Strings;

pub const CLOUDFLARE: &str = "cloudflare";
pub const BACKUP: &str = "backup";
pub const INFISICAL: &str = "infisical";

/// `INFISICAL_DEFAULT_DOMAIN`, `INFISICAL_CLIENT_ID_PATTERN` and `_MAX` of `packages/shared/src/catalog`.
pub const INFISICAL_DEFAULT_DOMAIN: &str = "https://app.infisical.com";
pub const INFISICAL_CLIENT_ID_MAX: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Domain,
    ClientId,
}

impl Setting {
    pub fn key(self) -> &'static str {
        match self {
            Self::Domain => "domain",
            Self::ClientId => "client_id",
        }
    }

    pub fn initial(self) -> &'static str {
        match self {
            Self::Domain => INFISICAL_DEFAULT_DOMAIN,
            Self::ClientId => "",
        }
    }

    pub fn words(self, strings: &Strings) -> (&'static str, &'static str) {
        let words = &strings.connections;

        match self {
            Self::Domain => (words.infisical_domain_label, words.infisical_domain_help),
            Self::ClientId => (
                words.infisical_client_id_label,
                words.infisical_client_id_help,
            ),
        }
    }
}

/// Electron's `connection-descriptors.ts`, without the bucket: it connects through the backups' own form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Descriptor {
    pub kind: &'static str,
    /// The module whose logo stands for this account.
    pub logo: &'static str,
    pub url: &'static str,
    /// False when the provider cannot be asked who the token belongs to.
    pub named: bool,
    pub settings: &'static [Setting],
}

/// One provider's sentences, as `i18n/connections.rs` holds them.
#[derive(Clone, Copy, Debug)]
pub struct Words {
    pub title: &'static str,
    pub intro: Option<&'static str>,
    pub token_label: &'static str,
    pub token_help: &'static str,
    pub token_hint: &'static str,
}

impl Descriptor {
    pub fn words(self, strings: &'static Strings) -> Words {
        let words = &strings.connections;
        let provider = match self.kind {
            "cloudflare" => &words.cloudflare,
            "wrangler" => &words.wrangler,
            "github" => &words.github,
            "1password" => &words.onepassword,
            "infisical" => &words.infisical,
            "neon" => &words.neon,
            "vercel" => &words.vercel,
            "supabase" => &words.supabase,
            _ => &words.stripe,
        };

        Words {
            title: provider.title,
            intro: provider.intro,
            token_label: provider.token_label,
            token_help: provider.token_help,
            token_hint: provider.token_hint,
        }
    }
}

pub const CONNECTIONS: [Descriptor; 9] = [
    Descriptor {
        kind: CLOUDFLARE,
        logo: "exposure.cloudflare",
        url: "https://dash.cloudflare.com/profile/api-tokens",
        named: true,
        settings: &[],
    },
    Descriptor {
        kind: "wrangler",
        logo: "tool.wrangler",
        url: "https://dash.cloudflare.com/profile/api-tokens",
        named: true,
        settings: &[],
    },
    Descriptor {
        kind: "github",
        logo: "tool.github",
        url: "https://github.com/settings/personal-access-tokens/new",
        named: true,
        settings: &[],
    },
    Descriptor {
        kind: "1password",
        logo: "tool.1password",
        url: "https://developer.1password.com/docs/service-accounts/get-started",
        named: false,
        settings: &[],
    },
    Descriptor {
        kind: INFISICAL,
        logo: "tool.infisical",
        url: "https://infisical.com/docs/documentation/platform/identities/universal-auth",
        named: true,
        settings: &[Setting::Domain, Setting::ClientId],
    },
    Descriptor {
        kind: "neon",
        logo: "tool.neon",
        url: "https://console.neon.tech/app/settings/api-keys",
        named: true,
        settings: &[],
    },
    Descriptor {
        kind: "vercel",
        logo: "tool.vercel",
        url: "https://vercel.com/account/settings/tokens",
        named: true,
        settings: &[],
    },
    Descriptor {
        kind: "supabase",
        logo: "tool.supabase",
        url: "https://supabase.com/dashboard/account/tokens",
        named: true,
        settings: &[],
    },
    Descriptor {
        kind: "stripe",
        logo: "tool.stripe",
        url: "https://dashboard.stripe.com/apikeys",
        named: true,
        settings: &[],
    },
];

pub fn descriptor_of(kind: &str) -> Option<Descriptor> {
    CONNECTIONS.iter().copied().find(|one| one.kind == kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_token_kind_the_data_crate_keeps_has_a_card_but_the_bucket() {
        let mut kinds: Vec<&str> = CONNECTIONS.iter().map(|one| one.kind).collect();

        kinds.push(BACKUP);
        kinds.sort_unstable();

        let mut kept = data::connections::CONNECTION_KINDS.to_vec();

        kept.sort_unstable();
        assert_eq!(kinds, kept);
    }
}
