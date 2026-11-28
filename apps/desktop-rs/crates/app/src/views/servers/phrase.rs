use data::keys::KeyError;

use crate::i18n::{Strings, fill};

/// A refusal of this side, worded in the reader's language when it is shown: Electron's `ErrorPhrase`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phrase {
    ReachRefused { host: String, port: u32 },
    ReachUnreachable { host: String },
    ReachTimeout { host: String, port: u32 },
    ReachWrongPort { host: String, port: u32 },
    PortInvalid,
    SetupHost { host: String },
    SetupPort { port: u32 },
    SetupUser { user: String },
    SetupSshName { name: String },
    SetupSshNameTaken { name: String },
    SetupSystem,
    SetupPassword { user: String, host: String },
    KeyName { server_id: String },
    KeyGenerate,
    KeyUnreadable,
    KeyMissing { source: String },
    KeyPublic,
    KeySystem,
    KeyInstall { rebuff: Rebuff, detail: String },
    KeyInstallWindows,
    HostKeyChanged,
    ServerAdded,
    ServerUnknown,
}

/// How `ssh` turned the app away, read from what it printed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rebuff {
    Password,
    NoPassword,
    HostKey,
    Unreachable,
    Other,
}

/// The field a refusal is written under; the others go to the foot of the form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldName {
    Host,
    Port,
    User,
    Slug,
    KeyFile,
    Password,
}

impl From<KeyError> for Phrase {
    fn from(error: KeyError) -> Self {
        match error {
            KeyError::Name { server_id } => Self::KeyName { server_id },
            KeyError::Generate | KeyError::Io(_) => Self::KeyGenerate,
            KeyError::Unreadable => Self::KeyUnreadable,
            KeyError::Missing { path } => Self::KeyMissing {
                source: path.display().to_string(),
            },
            KeyError::Public => Self::KeyPublic,
        }
    }
}

impl Phrase {
    pub fn field(&self) -> Option<FieldName> {
        match self {
            Self::SetupHost { .. } => Some(FieldName::Host),
            Self::SetupPort { .. } => Some(FieldName::Port),
            Self::SetupUser { .. } => Some(FieldName::User),
            Self::SetupSshName { .. } | Self::SetupSshNameTaken { .. } => Some(FieldName::Slug),
            Self::KeyUnreadable | Self::KeyMissing { .. } | Self::KeyPublic => {
                Some(FieldName::KeyFile)
            }
            Self::SetupPassword { .. } => Some(FieldName::Password),
            _ => None,
        }
    }

    /// The sentence and the remedy; a key install that `ssh` explained carries its last line as `detail`.
    pub fn said(&self, strings: &Strings) -> (String, Option<String>) {
        let words = &strings.servers;
        let port = |port: &u32| port.to_string();

        let (message, fix): (String, Option<&str>) = match self {
            Self::ReachRefused { host, port: at } => (
                fill(
                    words.refusal_reach_refused,
                    &[("host", host), ("port", &port(at))],
                ),
                Some(words.refusal_reach_refused_fix),
            ),
            Self::ReachUnreachable { host } => (
                fill(words.refusal_reach_unreachable, &[("host", host)]),
                Some(words.refusal_reach_unreachable_fix),
            ),
            Self::ReachTimeout { host, port: at } => (
                fill(
                    words.refusal_reach_timeout,
                    &[("host", host), ("port", &port(at))],
                ),
                Some(words.refusal_reach_timeout_fix),
            ),
            Self::ReachWrongPort { host, port: at } => (
                fill(
                    words.refusal_reach_wrong_port,
                    &[("host", host), ("port", &port(at))],
                ),
                Some(words.refusal_reach_wrong_port_fix),
            ),
            Self::PortInvalid => (
                words.refusal_port_invalid.to_owned(),
                Some(words.refusal_port_invalid_fix),
            ),
            Self::SetupHost { host } => (
                fill(words.refusal_setup_host, &[("host", host)]),
                Some(words.refusal_setup_host_fix),
            ),
            Self::SetupPort { port: at } => (
                fill(words.refusal_setup_port, &[("port", &port(at))]),
                Some(words.refusal_setup_port_fix),
            ),
            Self::SetupUser { user } => (
                fill(words.refusal_setup_user, &[("user", user)]),
                Some(words.refusal_setup_user_fix),
            ),
            Self::SetupSshName { name } => (
                fill(words.refusal_setup_ssh_name, &[("name", name)]),
                Some(words.refusal_setup_ssh_name_fix),
            ),
            Self::SetupSshNameTaken { name } => (
                fill(words.refusal_setup_ssh_name_taken, &[("name", name)]),
                Some(words.refusal_setup_ssh_name_taken_fix),
            ),
            Self::SetupSystem => (
                words.refusal_setup_system.to_owned(),
                Some(words.refusal_setup_system_fix),
            ),
            Self::SetupPassword { user, host } => (
                fill(
                    words.refusal_setup_password,
                    &[("user", user), ("host", host)],
                ),
                Some(words.refusal_setup_password_fix),
            ),
            Self::KeyName { server_id } => (
                fill(words.refusal_key_name, &[("serverId", server_id)]),
                Some(words.refusal_key_name_fix),
            ),
            Self::KeyGenerate => (
                words.refusal_key_generate.to_owned(),
                Some(words.refusal_key_generate_fix),
            ),
            Self::KeyUnreadable => (
                words.refusal_key_unreadable.to_owned(),
                Some(words.refusal_key_unreadable_fix),
            ),
            Self::KeyMissing { source } => (
                fill(words.refusal_key_missing, &[("source", source)]),
                Some(words.refusal_key_missing_fix),
            ),
            Self::KeyPublic => (
                words.refusal_key_public.to_owned(),
                Some(words.refusal_key_public_fix),
            ),
            Self::KeySystem => (
                words.refusal_key_system.to_owned(),
                Some(words.refusal_key_system_fix),
            ),
            Self::KeyInstall { rebuff, detail } => key_install(strings, *rebuff, detail),
            Self::KeyInstallWindows => (
                words.refusal_key_install_windows.to_owned(),
                Some(words.refusal_key_install_windows_fix),
            ),
            Self::HostKeyChanged => (
                words.refusal_host_key_changed.to_owned(),
                Some(words.refusal_host_key_changed_fix),
            ),
            Self::ServerAdded => (
                words.refusal_server_added.to_owned(),
                Some(words.refusal_server_added_fix),
            ),
            Self::ServerUnknown => (
                words.refusal_server_unknown.to_owned(),
                Some(words.refusal_server_unknown_fix),
            ),
        };

        (message, fix.map(str::to_owned))
    }

