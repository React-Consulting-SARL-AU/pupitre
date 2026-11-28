use crate::Message;

pub(crate) static CATALOG: &[(&str, Message)] = &[
    (
        "selfupdate.signature.bad",
        Message {
            fr: "le binaire de la version %s ne correspond pas à sa signature : rien n'a été installé",
            en: "the binary of version %s does not match its signature: nothing was installed",
        },
    ),
    (
        "selfupdate.signature.bad.fix",
        Message {
            fr: "Relancez la mise à jour depuis l'app ; si le refus persiste, signalez-le, le binaire publié est en cause.",
            en: "Run the update again from the app; if it keeps refusing, report it, the published binary is at fault.",
        },
    ),
    ("selfupdate.signature.unverifiable", Message { fr: "signature invérifiable : %s", en: "the signature cannot be verified: %s" }),
    (
        "selfupdate.signature.unverifiable.fix",
        Message {
            fr: "Relancez la mise à jour ; la signature vient de la plateforme, qui publie celle de la version demandée.",
            en: "Run the update again; the signature comes from the platform, which publishes the one of the version asked for.",
        },
    ),
    (
        "selfupdate.corrupted",
        Message {
            fr: "le binaire de la version %s a l'empreinte %s, la plateforme en annonce %s : rien n'a été installé",
            en: "the binary of version %s has digest %s, the platform announces %s: nothing was installed",
        },
    ),
    (
        "selfupdate.corrupted.fix",
        Message {
            fr: "Relancez la mise à jour ; si le refus persiste, signalez-le, le téléchargement de cette version est en cause.",
            en: "Run the update again; if it keeps refusing, report it, the download of this version is at fault.",
        },
    ),
    (
        "selfupdate.downgrade.refused",
        Message {
            fr: "la version %s est antérieure à %s, que ce serveur ne redescend pas en dessous : rien n'a été installé",
            en: "version %s is older than %s, which this server does not go below: nothing was installed",
        },
    ),
    (
        "selfupdate.downgrade.refused.fix",
        Message {
            fr: "Installez %s ou plus récent ; pour revenir en arrière malgré tout, relancez avec allow_downgrade.",
            en: "Install %s or newer; to go back anyway, run again with allow_downgrade.",
        },
    ),
    (
        "selfupdate.metadata.unreadable",
        Message { fr: "empreinte de la version %s illisible : %s", en: "the digest of version %s cannot be read: %s" },
    ),
    (
        "selfupdate.platform.unreachable.fix",
        Message {
            fr: "Vérifiez que le serveur joint la plateforme en HTTPS sortant, puis relancez la mise à jour.",
            en: "Check that the server reaches the platform over outbound HTTPS, then run the update again.",
        },
    ),
    (
        "selfupdate.version.unpublished",
        Message {
            fr: "la plateforme ne publie pas la version %s pour cette architecture",
            en: "the platform does not publish version %s for this architecture",
        },
    ),
    (
        "selfupdate.version.unpublished.fix",
        Message {
            fr: "Choisissez une version publiée, ou laissez l'app demander la dernière.",
            en: "Pick a published version, or let the app ask for the latest.",
        },
    ),
    (
        "selfupdate.token.refused",
        Message { fr: "la plateforme refuse le token de ce serveur : %s", en: "the platform refuses this server's token: %s" },
    ),
    (
        "selfupdate.token.refused.fix",
        Message { fr: "Ouvrez %s pour rétablir la licence de ce serveur.", en: "Open %s to restore this server's licence." },
    ),
    ("selfupdate.download.failed", Message { fr: "téléchargement impossible : %s", en: "the download failed: %s" }),
    ("selfupdate.state.unreadable", Message { fr: "version cible illisible : %s", en: "the target version cannot be read: %s" }),
    (
        "selfupdate.state.unreadable.fix",
        Message {
            fr: "Passez la version à installer dans les paramètres de agent.upgrade.",
            en: "Pass the version to install in the parameters of agent.upgrade.",
        },
    ),
    ("selfupdate.restart.failed", Message { fr: "la version %s n'a pas pu redémarrer : %s", en: "version %s could not restart: %s" }),
    (
        "selfupdate.restart.failed.fix",
        Message {
            fr: "Regardez journalctl -u pupitred sur le serveur, puis relancez la mise à jour.",
            en: "Look at journalctl -u pupitred on the server, then run the update again.",
        },
    ),
    (
        "selfupdate.silent",
        Message {
            fr: "la version %s ne répond pas au protocole (%s) : l'agent %s a été rétabli",
            en: "version %s does not answer the protocol (%s): agent %s was restored",
        },
    ),
    (
        "selfupdate.silent.fix",
        Message {
            fr: "Restez sur cette version ; signalez l'incident pour que la version publiée soit corrigée.",
            en: "Stay on this version; report the incident so the published one gets fixed.",
        },
    ),
    (
        "selfupdate.token.missing.fix",
        Message {
            fr: "Réinstallez ce serveur depuis l'app pour lui rendre un token de serveur.",
            en: "Reinstall this server from the app to give it a server token back.",
        },
    ),
    (
        "selfupdate.root.required.fix",
        Message {
            fr: "Vérifiez que la commande tourne en root sur le serveur.", en: "Check that the command runs as root on the server."
        },
    ),
    ("selfupdate.replace.failed", Message { fr: "%s non remplacé : %s", en: "%s was not replaced: %s" }),
    (
        "selfupdate.replace.failed.fix",
        Message {
            fr: "Vérifiez l'espace disque du serveur, puis relancez la mise à jour.",
            en: "Check the server's disk space, then run the update again.",
        },
    ),
    (
        "selfupdate.rollback.failed",
        Message {
            fr: "%s ; le retour à la version précédente a échoué lui aussi : %s",
            en: "%s; going back to the previous version failed too: %s",
        },
    ),
    (
        "selfupdate.rollback.failed.fix",
        Message {
            fr: "Poussez le binaire de l'agent depuis l'app pour rétablir le serveur.",
            en: "Push the agent's binary from the app to bring the server back.",
        },
    ),
    (
        "selfupdate.busy",
        Message {
            fr: "une mise à jour de l'agent est déjà en cours sur ce serveur",
            en: "an agent upgrade is already running on this server",
        },
    ),
    ("selfupdate.busy.fix", Message { fr: "Attendez la fin de la mise à jour en cours.", en: "Wait for the running upgrade to finish." }),
    (
        "selfupdate.install.busy",
        Message {
            fr: "une installation, une sauvegarde ou une restauration est en cours : redémarrer l'agent l'interromprait",
            en: "an installation, a backup or a restore is running: restarting the agent would cut it short",
        },
    ),
    (
        "selfupdate.install.busy.fix",
        Message { fr: "Relancez la mise à jour une fois l'opération terminée.", en: "Run the upgrade again once it is over." },
    ),
    (
        "selfupdate.config.unrestored",
        Message {
            fr: "%s ; la configuration migrée par la nouvelle version n'a pas pu être remise : %s",
            en: "%s; the configuration the new version migrated could not be put back: %s",
        },
    ),
    (
        "selfupdate.config.unrestored.fix",
        Message {
            fr: "Sur le serveur, sudo pupitred migrate --status liste les sauvegardes ; sudo pupitred migrate --restore=<sauvegarde> remet la plus récente.",
            en: "On the server, sudo pupitred migrate --status lists the backups; sudo pupitred migrate --restore=<backup> puts the latest one back.",
        },
    ),
    (
        "selfupdate.config.batch.missing",
        Message { fr: "aucune sauvegarde prise depuis la révision %d", en: "no backup taken from revision %d" },
    ),
    ("selfupdate.binary.unreadable", Message { fr: "%s illisible : %s", en: "%s cannot be read: %s" }),
    ("selfupdate.params.unreadable", Message { fr: "paramètres illisibles : %s", en: "the parameters cannot be read: %s" }),
];
