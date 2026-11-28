use crate::Message;

pub(crate) static CATALOG: &[(&str, Message)] = &[
    ("cli.argument.unknown", Message { fr: "argument inconnu : %s", en: "unknown argument: %s" }),
    ("cli.option.unknown", Message { fr: "option inconnue : %s", en: "unknown option: %s" }),
    ("cli.port.unreadable", Message { fr: "port illisible : %s", en: "unreadable port: %s" }),
    ("cli.install.unreadable", Message { fr: "%s illisible : %s", en: "%s cannot be read: %s" }),
    (
        "cli.install.nothing",
        Message {
            fr: "aucun module à installer : %s est absent et --only n'est pas donné.",
            en: "no module to install: %s is absent and --only is not given.",
        },
    ),
    (
        "cli.install.nothing.fix",
        Message {
            fr: "Lancez l'installation depuis l'app, ou passez --only=<id>.",
            en: "Start the installation from the app, or pass --only=<id>.",
        },
    ),
    ("cli.step.done", Message { fr: "déjà fait", en: "already done" }),
    ("cli.step.replay", Message { fr: "relance : %s", en: "replay: %s" }),
    ("cli.summary.clean", Message { fr: "Aucune étape en échec. Rapport : %s", en: "No failed step. Report: %s" }),
    ("cli.summary.failed", Message { fr: "%d étape(s) en échec :", en: "%d failed step(s):" }),
    ("cli.summary.report", Message { fr: "Rapport : %s", en: "Report: %s" }),
    (
        "cli.enroll.token.expected",
        Message { fr: "token de rattachement attendu sur l'entrée standard", en: "enrolment token expected on standard input" },
    ),
    ("cli.enroll.done", Message { fr: "serveur rattaché", en: "server enrolled" }),
    (
        "cli.enroll.sync.failed",
        Message { fr: "premier état non lu, l'agent réessaiera : %s", en: "first state not read, the agent will retry: %s" },
    ),
];
