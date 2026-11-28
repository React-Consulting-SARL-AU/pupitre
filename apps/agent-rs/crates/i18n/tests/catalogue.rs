use std::collections::HashMap;

use i18n::{DEFAULT, Locale};

const ACCENTS: &[char] = &['é', 'è', 'ê', 'ë', 'à', 'â', 'ç', 'ù', 'û', 'î', 'ï', 'ô', 'œ', 'É', 'È', 'Ê', 'À', 'Ç', 'Ù', 'Ô'];

#[test]
fn the_two_languages_have_the_same_keys_and_none_is_empty() {
    for key in i18n::keys() {
        let message = i18n::message(key).expect("a listed key resolves");

        assert!(!message.fr.trim().is_empty(), "{key}: the French phrase is empty");
        assert!(!message.en.trim().is_empty(), "{key}: the English phrase is empty");
    }
}

#[test]
fn no_french_accent_survives_in_english() {
    for key in i18n::keys() {
        let english = i18n::message(key).expect("a listed key resolves").en;

        assert!(!english.contains(ACCENTS), "{key}: the English phrase carries a French accent: {english}");
    }
}

#[test]
fn the_session_language_decides() {
    i18n::isolated(|| {
        i18n::use_locale("fr");
        assert_eq!(i18n::t!("cli.step.done"), "déjà fait");

        i18n::use_locale("en");
        assert_eq!(i18n::t!("cli.step.done"), "already done");
    });
}

#[test]
fn an_unknown_language_changes_nothing() {
    i18n::isolated(|| {
        i18n::use_locale("en");

        assert_eq!(i18n::use_locale("de"), Locale::En);
        assert!(!i18n::known("de"), "de is not a language the product serves");
    });
}

#[test]
fn an_unknown_key_renders_itself() {
    assert_eq!(i18n::t!("clé.inconnue"), "clé.inconnue");
}

#[test]
fn arguments_are_filled_in() {
    i18n::isolated(|| {
        i18n::use_locale("en");
        assert_eq!(i18n::t!("probe.port.taken", 3), "Port 3 is already listened on.");

        i18n::use_locale("fr");
        assert_eq!(i18n::t!("probe.port.taken.by", 80, "nginx"), "Le port 80 est déjà écouté par nginx.");
    });
}

#[test]
fn explicit_indexes_reuse_an_argument() {
    i18n::isolated(|| {
        i18n::use_locale("en");
        assert_eq!(
            i18n::t!("field.mongodb.version.held", "7.0", "8.0"),
            "the server runs on MongoDB 7.0: move it to 8.0 by hand (db.adminCommand({ setFeatureCompatibilityVersion: \"7.0\", confirm: true }), then the 8.0 packages) before changing the version here"
        );
        assert_eq!(
            i18n::t!("warn.mise.prune.foreign", "node", "22"),
            "node 22 was not installed by Pupitre and stays in place: mise uninstall node@22 to remove it"
        );
    });
}

#[test]
fn an_english_session_carries_no_french_accent() {
    i18n::isolated(|| {
        i18n::use_locale("en");

        for key in i18n::keys() {
            let rendered = i18n::t(key, &[]);
            assert!(!rendered.contains(ACCENTS), "{key}: French accent in an English session — {rendered}");
        }
    });
}

#[test]
fn the_locale_comes_from_the_readers_shell() {
    let cases: [(&[(&str, &str)], Locale); 6] = [
        (&[("LANG", "fr_FR.UTF-8")], Locale::Fr),
        (&[("LC_ALL", "fr_FR.UTF-8"), ("LANG", "en_US.UTF-8")], Locale::Fr),
        (&[("PUPITRE_LOCALE", "en"), ("LC_ALL", "fr_FR.UTF-8")], Locale::En),
        (&[("LANG", "C.UTF-8")], DEFAULT),
        (&[("LANG", "de_DE.UTF-8")], DEFAULT),
        (&[], DEFAULT),
    ];

    i18n::isolated(|| {
        for (env, expected) in cases {
            i18n::use_locale(DEFAULT.as_str());

            let env: HashMap<&str, &str> = env.iter().copied().collect();
            let got = i18n::from_env(|name| env.get(name).copied().unwrap_or_default().to_string());

            assert_eq!(got, expected, "{env:?}");
        }
    });
}

#[test]
fn count_follows_each_language_plural() {
    i18n::isolated(|| {
        let one = "validate.array.min_items.one";
        let many = "validate.array.min_items.many";

        i18n::use_locale("en");
        assert_eq!(i18n::count(1, one, many), "must hold at least 1 item");
        assert_eq!(i18n::count(0, one, many), "must hold at least 0 items");

        i18n::use_locale("fr");
        assert_eq!(i18n::count(0, one, many), "doit compter au moins 0 élément");
        assert_eq!(i18n::count(2, one, many), "doit compter au moins 2 éléments");
    });
}
