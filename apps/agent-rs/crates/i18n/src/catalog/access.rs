use crate::Message;

pub(crate) static CATALOG: &[(&str, Message)] = &[
    ("access.unreadable", Message { fr: "%s illisible : %s", en: "%s cannot be read: %s" }),
    ("access.key.taken", Message { fr: "une clé d'accès porte déjà l'identifiant %s", en: "an access key already carries the id %s" }),
    (
        "access.key.taken.fix",
        Message {
            fr: "Créez la clé à nouveau : l'app tire un autre identifiant.", en: "Create the key again: the app draws another id."
        },
    ),
    ("access.key.unknown", Message { fr: "aucune clé d'accès ne porte l'identifiant %s", en: "no access key carries the id %s" }),
    (
        "access.key.unknown.fix",
        Message {
            fr: "Relisez la liste des clés : elle a été révoquée depuis une autre session.",
            en: "Read the list of keys again: it was revoked from another session.",
        },
    ),
    (
        "access.busy",
        Message {
            fr: "les clés d'accès sont en cours d'écriture par une autre session",
            en: "the access keys are being written by another session",
        },
    ),
    ("access.busy.fix", Message { fr: "Réessayez dans un instant.", en: "Try again in a moment." }),
];
