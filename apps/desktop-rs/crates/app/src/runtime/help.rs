//! Electron's `help-links.ts`: the site's pages in the reader's language, and a support mail that names the build.

use gpui::App;

use crate::i18n::{Locale, locale};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpPage {
    Docs,
    Legal,
}

impl HelpPage {
    fn path(self) -> &'static str {
        match self {
            Self::Docs => "docs",
            Self::Legal => "legal",
        }
    }
}

fn site_page(page: HelpPage, locale: Locale) -> String {
    let prefix = match locale {
        Locale::Fr => "/fr",
        Locale::En => "",
    };

    format!("{}{prefix}/{}", platform::SITE_ORIGIN, page.path())
}

fn system_name() -> &'static str {
    match std::env::consts::OS {
        "macos" => "macOS",
        "linux" => "Linux",
        "windows" => "Windows",
        other => other,
    }
}

/// RFC 3986's unreserved characters stay; everything else, spaces included, is escaped as a mail client expects.
fn escaped(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// The first answer need not ask which build and which system wrote.
fn support_mail(locale: Locale) -> String {
    let build = format!(
        "Pupitre {} · {} · {}",
        env!("CARGO_PKG_VERSION"),
        system_name(),
        std::env::consts::ARCH
    );
    let subject = locale.strings().menu.support_subject;

    format!(
        "mailto:{}?body={}&subject={}",
        platform::SUPPORT_CONTACT,
        escaped(&format!("\n\n—\n{build}")),
        escaped(subject)
    )
}

pub fn open_help(page: HelpPage, cx: &mut App) {
    cx.open_url(&site_page(page, locale(cx)));
}

/// A mail to support (`LEGAL_CONTACTS.support`).
pub fn contact_support(cx: &mut App) {
    cx.open_url(&support_mail(locale(cx)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_site_pages_follow_the_language() {
        assert_eq!(
            site_page(HelpPage::Docs, Locale::En),
            format!("{}/docs", platform::SITE_ORIGIN)
        );
        assert_eq!(
            site_page(HelpPage::Legal, Locale::Fr),
            format!("{}/fr/legal", platform::SITE_ORIGIN)
        );
    }

    #[test]
    fn the_support_mail_names_the_build_and_escapes_every_space() {
        let mail = support_mail(Locale::Fr);

        assert!(mail.starts_with(&format!("mailto:{}?body=", platform::SUPPORT_CONTACT)));
        assert!(mail.contains(&escaped(env!("CARGO_PKG_VERSION"))));
        assert!(mail.ends_with("&subject=Support%20Pupitre"));
        assert!(!mail.contains(' '));
        assert!(!mail.contains('+'));
    }
}
