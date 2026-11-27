use crate::Message;

pub(crate) static CATALOG: &[(&str, Message)] = &[
    (
        "protocol.secrets.fix",
        Message {
            fr: r#"Écris les secrets en JSON sur une seule ligne de l'entrée standard, juste après la requête : {"<clé>":"<valeur>"}."#,
            en: r#"Write the secrets as JSON on a single line of standard input, right after the request: {"<key>":"<value>"}."#,
        },
    ),
    ("protocol.secrets.missing", Message { fr: "ligne de secrets absente : %s", en: "the secrets line is missing: %s" }),
    ("protocol.hello.required", Message { fr: "hello attendu avant toute commande", en: "hello is expected before any command" }),
    (
        "protocol.hello.required.fix",
        Message { fr: "Envoyez hello {app_version, protocol} en premier.", en: "Send hello {app_version, protocol} first." },
    ),
    ("protocol.command.unknown", Message { fr: "commande inconnue : %s", en: "unknown command: %s" }),
    (
        "protocol.license.required",
        Message {
            fr: "licence requise : ce serveur est en mode restreint",
            en: "a licence is required: this server is in restricted mode",
        },
    ),
    (
        "protocol.license.required.fix",
        Message {
            fr: "Ouvrez %s : Pupitre est gratuit jusqu'à 3 serveurs par organisation, une licence est requise au-delà.",
            en: "Open %s: Pupitre is free for up to 3 servers per organization, a licence is required beyond that.",
        },
    ),
    ("protocol.internal", Message { fr: "erreur interne : %s", en: "internal error: %s" }),
    (
        "protocol.secrets.unreadable",
        Message {
            fr: "ligne de secrets illisible : un objet JSON sur une ligne est attendu",
            en: "the secrets line is unreadable: a JSON object on one line is expected",
        },
    ),
    ("protocol.params.invalid", Message { fr: "paramètres invalides : %s", en: "invalid parameters: %s" }),
    ("protocol.params.unreadable", Message { fr: "paramètres illisibles : %s", en: "the parameters cannot be read: %s" }),
    ("protocol.request.invalid", Message { fr: "requête invalide : %s", en: "invalid request: %s" }),
    (
        "protocol.id.not_increasing",
        Message {
            fr: "id %d refusé : l'id doit être strictement croissant, dernier id reçu %d",
            en: "id %d is refused: an id has to grow strictly, last id received %d",
        },
    ),
    (
        "protocol.secrets.stdin_closed",
        Message { fr: "l'entrée standard s'est fermée après la requête", en: "standard input closed after the request" },
    ),
    ("protocol.secrets.next_is_request", Message { fr: "la ligne suivante est une requête", en: "the next line is a request" }),
    (
        "protocol.mismatch",
        Message {
            fr: "protocole %d non pris en charge : cet agent parle le protocole %d",
            en: "protocol %d is not supported: this agent speaks protocol %d",
        },
    ),
    (
        "protocol.mismatch.fix",
        Message {
            fr: "Mettez à jour l'agent avec agent.upgrade, ou l'app, jusqu'au protocole %d.",
            en: "Update the agent with agent.upgrade, or the app, up to protocol %d.",
        },
    ),
    (
        "protocol.app.too_old",
        Message {
            fr: "app %s trop ancienne : cet agent %s sert les apps %s et plus récentes",
            en: "app %s is too old: this agent %s serves apps %s and newer",
        },
    ),
    (
        "protocol.app.too_old.fix",
        Message {
            fr: "Mettez à jour Pupitre jusqu'à la version %s, puis rouvrez ce serveur.",
            en: "Update Pupitre to version %s, then open this server again.",
        },
    ),
    (
        "protocol.agent.too_old",
        Message {
            fr: "agent %s trop ancien : l'app %s pilote les agents %s et plus récents",
            en: "agent %s is too old: app %s drives agents %s and newer",
        },
    ),
    (
        "protocol.agent.too_old.fix",
        Message {
            fr: "Mettez à jour cet agent jusqu'à la version %s depuis le bandeau de mise à jour de l'app.",
            en: "Update this agent to version %s from the app's update banner.",
        },
    ),
];
