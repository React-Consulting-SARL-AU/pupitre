use crate::Message;

pub(crate) static CATALOG: &[(&str, Message)] = &[
    (
        "migrate.required.pending",
        Message {
            fr: "la configuration de ce serveur est en révision %d, cet agent en attend %d",
            en: "this server's configuration is at revision %d, this agent expects %d",
        },
    ),
    (
        "migrate.required.pending.fix",
        Message {
            fr: "Lancez la migration depuis l'app, ou `sudo pupitred migrate` sur le serveur.",
            en: "Run the migration from the app, or `sudo pupitred migrate` on the server.",
        },
    ),
    (
        "migrate.required.failed",
        Message {
            fr: "une migration de configuration a échoué : la configuration a été remise en l'état, et rien ne sera piloté sur ce serveur avant qu'elle passe",
            en: "a configuration migration failed: the configuration was put back as it was, and nothing will be driven on this server until it goes through",
        },
    ),
    (
        "migrate.required.failed.fix",
        Message {
            fr: "Lisez `sudo pupitred migrate --status` sur le serveur, puis relancez `sudo pupitred migrate`.",
            en: "Read `sudo pupitred migrate --status` on the server, then run `sudo pupitred migrate` again.",
        },
    ),
    (
        "migrate.required.ahead",
        Message {
            fr: "la configuration de ce serveur est en révision %d, cet agent n'en lit que %d : il est plus ancien que celui qui l'a configuré",
            en: "this server's configuration is at revision %d and this agent only reads %d: it is older than the one that configured it",
        },
    ),
    (
        "migrate.required.ahead.fix",
        Message {
            fr: "Installez un agent au moins aussi récent, ou revenez en arrière avec `sudo pupitred migrate --restore=<sauvegarde>`.",
            en: "Install an agent at least as recent, or go back with `sudo pupitred migrate --restore=<backup>`.",
        },
    ),
    (
        "migrate.busy",
        Message {
            fr: "une installation est en cours sur ce serveur : la migration attend qu'elle finisse",
            en: "an install is running on this server: the migration waits for it to finish",
        },
    ),
    (
        "migrate.busy.fix",
        Message {
            fr: "Relancez la migration quand l'installation en cours est terminée.",
            en: "Run the migration again once the install under way has finished.",
        },
    ),
    (
        "migrate.ledger.unreadable",
        Message {
            fr: "le registre des migrations %s est illisible (%s) : sans lui, l'agent ne sait pas quelle forme a la configuration, et n'y touche pas",
            en: "the migration ledger %s cannot be read (%s): without it the agent cannot tell what shape the configuration has, and leaves it alone",
        },
    ),
    (
        "migrate.ledger.unreadable.fix",
        Message {
            fr: "Remettez-le d'une sauvegarde de configuration : `sudo pupitred migrate --status` les liste, `sudo pupitred migrate --restore=<sauvegarde>` en remet une. Sans sauvegarde, supprimez %s pour que toutes les migrations soient rejouées depuis le début.",
            en: "Put it back from a configuration backup: `sudo pupitred migrate --status` lists them, `sudo pupitred migrate --restore=<backup>` puts one back. Without one, remove %s so that every migration is replayed from the start.",
        },
    ),
    ("migrate.backup.unknown", Message { fr: "sauvegarde de configuration inconnue : %s", en: "unknown configuration backup: %s" }),
    (
        "migrate.backup.unknown.fix",
        Message {
            fr: "Listez celles que la machine garde avec `sudo pupitred migrate --status`.",
            en: "List the ones the machine keeps with `sudo pupitred migrate --status`.",
        },
    ),
    (
        "migrate.status.revision",
        Message { fr: "configuration : révision %d, attendue %d (%s)", en: "configuration: revision %d, expected %d (%s)" },
    ),
    ("migrate.status.applied", Message { fr: "migrations appliquées :", en: "migrations applied:" }),
    ("migrate.status.pending", Message { fr: "migrations en attente :", en: "migrations owed:" }),
    ("migrate.status.none", Message { fr: "aucune", en: "none" }),
    ("migrate.status.backups", Message { fr: "sauvegardes gardées :", en: "backups kept:" }),
    ("migrate.done", Message { fr: "configuration migrée en révision %d.", en: "configuration migrated to revision %d." }),
    (
        "migrate.nothing",
        Message { fr: "configuration déjà en révision %d, rien à faire.", en: "configuration already at revision %d, nothing to do." },
    ),
    ("migrate.failed", Message { fr: "migration %d (%s) refusée : %s", en: "migration %d (%s) refused: %s" }),
    (
        "migrate.restored",
        Message {
            fr: "la configuration d'avant la migration a été remise en place depuis %s.",
            en: "the configuration from before the migration was put back from %s.",
        },
    ),
    (
        "migrate.restore.done",
        Message {
            fr: "sauvegarde %s restaurée : configuration en révision %d.", en: "backup %s restored: configuration at revision %d."
        },
    ),
    ("migrate.argument.unknown", Message { fr: "argument inconnu : %s", en: "unknown argument: %s" }),
];
