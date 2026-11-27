use crate::Message;

pub(crate) static CATALOG: &[(&str, Message)] = &[
    ("module.notInstalled", Message { fr: "%s n'est pas installé sur ce serveur", en: "%s is not installed on this server" }),
    ("module.notInstalled.fix", Message { fr: "Installez %s depuis le catalogue de l'app.", en: "Install %s from the app's catalogue." }),
    ("engine.report.unreadable", Message { fr: "rapport illisible %s : %s", en: "the report cannot be read %s: %s" }),
    ("engine.step.panic", Message { fr: "panic : %v", en: "panic: %v" }),
    (
        "engine.report.none",
        Message {
            fr: "aucun rapport : aucune installation n'a encore eu lieu sur ce serveur",
            en: "no report: no installation has happened on this server yet",
        },
    ),
    (
        "engine.report.none.fix",
        Message {
            fr: "Lancez install depuis l'app, ou sudo pupitred install sur le serveur.",
            en: "Run install from the app, or sudo pupitred install on the server.",
        },
    ),
    ("engine.remembered.unreadable", Message { fr: "%s illisible : %s", en: "%s cannot be read: %s" }),
    (
        "engine.remembered.unreadable.fix",
        Message {
            fr: "Corrigez ou supprimez %s sur le serveur, puis relancez l'installation depuis l'app.",
            en: "Fix or delete %s on the server, then run the installation again from the app.",
        },
    ),
    ("engine.busy", Message { fr: "une installation est déjà en cours", en: "an installation is already running" }),
    ("engine.busy.fix", Message { fr: "Attendez la fin de l'installation en cours.", en: "Wait for the running installation to finish." }),
    (
        "engine.conflict.installed",
        Message { fr: "%s est en conflit avec %s, déjà installé", en: "%s conflicts with %s, which is already installed" },
    ),
    ("engine.conflict.installed.fix", Message { fr: "Désinstallez %s d'abord.", en: "Uninstall %s first." }),
    (
        "engine.defer.mandatory",
        Message {
            fr: "%s ne peut pas être remis à plus tard : la machine ne fonctionne pas sans lui",
            en: "%s cannot be put off: the machine does not work without it",
        },
    ),
    (
        "engine.defer.mandatory.fix",
        Message { fr: "Répondez aux questions de %s avant d'installer.", en: "Answer the questions of %s before installing." },
    ),
    ("resolve.conflict", Message { fr: "les modules %s et %s sont en conflit", en: "modules %s and %s conflict" }),
    ("resolve.conflict.fix", Message { fr: "Retirez l'un des deux de la sélection.", en: "Take one of the two out of the selection." }),
    ("resolve.cycle", Message { fr: "dépendances circulaires entre les modules %s", en: "circular dependencies between modules %s" }),
    ("resolve.module.unknown", Message { fr: "module inconnu : %s", en: "unknown module: %s" }),
    (
        "resolve.module.unknown.fix",
        Message { fr: "Demandez catalog pour la liste des modules de cet agent.", en: "Ask catalog for the list of this agent's modules." },
    ),
    (
        "report.interrupted",
        Message {
            fr: "l'exécution a été interrompue avant la fin de cette étape : l'agent s'est arrêté sans la finir",
            en: "the run was interrupted before this step ended: the agent stopped without finishing it",
        },
    ),
];
