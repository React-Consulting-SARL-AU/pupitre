use crate::Message;

pub(crate) static CATALOG: &[(&str, Message)] = &[
    ("exposure.none", Message { fr: "aucune exposition n'est installée sur ce serveur", en: "no exposure is installed on this server" }),
    (
        "exposure.none.fix",
        Message {
            fr: "Ajoutez une exposition depuis le catalogue de l'app : Cloudflare Tunnel, Caddy, ou l'accès par SSH seul.",
            en: "Add an exposure from the app's catalogue: Cloudflare Tunnel, Caddy, or SSH-only access.",
        },
    ),
    (
        "daemon.enroll.refused",
        Message { fr: "la plateforme refuse ce token de rattachement : %s", en: "the platform refuses this enrolment token: %s" },
    ),
    (
        "daemon.enroll.refused.fix",
        Message {
            fr: "Relancez l'installation depuis l'app pour obtenir un nouveau token.",
            en: "Run the installation again from the app to get a fresh token.",
        },
    ),
    ("daemon.enroll.failed", Message { fr: "rattachement impossible : %s", en: "enrolment failed: %s" }),
    (
        "daemon.enroll.failed.fix",
        Message {
            fr: "Vérifiez que le serveur joint la plateforme en HTTPS sortant, puis relancez l'installation.",
            en: "Check that the server reaches the platform over outbound HTTPS, then run the installation again.",
        },
    ),
    (
        "platform.down.fix",
        Message {
            fr: "L'adresse répond, mais pas la plateforme derrière : réessayez dans quelques minutes, et si ça dure, vérifiez que ce serveur connaît la bonne adresse de plateforme.",
            en: "The address answers, but not the platform behind it: try again in a few minutes, and if it lasts, check that this server knows the right platform address.",
        },
    ),
    (
        "platform.down",
        Message {
            fr: "la plateforme ne répond pas derrière son adresse (HTTP %d)",
            en: "the platform does not answer behind its address (HTTP %d)",
        },
    ),
    ("platform.answered", Message { fr: "la plateforme a répondu %d", en: "the platform answered %d" }),
    (
        "platform.unresolved",
        Message { fr: "%s n'a pas d'adresse connue du DNS de ce serveur", en: "%s has no address known to this server's DNS" },
    ),
    ("platform.timeout", Message { fr: "la plateforme n'a pas répondu à temps", en: "the platform did not answer in time" }),
    (
        "platform.connection.refused",
        Message { fr: "rien n'écoute à l'adresse de la plateforme", en: "nothing listens at the platform's address" },
    ),
    (
        "platform.certificate",
        Message { fr: "le certificat de la plateforme n'est pas reconnu : %v", en: "the platform's certificate is not recognised: %v" },
    ),
    (
        "platform.redirects",
        Message {
            fr: "la plateforme renvoie de redirection en redirection",
            en: "the platform redirects from one address to the next without end",
        },
    ),
    (
        "platform.token.none",
        Message { fr: "ce serveur n'a pas de token : il n'est pas rattaché", en: "this server has no token: it is not enrolled" },
    ),
    ("platform.answer.unreadable", Message { fr: "la réponse de la plateforme est illisible", en: "the platform's answer cannot be read" }),
    ("platform.answer.incomplete", Message { fr: "la réponse de la plateforme est incomplète", en: "the platform's answer is incomplete" }),
    ("platform.unreachable", Message { fr: "la plateforme est injoignable : %v", en: "the platform is unreachable: %v" }),
    (
        "daemon.token.missing.fix",
        Message {
            fr: "Réinstallez ce serveur depuis l'app pour lui rendre un token de serveur.",
            en: "Reinstall this server from the app to give it a server token back.",
        },
    ),
    (
        "daemon.token.refused",
        Message { fr: "la plateforme refuse le token de ce serveur : %s", en: "the platform refuses this server's token: %s" },
    ),
    (
        "daemon.token.refused.fix",
        Message { fr: "Ouvrez %s pour rétablir la licence de ce serveur.", en: "Open %s to restore this server's licence." },
    ),
    ("daemon.keys.failed", Message { fr: "clés non synchronisées : %s", en: "the keys were not synchronised: %s" }),
    (
        "daemon.keys.failed.fix",
        Message {
            fr: "Vérifiez que le serveur joint la plateforme en HTTPS sortant, puis relancez keys.sync.",
            en: "Check that the server reaches the platform over outbound HTTPS, then run keys.sync again.",
        },
    ),
    ("tmux.journal.none", Message { fr: "aucun log pour %s", en: "no journal for %s" }),
    (
        "tmux.journal.none.fix",
        Message {
            fr: "Démarrez-le avec project.up : les logs commencent au premier démarrage.",
            en: "Start it with project.up: the journal is born at the first start.",
        },
    ),
    ("tmux.window.none", Message { fr: "%s n'a pas de fenêtre ouverte", en: "%s has no open window" }),
    (
        "tmux.window.none.fix",
        Message {
            fr: "Démarrez-le avec project.up : sa fenêtre s'ouvre au démarrage.",
            en: "Start it with project.up: its window opens when it starts.",
        },
    ),
    (
        "registry.project.versioned",
        Message {
            fr: "%s vient du registre du dépôt, pas de ce serveur",
            en: "%s comes from the repository's registry, not from this server",
        },
    ),
    (
        "registry.project.versioned.fix",
        Message {
            fr: "Retirez sa ligne de projects.conf dans le dépôt, puis redéployez.",
            en: "Remove its line from projects.conf in the repository, then deploy again.",
        },
    ),
    ("registry.project.unknown", Message { fr: "projet inconnu : %s", en: "unknown project: %s" }),
    (
        "registry.project.unknown.fix",
        Message {
            fr: "Appelez project.list pour la liste des projets déclarés.",
            en: "Call project.list for the list of declared projects.",
        },
    ),
    (
        "devcli.project.unknown.fix",
        Message { fr: "Listez les projets avec pupitred dev status.", en: "List the projects with pupitred dev status." },
    ),
    ("devcli.project.bare", Message { fr: "le projet %s n'a aucun processus", en: "project %s has no process" }),
    (
        "devcli.project.bare.fix",
        Message {
            fr: "Il ne démarre rien : ajoutez-lui un processus dans l'app Pupitre s'il doit tourner.",
            en: "It starts nothing: add a process to it in the Pupitre app if it should run.",
        },
    ),
    ("devcli.status.bare", Message { fr: "sans processus", en: "no process" }),
    ("devcli.engine.expected", Message { fr: "moteur de base attendu", en: "a database engine is expected" }),
    (
        "devcli.engine.expected.fix",
        Message { fr: "Donnez le moteur : pupitred dev db %s postgres.", en: "Name the engine: pupitred dev db %s postgres." },
    ),
    ("db.engine.unknown", Message { fr: "moteur inconnu : %s", en: "unknown engine: %s" }),
    ("db.engine.unknown.fix", Message { fr: "Choisissez mysql, postgres ou mongodb.", en: "Pick mysql, postgres or mongodb." }),
    (
        "db.drop.system",
        Message {
            fr: "la base %s appartient au moteur lui-même : elle ne se supprime pas",
            en: "the database %s belongs to the engine itself and cannot be deleted",
        },
    ),
    ("db.drop.system.fix", Message { fr: "Choisissez une base que liste db.list.", en: "Pick a database that db.list names." }),
    ("db.drop.unknown", Message { fr: "aucune base %s sur ce moteur", en: "no database %s on this engine" }),
    (
        "db.drop.unknown.fix",
        Message {
            fr: "Actualisez la liste des bases : elle a peut-être déjà été supprimée.",
            en: "Refresh the list of databases: it may already be deleted.",
        },
    ),
    (
        "db.mongodb.drop.refused",
        Message { fr: "MongoDB n'a pas supprimé la base %s : %s", en: "MongoDB did not delete the database %s: %s" },
    ),
    (
        "db.mysql.drop.held",
        Message {
            fr: "la base %s n'a pas été supprimée : une transaction en cours l'utilise encore",
            en: "the database %s was not deleted: a running transaction still uses it",
        },
    ),
    (
        "db.mysql.drop.held.fix",
        Message {
            fr: "Arrêtez le projet qui s'en sert, ou redémarrez MySQL, puis supprimez-la à nouveau.",
            en: "Stop the project that uses it, or restart MySQL, then delete it again.",
        },
    ),
    (
        "db.import.into.alone",
        Message { fr: "charger dans %s demande le nom du fichier à importer", en: "loading into %s takes the name of the file to import" },
    ),
    ("db.query.engine.fix", Message { fr: "Choisissez postgres, mysql, mongodb ou redis.", en: "Pick postgres, mysql, mongodb or redis." }),
    ("db.redis.index.invalid", Message { fr: "base Redis inconnue : %s", en: "unknown Redis database: %s" }),
    (
        "db.redis.index.invalid.fix",
        Message {
            fr: "Une base Redis est un numéro de 0 à %d ; sans numéro, la 0.",
            en: "A Redis database is a number from 0 to %d; without one, 0.",
        },
    ),
    ("db.query.refused", Message { fr: "%s refuse les requêtes des agents IA", en: "%s refuses AI agents' queries" }),
    (
        "db.query.refused.fix",
        Message {
            fr: "Le propriétaire du serveur active « Accès des agents IA » dans les réglages de %s, dans l'app Pupitre.",
            en: "The server's owner turns on \"AI agents' access\" in the settings of %s, in the Pupitre app.",
        },
    ),
    (
        "onepassword.template.uninjectable",
        Message {
            fr: "%s : le dépôt versionne un %s mais 1Password n'est pas installé sur la machine",
            en: "%s: the repository versions a %s but 1Password is not installed on the machine",
        },
    ),
    (
        "onepassword.template.uninjectable.fix",
        Message {
            fr: "Installez tool.1password, ou versionnez un %s à côté pour un démarrage sans coffre.",
            en: "Install tool.1password, or version a %s next to it for a start without a vault.",
        },
    ),
    ("onepassword.inject.empty", Message { fr: "%s : op inject n'a rien produit", en: "%s: op inject produced nothing" }),
    (
        "onepassword.inject.empty.fix",
        Message {
            fr: "Vérifiez que le compte de service voit le coffre du projet : sudo -u %s op vault list.",
            en: "Check that the service account sees the project's vault: sudo -u %s op vault list.",
        },
    ),
    (
        "onepassword.inject.fallback",
        Message {
            fr: "%s : 1Password n'a pas répondu, %s copié depuis %s, valeurs à compléter",
            en: "%s: 1Password did not answer, %s copied from %s, values left to fill in",
        },
    ),
    (
        "infisical.config.unexportable",
        Message {
            fr: "%s : le dépôt versionne un %s mais Infisical n'est pas installé ou n'a pas d'identité machine sur la machine",
            en: "%s: the repository versions a %s but Infisical is not installed or holds no machine identity on the machine",
        },
    ),
    (
        "infisical.config.unexportable.fix",
        Message {
            fr: "Connectez Infisical dans les réglages de l'app et installez tool.infisical, ou versionnez un %s à côté pour un démarrage sans coffre.",
            en: "Connect Infisical in the app's settings and install tool.infisical, or version a %s next to it for a start without a vault.",
        },
    ),
    ("infisical.config.project", Message { fr: "%s : %s ne nomme aucun projet Infisical", en: "%s: %s names no Infisical project" }),
    (
        "infisical.config.project.fix",
        Message {
            fr: "Lancez infisical init à la racine du dépôt, ou renseignez l'identifiant du projet (project-id, ou workspaceId dans un .infisical.json).",
            en: "Run infisical init at the repository's root, or fill in the project's identifier (project-id, or workspaceId in an .infisical.json).",
        },
    ),
    (
        "infisical.export.failed",
        Message { fr: "%s : Infisical n'a pas rendu les secrets du projet", en: "%s: Infisical did not hand back the project's secrets" },
    ),
    (
        "infisical.export.failed.fix",
        Message {
            fr: "Vérifiez que l'identité machine est ajoutée au projet avec un rôle qui lit les secrets, et que l'environnement du fichier de projet existe.",
            en: "Check that the machine identity is added to the project with a role that reads secrets, and that the project file's environment exists.",
        },
    ),
    (
        "infisical.export.fallback",
        Message {
            fr: "%s : Infisical n'a pas répondu, %s copié depuis %s, valeurs à compléter",
            en: "%s: Infisical did not answer, %s copied from %s, values left to fill in",
        },
    ),
    (
        "infisical.login.empty",
        Message { fr: "infisical login n'a rendu aucun jeton d'accès", en: "infisical login handed back no access token" },
    ),
    (
        "selfupdate.target.none",
        Message {
            fr: "la plateforme n'annonce aucune version cible pour ce serveur",
            en: "the platform announces no target version for this server",
        },
    ),
    ("secrets.invalid", Message { fr: "flux secret invalide : %s", en: "the secret stream is invalid: %s" }),
    (
        "secrets.unreadable",
        Message { fr: "flux secret validé mais illisible : %s", en: "the secret stream passed validation but cannot be read: %s" },
    ),
    (
        "secrets.install.fix",
        Message {
            fr: "Écrivez les secrets groupés par identifiant de module, comme config : {\"<module id>\": {\"<clé>\": \"<valeur>\"}}.",
            en: "Write the secrets grouped by module identifier, like config: {\"<module id>\": {\"<key>\": \"<value>\"}}.",
        },
    ),
    (
        "daemon.enroll.token.fix",
        Message {
            fr: "Écrivez le token de rattachement sur la ligne suivante, sous la forme {\"enrollment_token\": \"<token>\"}.",
            en: "Write the enrolment token on the next line, as {\"enrollment_token\": \"<token>\"}.",
        },
    ),
    (
        "devcli.usage",
        Message { fr: "usage : pupitred dev <commande> [arguments] [--json]", en: "usage: pupitred dev <command> [arguments] [--json]" },
    ),
    (
        "devcli.usage.json",
        Message {
            fr: "--json rend la réponse du protocole telle quelle. doctor sort en 1 si un point est à corriger.",
            en: "--json hands back the protocol's answer as it stands. doctor exits 1 when a point needs fixing.",
        },
    ),
    ("devcli.command.unknown", Message { fr: "commande inconnue : %s", en: "unknown command: %s" }),
    ("devcli.lines.expected", Message { fr: "-n attend un nombre de lignes", en: "-n expects a number of lines" }),
    ("devcli.project.expected", Message { fr: "%s attend un projet", en: "%s expects a project" }),
    ("devcli.db.expected", Message { fr: "db attend url, shell, dump ou import", en: "db expects url, shell, dump or import" }),
    ("devcli.db.unknown", Message { fr: "db %s : choisissez url, shell, dump ou import", en: "db %s: pick url, shell, dump or import" }),
    (
        "devcli.elevate.required",
        Message {
            fr: "cette commande lit le rattachement et la licence du serveur, deux fichiers que seul root ouvre",
            en: "this command reads the server's enrolment and licence, two files only root opens",
        },
    ),
    (
        "devcli.elevate.password.fix",
        Message {
            fr: "sudo n'a pas lancé pupitred serve sans mot de passe : relancez la sécurisation depuis l'app, qui pose la règle, ou tapez la commande en root.",
            en: "sudo did not run pupitred serve without a password: run the securing again from the app, which sets the rule, or type the command as root.",
        },
    ),
    (
        "devcli.elevate.privileged",
        Message { fr: "cette commande demande le mot de passe sudo de dev", en: "this command needs the sudo password of dev" },
    ),
    (
        "devcli.elevate.privileged.fix",
        Message {
            fr: "Tapez-la dans un terminal où sudo peut demander le mot de passe sudo de dev ; l'app le montre dans Réglages › Serveurs.",
            en: "Type it in a terminal where sudo can ask for the sudo password of dev; the app shows it in Settings › Servers.",
        },
    ),
    (
        "devcli.elevate.lost",
        Message { fr: "la session de pupitred serve s'est interrompue : %s", en: "the pupitred serve session broke off: %s" },
    ),
    (
        "devcli.elevate.root.fix",
        Message { fr: "Cette machine n'a pas sudo : ouvrez une session root.", en: "This machine has no sudo: open a root session." },
    ),
    (
        "devcli.elevate.binary",
        Message { fr: "le binaire de l'agent est introuvable : %s", en: "the agent's own binary cannot be found: %s" },
    ),
    ("devcli.up.help", Message { fr: "démarre un projet", en: "starts a project" }),
    ("devcli.down.help", Message { fr: "arrête un projet", en: "stops a project" }),
    ("devcli.restart.help", Message { fr: "redémarre un projet", en: "restarts a project" }),
    ("devcli.status.help", Message { fr: "ce qui tourne, les ports, les services", en: "what runs, the ports, the services" }),
    ("devcli.logs.help", Message { fr: "les dernières lignes des logs d'un projet", en: "the last lines of a project's journal" }),
    ("devcli.sync.help", Message { fr: "git pull puis dépendances", en: "git pull then dependencies" }),
    (
        "devcli.attach.help",
        Message { fr: "la commande tmux qui ouvre la fenêtre d'un projet", en: "the tmux command that opens a project's window" },
    ),
    (
        "devcli.branch.help",
        Message { fr: "la branche de chaque dépôt, ou change de branche", en: "each repository's branch, or switches branch" },
    ),
    ("devcli.db.help", Message { fr: "la base locale", en: "the local database" }),
    ("devcli.doctor.help", Message { fr: "diagnostic court", en: "a short diagnosis" }),
    ("devcli.sync.pulled", Message { fr: "pull", en: "pull" }),
    ("devcli.sync.uptodate", Message { fr: "déjà à jour", en: "already up to date" }),
    ("devcli.sync.installed", Message { fr: "dépendances", en: "dependencies" }),
    ("devcli.sync.unchanged", Message { fr: "dépendances inchangées", en: "dependencies unchanged" }),
    ("devcli.branch.norepo", Message { fr: "%s n'est pas dans un dépôt git", en: "%s is not in a git repository" }),
    ("devcli.branch.dirty", Message { fr: "modifications non commitées", en: "uncommitted changes" }),
    ("daemon.version.none", Message { fr: "aucune", en: "none" }),
];
