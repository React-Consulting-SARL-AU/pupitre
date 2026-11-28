use std::cell::Cell;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

pub use gocompat::fmt::Arg;

mod catalog;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Locale {
    Fr,
    En,
}

pub const DEFAULT: Locale = Locale::En;

impl Locale {
    pub fn as_str(self) -> &'static str {
        match self {
            Locale::Fr => "fr",
            Locale::En => "en",
        }
    }

    fn parse(locale: &str) -> Option<Locale> {
        match locale {
            "fr" => Some(Locale::Fr),
            "en" => Some(Locale::En),
            _ => None,
        }
    }

    fn code(self) -> u8 {
        match self {
            Locale::Fr => 1,
            Locale::En => 2,
        }
    }

    fn from_code(code: u8) -> Locale {
        if code == 1 { Locale::Fr } else { DEFAULT }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Message {
    pub fr: &'static str,
    pub en: &'static str,
}

// One serve process answers one SSH session, which lets the locale live at the process level.
static CURRENT: AtomicU8 = AtomicU8::new(2);

thread_local! {
    static ISOLATED: Cell<Option<Locale>> = const { Cell::new(None) };
}

/// Runs `body` with a locale of its own thread, so parallel tests never see each other's `hello`.
pub fn isolated<R>(body: impl FnOnce() -> R) -> R {
    let previous = ISOLATED.with(|cell| cell.replace(Some(DEFAULT)));
    let result = body();
    ISOLATED.with(|cell| cell.set(previous));

    result
}

fn store(locale: Locale) {
    let isolated = ISOLATED.with(|cell| {
        if cell.get().is_some() {
            cell.set(Some(locale));
            return true;
        }

        false
    });

    if !isolated {
        CURRENT.store(locale.code(), Ordering::Relaxed);
    }
}

pub fn use_locale(locale: &str) -> Locale {
    if let Some(known) = Locale::parse(locale) {
        store(known);
    }

    current()
}

/// `dev` is typed outside any hello, so the login shell's LANG and LC_*, which ssh forwards, name the language.
pub fn from_env(getenv: impl Fn(&str) -> String) -> Locale {
    for name in ["PUPITRE_LOCALE", "LC_ALL", "LC_MESSAGES", "LANG"] {
        let language = language_of(&getenv(name));
        if known(&language) {
            return use_locale(&language);
        }
    }

    current()
}

// fr_FR.UTF-8 is French; C and POSIX name no language at all.
fn language_of(value: &str) -> String {
    let value = value.split('.').next().unwrap_or_default();
    let value = value.split('_').next().unwrap_or_default();

    value.to_lowercase()
}

pub fn current() -> Locale {
    ISOLATED.with(Cell::get).unwrap_or_else(|| Locale::from_code(CURRENT.load(Ordering::Relaxed)))
}

pub fn known(locale: &str) -> bool {
    Locale::parse(locale).is_some()
}

fn catalog() -> &'static HashMap<&'static str, Message> {
    static CATALOG: OnceLock<HashMap<&'static str, Message>> = OnceLock::new();

    CATALOG.get_or_init(|| catalog::PARTS.iter().flat_map(|part| part.iter().copied()).collect())
}

pub fn message(key: &str) -> Option<Message> {
    catalog().get(key).copied()
}

pub fn keys() -> Vec<&'static str> {
    let mut keys: Vec<&'static str> = catalog().keys().copied().collect();
    keys.sort_unstable();

    keys
}

/// An unknown key renders as the key itself: a strange message beats an empty field.
pub fn t(key: &str, args: &[Arg]) -> String {
    in_locale(current(), key, args)
}

/// For a reader other than the session's, such as a visitor of a protected site.
pub fn in_locale(locale: Locale, key: &str, args: &[Arg]) -> String {
    let Some(message) = message(key) else {
        return key.to_string();
    };

    let text = match locale {
        Locale::En => message.en,
        Locale::Fr => message.fr,
    };

    if args.is_empty() {
        return text.to_string();
    }

    gocompat::fmt::sprintf(text, args)
}

pub fn count(count: i64, one: &str, many: &str) -> String {
    let turns = match current() {
        Locale::En => count != 1,
        Locale::Fr => count > 1,
    };

    t(if turns { many } else { one }, &[Arg::Int(count)])
}

#[macro_export]
macro_rules! t {
    ($key:expr $(, $arg:expr)* $(,)?) => {
        $crate::t($key, &[$($crate::Arg::from($arg)),*])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_locale_follows_hello_and_ignores_the_unknown() {
        isolated(|| {
            assert_eq!(use_locale("fr"), Locale::Fr);
            assert_eq!(use_locale("de"), Locale::Fr);
            assert_eq!(use_locale("en"), Locale::En);
        });
    }

    #[test]
    fn the_environment_names_the_language() {
        isolated(|| {
            let env = |name: &str| {
                if name == "LANG" { "fr_FR.UTF-8".to_string() } else { "C".to_string() }
            };

            assert_eq!(from_env(env), Locale::Fr);
        });
    }

    #[test]
    fn an_unknown_key_renders_as_itself() {
        assert_eq!(t!("no.such.key", 3), "no.such.key");
    }
}
