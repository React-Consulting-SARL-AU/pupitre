pub struct Import {
    pub eyebrow: &'static str,
    pub title: &'static str,
    pub source: &'static str,
    pub run: &'static str,
    pub skip: &'static str,
    pub done: &'static str,
    pub report: &'static str,
    pub taken: &'static str,
    pub skipped: &'static str,
    pub failed: &'static str,
    pub prompt_mac: &'static str,
    pub prompt_linux: &'static str,
}

pub(super) const EN: Import = Import {
    eyebrow: "First launch",
    title: "Take over the servers of the Pupitre app",
    source: "Read from",
    run: "Import",
    skip: "Start without them",
    done: "Open Pupitre",
    report: "What was taken",
    taken: "taken",
    skipped: "kept as it was: {reason}",
    failed: "not taken: {reason}",
    prompt_mac: "macOS will ask to let Pupitre read the keychain item {item}: it opens the secrets the app kept. Without it, the servers come across and their secrets stay behind.",
    prompt_linux: "The system may ask to unlock the keyring that holds {application}'s secrets. Without it, the servers come across and their secrets stay behind.",
};

pub(super) const FR: Import = Import {
    eyebrow: "Premier lancement",
    title: "Reprendre les serveurs de l'app Pupitre",
    source: "Lu depuis",
    run: "Importer",
    skip: "Commencer sans eux",
    done: "Ouvrir Pupitre",
    report: "Ce qui a été repris",
    taken: "repris",
    skipped: "laissé tel quel : {reason}",
    failed: "non repris : {reason}",
    prompt_mac: "macOS va demander de laisser Pupitre lire l'élément de trousseau {item} : il ouvre les secrets que l'app gardait. Sans lui, les serveurs passent et leurs secrets restent derrière.",
    prompt_linux: "Le système peut demander de déverrouiller le trousseau qui tient les secrets de {application}. Sans lui, les serveurs passent et leurs secrets restent derrière.",
};