    /// Message and remedy on one line, for the sentence under a refused field.
    pub fn line(&self, strings: &Strings) -> String {
        match self.said(strings) {
            (message, Some(fix)) => format!("{message} {fix}"),
            (message, None) => message,
        }
    }
}

fn key_install(strings: &Strings, rebuff: Rebuff, detail: &str) -> (String, Option<&'static str>) {
    let words = &strings.servers;

    let (plain, with_detail, fix) = match rebuff {
        Rebuff::Password => (
            words.refusal_key_install_denied,
            words.refusal_key_install_denied_detail,
            Some(words.refusal_key_install_denied_fix),
        ),
        Rebuff::NoPassword => (
            words.refusal_key_install_keys_only,
            words.refusal_key_install_keys_only_detail,
            Some(words.refusal_key_install_keys_only_fix),
        ),
        Rebuff::HostKey => (
            words.refusal_key_install_host_key,
            words.refusal_key_install_host_key_detail,
            Some(words.refusal_key_install_host_key_fix),
        ),
        Rebuff::Unreachable => (
            words.refusal_key_install_unreachable,
            words.refusal_key_install_unreachable_detail,
            Some(words.refusal_key_install_unreachable_fix),
        ),
        Rebuff::Other => (
            words.refusal_key_install_failed,
            words.refusal_key_install_failed_detail,
            None,
        ),
    };

    if detail.is_empty() {
        (plain.to_owned(), fix)
    } else {
        (fill(with_detail, &[("detail", detail)]), fix)
    }
}

#[cfg(test)]
mod tests {
    use crate::i18n::Locale;

    use super::*;

    #[test]
    fn a_key_install_refusal_quotes_what_ssh_said_when_it_said_something() {
        let strings = Locale::En.strings();

        let (quoted, fix) = Phrase::KeyInstall {
            rebuff: Rebuff::Password,
            detail: "Permission denied (password).".into(),
        }
        .said(strings);
        let (plain, _) = Phrase::KeyInstall {
            rebuff: Rebuff::Password,
            detail: String::new(),
        }
        .said(strings);

        assert_eq!(
            quoted,
            "The server refused the password. It said: Permission denied (password)."
        );
        assert_eq!(plain, "The server refused the password.");
        assert!(fix.is_some());
    }

    #[test]
    fn a_refused_address_is_named_with_its_port() {
        let (message, _) = Phrase::ReachRefused {
            host: "203.0.113.10".into(),
            port: 2222,
        }
        .said(Locale::Fr.strings());

        assert_eq!(message, "Rien n'écoute sur le port 2222 de 203.0.113.10.");
    }
}
