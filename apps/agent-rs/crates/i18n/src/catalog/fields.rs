use crate::Message;

pub(crate) static CATALOG: &[(&str, Message)] = &[
    ("field.problem.required", Message { fr: "ce champ est obligatoire", en: "this field is required" }),
    ("field.problem.type", Message { fr: "une valeur de type %s est attendue", en: "a %s is expected" }),
    ("field.problem.min", Message { fr: "trop petit : attendu %s", en: "too small: %s expected" }),
    ("field.problem.max", Message { fr: "trop grand : attendu %s", en: "too large: %s expected" }),
    ("field.problem.minLength", Message { fr: "trop court : %s caractères au minimum", en: "too short: %s characters at least" }),
    ("field.problem.maxLength", Message { fr: "trop long : %s caractères au maximum", en: "too long: %s characters at most" }),
    ("field.problem.options", Message { fr: "valeur inconnue : attendu %s", en: "unknown value: expected %s" }),
    ("field.problem.pattern", Message { fr: "cette valeur n'a pas la forme attendue", en: "this value does not have the expected shape" }),
    ("field.problem.connection", Message { fr: "aucun compte %s n'est connecté", en: "no %s account is connected" }),
    ("field.problem.format.port", Message { fr: "un port entre 1 et 65535 est attendu", en: "a port between 1 and 65535 is expected" }),
    (
        "field.problem.format.hostname",
        Message { fr: "un nom d'hôte est attendu, sans espace ni slash", en: "a hostname is expected, with no space and no slash" },
    ),
    (
        "field.problem.format.domain",
        Message {
            fr: "un domaine est attendu, comme flyleaf.dev, sans schéma ni slash",
            en: "a domain is expected, like flyleaf.dev, with no scheme and no slash",
        },
    ),
    ("field.problem.format.email", Message { fr: "une adresse e-mail est attendue", en: "an email address is expected" }),
    (
        "field.problem.format.identifier",
        Message {
            fr: "un identifiant est attendu : minuscules, chiffres et tirets bas, commençant par une lettre",
            en: "an identifier is expected: lower case, digits and underscores, starting with a letter",
        },
    ),
    (
        "field.problem.format.path",
        Message {
            fr: "un chemin absolu est attendu, sans espace, commençant par /",
            en: "an absolute path is expected, with no space, starting with /",
        },
    ),
    (
        "field.problem.format.timezone",
        Message { fr: "un fuseau IANA est attendu, comme Europe/Paris", en: "an IANA time zone is expected, like Europe/Paris" },
    ),
    ("field.problem.format.size", Message { fr: "une taille est attendue, comme 256M ou 1G", en: "a size is expected, like 256M or 1G" }),
    ("field.problem.format.url", Message { fr: "une adresse http ou https est attendue", en: "an http or https address is expected" }),
    ("field.invalid.config", Message { fr: "la configuration est refusée : %s", en: "the configuration is refused: %s" }),
    (
        "field.invalid.config.fix",
        Message {
            fr: "Corrigez les champs signalés dans l'écran de configuration, puis relancez l'installation.",
            en: "Fix the fields marked on the configuration screen, then run the installation again.",
        },
    ),
    ("field.invalid.one", Message { fr: "%s · %s : %s", en: "%s · %s: %s" }),
    (
        "field.managed.refused",
        Message {
            fr: "%s : le champ %s est géré, et ce module ne déclare aucune connexion",
            en: "%s: field %s is managed, and this module declares no connection",
        },
    ),
    (
        "field.managed.refused.fix",
        Message {
            fr: "Retirez ce champ de la requête : seul un module qui déclare une connexion en porte un.",
            en: "Drop that field from the request: only a module that declares a connection carries one.",
        },
    ),
    (
        "field.port.taken",
        Message { fr: "le port %s est déjà écouté sur cette machine", en: "port %s is already listening on this machine" },
    ),
    ("field.path.occupied", Message { fr: "%s existe et n'est pas un dossier", en: "%s exists and is not a directory" }),
    (
        "field.timezone.unknown",
        Message { fr: "cette machine ne connaît pas le fuseau %s", en: "this machine does not know the %s time zone" },
    ),
];
