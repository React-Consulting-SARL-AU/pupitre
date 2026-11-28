use crate::deep_link::SCHEME;

/// The installed app's bundle id: the only identity that registers the `pupitre://` scheme.
pub const INSTALLED_BUNDLE_ID: &str = "dev.pupitre.app";

const INSTALLED_NAME: &str = "Pupitre";

/// Who this build is to the system: a trial build (`dev.pupitre.app.trial`, "Pupitre (essai)") must never share
/// a login item, a tray, a notification sender or the URL scheme with the installed app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppIdentity {
    pub bundle_id: String,
    pub name: String,
}

impl AppIdentity {
    /// `PUPITRE_BUNDLE_ID` and `PUPITRE_APP_NAME` at build time, the installed app's own otherwise.
    pub fn from_build_env() -> Self {
        Self {
            bundle_id: option_env!("PUPITRE_BUNDLE_ID")
                .unwrap_or(INSTALLED_BUNDLE_ID)
                .to_owned(),
            name: option_env!("PUPITRE_APP_NAME")
                .unwrap_or(INSTALLED_NAME)
                .to_owned(),
        }
    }

    pub fn is_installed_app(&self) -> bool {
        self.bundle_id == INSTALLED_BUNDLE_ID
    }

    /// `None` for any other identity: two apps answering `pupitre://` would steal each other's links.
    pub fn url_scheme(&self) -> Option<&'static str> {
        self.is_installed_app().then_some(SCHEME)
    }

    /// The LaunchAgent label and plist name on macOS, the Run value on Windows.
    pub fn login_item_label(&self) -> &str {
        &self.bundle_id
    }

    /// The StatusNotifierItem id on Linux, unique per identity.
    pub fn tray_id(&self) -> String {
        self.bundle_id.replace('.', "-")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trial() -> AppIdentity {
        AppIdentity {
            bundle_id: "dev.pupitre.app.trial".into(),
            name: "Pupitre (essai)".into(),
        }
    }

    #[test]
    fn this_build_is_the_installed_app_unless_told_otherwise() {
        let identity = AppIdentity::from_build_env();

        assert_eq!(
            identity.bundle_id,
            option_env!("PUPITRE_BUNDLE_ID").unwrap_or(INSTALLED_BUNDLE_ID)
        );
    }

    #[test]
    fn only_the_installed_app_claims_the_url_scheme() {
        let installed = AppIdentity {
            bundle_id: INSTALLED_BUNDLE_ID.into(),
            name: "Pupitre".into(),
        };

        assert_eq!(installed.url_scheme(), Some("pupitre"));
        assert_eq!(trial().url_scheme(), None);
    }

    #[test]
    fn a_trial_names_its_own_login_item_and_tray() {
        assert_eq!(trial().login_item_label(), "dev.pupitre.app.trial");
        assert_eq!(trial().tray_id(), "dev-pupitre-app-trial");
        assert_ne!(trial().login_item_label(), INSTALLED_BUNDLE_ID);
    }
}
