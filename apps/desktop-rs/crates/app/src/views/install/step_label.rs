use crate::i18n::{Locale, fill};

/// A step the agent names is worded when the app knows it, by its verb when it has one, else shown as sent.
pub fn step_label(locale: Locale, step: &str) -> String {
    let words = &locale.strings().install_steps;

    if let Some(known) = words.step(step) {
        return known.to_owned();
    }

    step.split_once('-')
        .filter(|(verb, _)| !verb.is_empty())
        .and_then(|(verb, thing)| {
            words
                .verb(verb)
                .map(|template| fill(template, &[("thing", thing)]))
        })
        .unwrap_or_else(|| step.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_step_a_verb_and_an_unknown_step() {
        assert_eq!(
            step_label(Locale::Fr, "create-roles"),
            "Créer les rôles de la base"
        );
        assert_eq!(step_label(Locale::En, "install-ripgrep"), "Install ripgrep");
        assert_eq!(step_label(Locale::En, "tune-kernel"), "tune-kernel");
    }
}
