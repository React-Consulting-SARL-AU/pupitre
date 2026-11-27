use crate::Message;

pub(crate) static CATALOG: &[(&str, Message)] = &[
    ("gate.page.title", Message { fr: "Accès protégé", en: "Protected access" }),
    (
        "gate.page.lead",
        Message { fr: "Ce site ne s'ouvre qu'avec une clé d'accès Pupitre.", en: "This site opens only with a Pupitre access key." },
    ),
    ("gate.page.label", Message { fr: "Clé d'accès", en: "Access key" }),
    ("gate.page.action", Message { fr: "Ouvrir le site", en: "Open the site" }),
    (
        "gate.page.hint",
        Message {
            fr: "Le propriétaire du serveur crée les clés dans Pupitre, dans la configuration du projet, onglet Accès.",
            en: "The server's owner creates keys in Pupitre, in the project's configuration, Access tab.",
        },
    ),
    (
        "gate.page.refused",
        Message {
            fr: "Cette clé n'ouvre pas ce site : elle est inconnue, révoquée ou limitée à d'autres projets.",
            en: "This key does not open this site: it is unknown, revoked or limited to other projects.",
        },
    ),
    (
        "gate.page.throttled",
        Message {
            fr: "Trop de clés refusées depuis cette adresse. Réessayez dans dix minutes.",
            en: "Too many refused keys from this address. Try again in ten minutes.",
        },
    ),
    ("gate.api.required", Message { fr: "clé d'accès requise", en: "access key required" }),
    (
        "gate.api.required.fix",
        Message {
            fr: "Envoyez la clé dans l'en-tête %s, ou dans le paramètre %s là où un en-tête ne se pose pas (WebSocket, EventSource).",
            en: "Send the key in the %s header, or in the %s query parameter where a header cannot be set (WebSocket, EventSource).",
        },
    ),
    ("gate.api.throttled", Message { fr: "trop de clés refusées depuis cette adresse", en: "too many refused keys from this address" }),
    ("gate.api.throttled.fix", Message { fr: "Réessayez dans dix minutes.", en: "Try again in ten minutes." }),
];
