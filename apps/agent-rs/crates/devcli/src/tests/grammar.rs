use super::*;

#[test]
fn usage_names_every_verb_in_both_languages() {
    i18n::isolated(|| {
        for (locale, first) in [("en", "usage: pupitred dev"), ("fr", "usage : pupitred dev")] {
            i18n::use_locale(locale);

            let usage = usage();

            assert!(usage.starts_with(first), "{locale}: {:?}", usage.lines().next());

            for verb in grammar() {
                assert!(usage.contains(&format!("\n  {} ", verb.name)), "{locale}: the usage does not name {}", verb.name);
                assert!(
                    usage.contains(&verb.help),
                    "{locale}: {} is described as {:?}, which the usage does not carry",
                    verb.name,
                    verb.help
                );
            }
        }
    });
}
