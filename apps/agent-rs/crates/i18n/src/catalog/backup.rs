use crate::Message;

pub(crate) static CATALOG: &[(&str, Message)] = &[
    ("module.core.backup.name", Message { fr: "Sauvegardes", en: "Backups" }),
    (
        "module.core.backup.summary",
        Message {
            fr: "Configuration, secrets, bases, projets et sessions du compte dev, chiffrés sur le serveur pour une clé que vous seul ouvrez, dans votre bucket S3.",
            en: "Configuration, secrets, databases, projects and the dev account's sessions, encrypted on the server for a key only you open, in your own S3 bucket.",
        },
    ),
    ("module.core.backup.endpoint.label", Message { fr: "Endpoint S3", en: "S3 endpoint" }),
    ("module.core.backup.region.label", Message { fr: "Région", en: "Region" }),
    ("module.core.backup.bucket.label", Message { fr: "Bucket", en: "Bucket" }),
    ("module.core.backup.prefix.label", Message { fr: "Préfixe", en: "Prefix" }),
    ("module.core.backup.path_style.label", Message { fr: "Adressage path-style", en: "Path-style addressing" }),
    ("module.core.backup.access_key_id.label", Message { fr: "Clé d'accès", en: "Access key" }),
    ("module.core.backup.secret_access_key.label", Message { fr: "Clé secrète", en: "Secret key" }),
    ("module.core.backup.recipient.label", Message { fr: "Clé publique de chiffrement", en: "Encryption public key" }),
    ("module.core.backup.kdf_salt.label", Message { fr: "Sel de la passphrase", en: "Passphrase salt" }),
    ("module.core.backup.interval_hours.label", Message { fr: "Intervalle, en heures", en: "Interval, in hours" }),
    (
        "module.core.backup.interval_hours.help",
        Message { fr: "0 : aucune sauvegarde planifiée, seulement à la demande.", en: "0: no scheduled backup, only on demand." },
    ),
    ("module.core.backup.hour.label", Message { fr: "Heure de départ", en: "Starting hour" }),
    (
        "module.core.backup.hour.help",
        Message {
            fr: "Heure du serveur où part une sauvegarde d'un jour ou plus.",
            en: "The server's hour at which a backup of a day or more starts.",
        },
    ),
    ("module.core.backup.keep.label", Message { fr: "Sauvegardes planifiées gardées", en: "Scheduled backups kept" }),
    (
        "module.core.backup.keep.help",
        Message {
            fr: "Les plus anciennes au-delà sont effacées ; une sauvegarde manuelle ne l'est jamais.",
            en: "Older ones beyond it are deleted; a manual backup never is.",
        },
    ),
    ("module.core.backup.databases.label", Message { fr: "Bases de données", en: "Databases" }),
    ("module.core.backup.home.label", Message { fr: "Clés et sessions du compte dev", en: "Keys and sessions of the dev account" }),
    (
        "module.core.backup.home.help",
        Message {
            fr: "Clés SSH, identité git, sessions de gh et des agents de code : rien n'est à reconnecter après une restauration.",
            en: "SSH keys, git identity, the sessions of gh and of the coding agents: nothing to sign in to again after a restore.",
        },
    ),
    ("module.core.backup.projects.label", Message { fr: "Projets", en: "Projects" }),
    (
        "module.core.backup.projects_env_only.label",
        Message { fr: "Seulement leurs fichiers d'environnement", en: "Only their environment files" },
    ),
    (
        "module.core.backup.projects_env_only.help",
        Message {
            fr: "Le code revient alors par un clone : les modifications non commitées et les commits non pushés ne reviennent pas. Un projet sans dépôt est toujours sauvegardé en entier.",
            en: "The code then comes back through a clone: uncommitted changes and unpushed commits do not. A project without a repository is always backed up whole.",
        },
    ),
    ("module.core.backup.extra_paths.label", Message { fr: "Dossiers en plus", en: "Extra folders" }),
    ("module.core.backup.extra_paths.help", Message { fr: "Chemins relatifs à /home/dev.", en: "Paths relative to /home/dev." }),
    (
        "module.core.backup.exclude_projects.label",
        Message { fr: "Projets laissés hors des sauvegardes", en: "Projects left out of the backups" },
    ),
    (
        "module.core.backup.exclude_projects.help",
        Message {
            fr: "Tous les autres partent, ceux ajoutés plus tard compris.", en: "Every other one goes, those added later included."
        },
    ),
    (
        "module.core.backup.exclude_databases.label",
        Message { fr: "Bases laissées hors des sauvegardes", en: "Databases left out of the backups" },
    ),
    (
        "module.core.backup.exclude_databases.help",
        Message {
            fr: "moteur:nom, ou redis:* pour le snapshot Redis. Toutes les autres partent, celles créées plus tard comprises.",
            en: "engine:name, or redis:* for the Redis snapshot. Every other one goes, those created later included.",
        },
    ),
    (
        "backup.name.invalid",
        Message {
            fr: "le nom d'une sauvegarde tient en %d caractères au plus, sans espace au début ni à la fin ni caractère de contrôle",
            en: "a backup's name holds at most %d characters, with no space at either end and no control character",
        },
    ),
    (
        "backup.excluded.cloned",
        Message {
            fr: "le projet %s était hors de la sauvegarde : son code revient par un clone, pas son travail en cours",
            en: "the project %s was left out of the backup: its code comes back through a clone, not its work in progress",
        },
    ),
    (
        "backup.excluded.dropped",
        Message {
            fr: "le projet %s était hors de la sauvegarde et n'a pas de dépôt : il quitte le registre, rien ne peut le ramener",
            en: "the project %s was left out of the backup and has no repository: it leaves the registry, nothing can bring it back",
        },
    ),
    (
        "backup.excluded.database",
        Message {
            fr: "la base %s était hors de la sauvegarde : elle n'est pas créée",
            en: "the database %s was left out of the backup: it is not created",
        },
    ),
    ("backup.storage.problem", Message { fr: "%s — %s", en: "%s — %s" }),
    (
        "backup.storage.address",
        Message {
            fr: "l'endpoint %s n'est pas une adresse HTTPS, ou le bucket ou la région ne sont pas des noms S3",
            en: "the endpoint %s is not an HTTPS address, or the bucket or the region are not S3 names",
        },
    ),
    ("backup.storage.unreachable", Message { fr: "l'endpoint S3 ne répond pas : %s", en: "the S3 endpoint does not answer: %s" }),
    (
        "backup.storage.unreachable.fix",
        Message {
            fr: "Vérifiez l'adresse de l'endpoint dans Réglages › Connexions › Sauvegardes, et que le serveur sort en HTTPS.",
            en: "Check the endpoint address in Settings › Connections › Backups, and that the server can reach out over HTTPS.",
        },
    ),
    ("backup.storage.bucket", Message { fr: "le bucket n'existe pas sur cet endpoint", en: "the bucket does not exist on this endpoint" }),
    (
        "backup.storage.bucket.fix",
        Message {
            fr: "Créez le bucket chez votre fournisseur, ou corrigez son nom dans Réglages › Connexions › Sauvegardes.",
            en: "Create the bucket at your provider, or correct its name in Settings › Connections › Backups.",
        },
    ),
    ("backup.storage.denied", Message { fr: "le bucket refuse l'accès : %s", en: "the bucket refuses access: %s" }),
    (
        "backup.storage.denied.fix",
        Message {
            fr: "Donnez à la clé d'accès la lecture, l'écriture et la suppression d'objets sur ce bucket.",
            en: "Give the access key read, write and delete rights on the objects of this bucket.",
        },
    ),
    (
        "backup.storage.key",
        Message { fr: "le fournisseur ne connaît pas cette clé d'accès", en: "the provider does not know this access key" },
    ),
    (
        "backup.storage.key.fix",
        Message {
            fr: "Recopiez la clé d'accès depuis votre fournisseur dans Réglages › Connexions › Sauvegardes.",
            en: "Copy the access key from your provider into Settings › Connections › Backups again.",
        },
    ),
    (
        "backup.storage.secret",
        Message { fr: "la clé secrète ne correspond pas à la clé d'accès", en: "the secret key does not match the access key" },
    ),
    (
        "backup.storage.secret.fix",
        Message {
            fr: "Recopiez la clé secrète depuis votre fournisseur dans Réglages › Connexions › Sauvegardes.",
            en: "Copy the secret key from your provider into Settings › Connections › Backups again.",
        },
    ),
    (
        "backup.storage.skewed",
        Message {
            fr: "l'horloge du serveur est trop décalée pour que le bucket accepte ses requêtes",
            en: "the server's clock is too far off for the bucket to accept its requests",
        },
    ),
    (
        "backup.storage.skewed.fix",
        Message {
            fr: "Remettez l'horloge à l'heure : sudo timedatectl set-ntp true.",
            en: "Set the clock right: sudo timedatectl set-ntp true.",
        },
    ),
    ("backup.storage.region", Message { fr: "le bucket est dans une autre région (%s)", en: "the bucket lives in another region (%s)" }),
    (
        "backup.storage.region.fix",
        Message {
            fr: "Donnez la région du bucket, et l'endpoint de cette région, dans Réglages › Connexions › Sauvegardes.",
            en: "Give the bucket's region, and that region's endpoint, in Settings › Connections › Backups.",
        },
    ),
    ("backup.storage.other", Message { fr: "le bucket refuse : %s", en: "the bucket refuses: %s" }),
    (
        "backup.storage.other.fix",
        Message {
            fr: "Vérifiez le bucket et ses droits chez votre fournisseur, puis recommencez.",
            en: "Check the bucket and its rights at your provider, then try again.",
        },
    ),
    (
        "backup.unconfigured",
        Message { fr: "les sauvegardes ne sont pas configurées sur ce serveur", en: "backups are not configured on this server" },
    ),
    (
        "backup.unconfigured.fix",
        Message {
            fr: "Connectez un bucket dans Réglages › Connexions › Sauvegardes, puis installez core.backup sur ce serveur.",
            en: "Connect a bucket in Settings › Connections › Backups, then install core.backup on this server.",
        },
    ),
    (
        "backup.server_id.unknown",
        Message {
            fr: "la plateforme n'a pas encore nommé ce serveur : ses sauvegardes n'ont pas de dossier",
            en: "the platform has not named this server yet: its backups have no folder",
        },
    ),
    (
        "backup.server_id.unknown.fix",
        Message {
            fr: "Synchronisez le serveur avec la plateforme (platform.sync), puis recommencez.",
            en: "Sync the server with the platform (platform.sync), then try again.",
        },
    ),
    ("backup.part.failed", Message { fr: "%s : %s", en: "%s: %s" }),
    (
        "backup.database.skipped",
        Message {
            fr: "%s : la base %s n'est pas sauvegardée, son nom ne passe pas sans risque sur une ligne de commande",
            en: "%s: the database %s is not backed up, its name cannot travel safely on a command line",
        },
    ),
    (
        "backup.project.missing",
        Message {
            fr: "le projet %s n'est pas sauvegardé : son dossier %s est absent",
            en: "the project %s is not backed up: its folder %s is missing",
        },
    ),
    (
        "backup.project.unfollowed",
        Message {
            fr: "le projet %s n'est pas sauvegardé : son dossier %s est un lien qui ne mène pas à un dossier de /home/dev (%s)",
            en: "the project %s is not backed up: its folder %s is a link that does not lead to a folder of /home/dev (%s)",
        },
    ),
    ("backup.path.missing", Message { fr: "le dossier %s n'existe pas dans /home/dev", en: "the folder %s does not exist in /home/dev" }),
    (
        "backup.path.unfollowed",
        Message {
            fr: "le dossier %s n'est pas sauvegardé : c'est un lien qui ne mène pas à un dossier de /home/dev (%s)",
            en: "the folder %s is not backed up: it is a link that does not lead to a folder of /home/dev (%s)",
        },
    ),
    (
        "backup.path.refused",
        Message { fr: "le chemin %s sort de /home/dev ou n'en est pas un", en: "the path %s leaves /home/dev or is not one" },
    ),
    ("backup.location.invalid", Message { fr: "adresse de sauvegarde illisible : %s", en: "unreadable backup address: %s" }),
    (
        "backup.location.invalid.fix",
        Message {
            fr: "Reprenez l'adresse d'une sauvegarde que la plateforme liste.",
            en: "Take the address of a backup the platform lists.",
        },
    ),
    (
        "backup.missing",
        Message { fr: "aucune sauvegarde sous %s : le manifeste est absent", en: "no backup under %s: the manifest is missing" },
    ),
    (
        "backup.missing.fix",
        Message {
            fr: "La sauvegarde a été effacée du bucket ; choisissez-en une autre.",
            en: "The backup was deleted from the bucket; choose another one.",
        },
    ),
    ("backup.corrupt.manifest", Message { fr: "manifeste illisible : %s", en: "unreadable manifest: %s" }),
    (
        "backup.corrupt.digest",
        Message {
            fr: "%s ne correspond pas à l'empreinte enregistrée : il a changé depuis la sauvegarde",
            en: "%s does not match the recorded digest: it changed since the backup",
        },
    ),
    ("backup.corrupt.absent", Message { fr: "%s manque dans le bucket", en: "%s is missing from the bucket" }),
    ("backup.corrupt.part", Message { fr: "%s ne s'ouvre pas : %s", en: "%s does not open: %s" }),
    ("backup.corrupt.setup", Message { fr: "la sauvegarde ne porte pas de configuration", en: "the backup carries no configuration" }),
    (
        "backup.corrupt.fix",
        Message {
            fr: "Choisissez une autre sauvegarde : celle-ci n'est plus celle qui a été enregistrée.",
            en: "Choose another backup: this one is no longer the one that was recorded.",
        },
    ),
    (
        "backup.unsupported.format",
        Message { fr: "format de sauvegarde %d inconnu de cet agent", en: "backup format %d is unknown to this agent" },
    ),
    (
        "backup.unsupported.revision",
        Message {
            fr: "la configuration sauvegardée est à la révision %d, cet agent lit la révision %d",
            en: "the saved configuration is at revision %d, this agent reads revision %d",
        },
    ),
    (
        "backup.unsupported.fix",
        Message { fr: "Mettez l'agent à jour, puis recommencez la restauration.", en: "Update the agent, then restore again." },
    ),
    ("backup.key.missing", Message { fr: "la ligne de secrets ne porte pas de clé privée", en: "the secret line carries no private key" }),
    (
        "backup.key.missing.fix",
        Message {
            fr: "Tapez la passphrase des sauvegardes : l'app en dérive la clé.",
            en: "Type the backups' passphrase: the app derives the key from it.",
        },
    ),
    ("backup.key.wrong", Message { fr: "cette clé n'ouvre pas cette sauvegarde", en: "this key does not open this backup" }),
    (
        "backup.key.wrong.fix",
        Message {
            fr: "Tapez la passphrase en vigueur quand la sauvegarde a été faite.",
            en: "Type the passphrase that was in use when the backup was made.",
        },
    ),
    (
        "backup.secrets.fix",
        Message {
            fr: r#"Envoyez juste après la requête une ligne {"access_key_id":"…","secret_access_key":"…","private_key":"…"}."#,
            en: r#"Send right after the request a line {"access_key_id":"…","secret_access_key":"…","private_key":"…"}."#,
        },
    ),
    ("backup.part.unknown", Message { fr: "cette sauvegarde n'a pas de partie de données %s", en: "this backup has no data part %s" }),
    (
        "backup.part.unknown.fix",
        Message { fr: "Nommez les parties que backup.restore.setup a rendues.", en: "Name the parts backup.restore.setup answered." },
    ),
    (
        "backup.restore.installed",
        Message {
            fr: "ce serveur est déjà installé : une restauration remplacerait sa configuration",
            en: "this server is already installed: a restore would replace its configuration",
        },
    ),
    (
        "backup.restore.installed.fix",
        Message {
            fr: "Pour remettre ce serveur à la sauvegarde, passez par « Revenir à cette sauvegarde ».",
            en: "To put this server back to the backup, use “Revert to this backup”.",
        },
    ),
    ("backup.restore.stop", Message { fr: "les projets n'ont pas tous été arrêtés : %s", en: "not every project was stopped: %s" }),
    (
        "backup.restore.migration",
        Message {
            fr: "la configuration restaurée ne se migre pas : la migration %d refuse (%s)",
            en: "the restored configuration does not migrate: migration %d refuses (%s)",
        },
    ),
    (
        "backup.restore.migration.pending",
        Message {
            fr: "la configuration restaurée attend encore une migration",
            en: "the restored configuration still waits for a migration",
        },
    ),
    (
        "backup.restore.migration.fix",
        Message {
            fr: "La configuration d'avant a été remise ; écrivez au support avec les logs de /var/log/pupitre.log.",
            en: "The previous configuration was put back; write to support with the journal /var/log/pupitre.log.",
        },
    ),
    (
        "backup.restore.engine",
        Message {
            fr: "%s n'est pas installé : la base n'a nulle part où revenir",
            en: "%s is not installed: the database has nowhere to go",
        },
    ),
    ("backup.restore.engine.fix", Message { fr: "Installez %s, puis restaurez cette partie.", en: "Install %s, then restore this part." }),
    (
        "backup.restore.project",
        Message { fr: "le projet %s n'est pas dans le registre restauré", en: "the project %s is not in the restored registry" },
    ),
    (
        "backup.restore.project.fix",
        Message {
            fr: "Restaurez d'abord la configuration de cette sauvegarde (backup.restore.setup).",
            en: "Restore this backup's configuration first (backup.restore.setup).",
        },
    ),
    (
        "backup.redis.snapshot.timeout",
        Message { fr: "%s n'a pas fini son snapshot en dix minutes", en: "%s did not finish its snapshot within ten minutes" },
    ),
    (
        "backup.redis.snapshot.failed",
        Message {
            fr: "%s n'a pas pu écrire son snapshot : voyez journalctl -u redis-server",
            en: "%s could not write its snapshot: see journalctl -u redis-server",
        },
    ),
    (
        "backup.redis.rewrite.timeout",
        Message {
            fr: "%s n'a pas fini de réécrire son fichier append-only en dix minutes",
            en: "%s did not finish rewriting its append-only file within ten minutes",
        },
    ),
    ("backup.mongodb.refused", Message { fr: "mongosh n'a pas fini son script : %s", en: "mongosh did not finish its script: %s" }),
    (
        "backup.restore.room",
        Message {
            fr: "la base %s n'a pas été touchée : la restaurer demande environ %s Go libres sur %s, il en reste %s Go. Libérez de la place ou agrandissez le disque, puis restaurez cette partie à nouveau",
            en: "the database %s was left alone: restoring it needs about %s GB free on %s, and %s GB are left. Free some space or grow the disk, then restore this part again",
        },
    ),
    (
        "backup.postgres.aside",
        Message {
            fr: "la base %s n'a pas été touchée : %s, qu'une restauration interrompue a laissée de côté, tient peut-être ses données. Renommez-la en %s si elle les tient, sinon supprimez-la, puis restaurez cette partie à nouveau",
            en: "the database %s was left alone: %s, set aside by an interrupted restore, may hold its data. Rename it to %s if it does, drop it otherwise, then restore this part again",
        },
    ),
    ("devcli.backup.help", Message { fr: "une sauvegarde maintenant, ou où elles en sont", en: "a backup now, or where backups stand" }),
    ("devcli.backup.expected", Message { fr: "dev backup attend now ou status", en: "dev backup expects now or status" }),
    ("devcli.backup.copied", Message { fr: "inchangé", en: "unchanged" }),
    ("devcli.backup.manual", Message { fr: "à la demande seulement, %d gardée(s)", en: "on demand only, %d kept" }),
    ("devcli.backup.made", Message { fr: "sauvegarde %s : %d partie(s), %s Mo", en: "backup %s: %d part(s), %s MB" }),
    (
        "devcli.backup.undeclared",
        Message {
            fr: "la plateforme n'a pas répondu : le daemon la déclarera à son prochain tour",
            en: "the platform did not answer: the daemon will declare it at its next turn",
        },
    ),
    (
        "devcli.backup.unconfigured",
        Message { fr: "les sauvegardes ne sont pas configurées sur ce serveur", en: "backups are not configured on this server" },
    ),
    ("devcli.backup.schedule", Message { fr: "toutes les %d h, %d gardée(s)", en: "every %d h, %d kept" }),
    ("devcli.backup.next", Message { fr: "prochaine : %s", en: "next: %s" }),
    ("devcli.backup.running", Message { fr: "une sauvegarde est en cours", en: "a backup is running" }),
    ("devcli.backup.never", Message { fr: "aucune sauvegarde encore", en: "no backup yet" }),
    ("devcli.backup.last.ok", Message { fr: "dernière : %s · %s · %s Mo", en: "last: %s · %s · %s MB" }),
    ("devcli.backup.last.failed", Message { fr: "dernière : %s · échec : %s", en: "last: %s · failed: %s" }),
    (
        "cli.backup.usage",
        Message {
            fr: "usage : pupitred backup open --salt=<sel> FICHIER (la passphrase sur l'entrée standard), ou pupitred backup open --private-key FICHIER (la clé sur l'entrée standard)",
            en: "usage: pupitred backup open --salt=<salt> FILE (the passphrase on standard input), or pupitred backup open --private-key FILE (the key on standard input)",
        },
    ),
    ("cli.backup.failed", Message { fr: "%s ne s'ouvre pas : %s", en: "%s does not open: %s" }),
    (
        "cli.backup.wrong",
        Message {
            fr: "la passphrase ou la clé n'ouvre pas ce fichier, ou il a été modifié ou coupé",
            en: "the passphrase or the key does not open this file, or it was altered or cut",
        },
    ),
    (
        "cli.backup.decomposed",
        Message {
            fr: "la passphrase porte un diacritique combinant que cet outil ne sait pas composer : tapez-la avec des caractères précomposés, telle que l'app l'affiche, ou passez la clé avec --private-key",
            en: "the passphrase holds a combining mark this tool cannot compose: type it with precomposed characters, as the app shows it, or pass the key with --private-key",
        },
    ),
    (
        "cli.backup.foreign",
        Message { fr: "ce fichier n'est pas une partie de sauvegarde Pupitre", en: "this file is not a Pupitre backup part" },
    ),
    ("cli.backup.key", Message { fr: "une clé privée fait 32 octets, en base64", en: "a private key is 32 bytes, in base64" }),
];
