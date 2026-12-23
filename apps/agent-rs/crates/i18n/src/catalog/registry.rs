use crate::Message;

pub(crate) static CATALOG: &[(&str, Message)] = &[
    ("registry.name.invalid", Message { fr: "nom de projet invalide : %s", en: "invalid project name: %s" }),
    (
        "registry.name.invalid.fix",
        Message {
            fr: "Minuscules, chiffres, point, tiret et tiret bas, en commençant par une lettre ou un chiffre.",
            en: "Lower case, digits, dot, dash and underscore, starting with a letter or a digit.",
        },
    ),
    ("registry.dir.invalid", Message { fr: "dossier invalide : %s", en: "invalid folder: %s" }),
    (
        "registry.dir.invalid.fix",
        Message { fr: "Donnez un chemin relatif à %s, sans « .. ».", en: r#"Give a path relative to %s, without ".."."# },
    ),
    ("registry.dir.unfit", Message { fr: "un projet ne peut pas aller dans « %s »", en: "a project cannot move to \"%s\"" }),
    (
        "registry.dir.unfit.fix",
        Message {
            fr: "Donnez un chemin sous le dossier des projets, par exemple « acme/site » : lettres, chiffres, point, tiret et tiret bas, sans espace.",
            en: "Give a path under the projects folder, for example \"acme/site\": letters, digits, dot, dash and underscore, without a space.",
        },
    ),
    ("registry.dir.root", Message { fr: "%s occupe tout le dossier des projets", en: "%s takes up the whole projects folder" }),
    (
        "registry.dir.root.fix",
        Message {
            fr: "Donnez-lui un dossier à lui avant de le déplacer : supprimez-le de Pupitre, puis ajoutez-le de nouveau.",
            en: "Give it a folder of its own before moving it: remove it from Pupitre, then add it again.",
        },
    ),
    ("registry.dir.inside", Message { fr: "%s est à l'intérieur du projet %s lui-même", en: "%s is inside project %s itself" }),
    ("registry.dir.inside.fix", Message { fr: "Choisissez un dossier en dehors du projet.", en: "Choose a folder outside the project." }),
    ("registry.dir.entangled", Message { fr: "les projets %s et %s partagent un même dossier", en: "projects %s and %s share one folder" }),
    (
        "registry.dir.entangled.fix",
        Message {
            fr: "Le déplacer emporterait les fichiers de %s : ces deux projets restent où ils sont.",
            en: "Moving it would carry the files of %s away: these two projects stay where they are.",
        },
    ),
    (
        "registry.dir.overlaps",
        Message { fr: "le dossier %s empiète sur celui du projet %s", en: "folder %s overlaps the one of project %s" },
    ),
    (
        "registry.dir.overlaps.fix",
        Message {
            fr: "Choisissez un dossier qui n'est pas celui d'un projet, ni à l'intérieur.",
            en: "Choose a folder that is neither a project's nor inside one.",
        },
    ),
    ("registry.port.invalid", Message { fr: "port invalide : %d", en: "invalid port: %d" }),
    (
        "registry.port.invalid.fix",
        Message { fr: "Choisissez un port entre 1024 et %d, par exemple %d.", en: "Choose a port between 1024 and %d, for example %d." },
    ),
    ("registry.span.invalid", Message { fr: "%s réserve %d ports", en: "%s reserves %d ports" }),
    ("registry.span.invalid.fix", Message { fr: "Réservez de 1 à %d ports.", en: "Reserve from 1 to %d ports." }),
    ("registry.pkgmgr.unknown", Message { fr: "gestionnaire de paquets inconnu : %s", en: "unknown package manager: %s" }),
    ("registry.pkgmgr.unknown.fix", Message { fr: "Choisissez %s.", en: "Choose %s." }),
    ("registry.cmd.empty", Message { fr: "commande de démarrage vide", en: "the start command is empty" }),
    (
        "registry.cmd.empty.fix",
        Message {
            fr: "Donnez la commande qui lance le projet, par exemple « bun run dev --port 3000 ».",
            en: r#"Give the command that starts the project, for example "bun run dev --port 3000"."#,
        },
    ),
    ("registry.sub.invalid", Message { fr: "sous-domaine invalide : %s", en: "invalid subdomain: %s" }),
    (
        "registry.sub.invalid.fix",
        Message {
            fr: "Minuscules, chiffres et tirets, en commençant et en finissant par une lettre ou un chiffre. Plusieurs niveaux séparés par des points sont acceptés, mais le certificat wildcard ne couvre que le premier.",
            en: "Lower case, digits and dashes, starting and ending on a letter or a digit. Several levels separated by dots are accepted, but the wildcard certificate only covers the first.",
        },
    ),
    ("registry.branch.invalid", Message { fr: "branche invalide : %s", en: "invalid branch: %s" }),
    ("registry.host.invalid", Message { fr: "hôte invalide : %s", en: "invalid host: %s" }),
    (
        "registry.host.invalid.fix",
        Message {
            fr: "Laissez 127.0.0.1, ou donnez le nom en .localhost que le script de démarrage fige, par exemple « react-box.localhost ».",
            en: r#"Leave 127.0.0.1, or give the .localhost name the start script freezes, for example "react-box.localhost"."#,
        },
    ),
    (
        "registry.branch.invalid.fix",
        Message {
            fr: "Donnez un nom de branche tel que git l'écrit, par exemple « main » ou « release/2.0 ».",
            en: r#"Give a branch name as git writes it, for example "main" or "release/2.0"."#,
        },
    ),
    ("registry.affix.invalid", Message { fr: "préfixe ou suffixe invalide : %s", en: "invalid prefix or suffix: %s" }),
    (
        "registry.affix.invalid.fix",
        Message {
            fr: "Un mot court, par exemple « dev » : minuscules, chiffres et tirets, sans point, %d caractères au plus.",
            en: "A short word, for example \"dev\": lower case, digits and dashes, without a dot, %d characters at most.",
        },
    ),
    (
        "registry.affix.long",
        Message {
            fr: "avec le préfixe et le suffixe, le nom %s compte %d caractères",
            en: "with the prefix and the suffix, the name %s is %d characters long",
        },
    ),
    (
        "registry.affix.long.fix",
        Message {
            fr: "Un nom sur le web s'arrête à %d caractères entre deux points : raccourcissez le sous-domaine, ou le préfixe et le suffixe.",
            en: "A name on the web stops at %d characters between two dots: shorten the subdomain, or the prefix and the suffix.",
        },
    ),
    (
        "registry.affix.twice",
        Message {
            fr: "avec le préfixe et le suffixe, deux routes du projet répondraient à %s",
            en: "with the prefix and the suffix, two routes of the project would answer to %s",
        },
    ),
    (
        "registry.affix.twice.fix",
        Message { fr: "Donnez un autre sous-domaine à l'une des deux.", en: "Give one of the two another subdomain." },
    ),
    ("registry.project.declared", Message { fr: "%s est déjà déclaré", en: "%s is already declared" }),
    (
        "registry.project.declared.fix",
        Message {
            fr: "Retirez-le avec project.remove, ou choisissez un autre nom.",
            en: "Remove it with project.remove, or choose another name.",
        },
    ),
    ("registry.hostname.taken", Message { fr: "l'adresse %s est déjà prise par %s", en: "the address %s is already taken by %s" }),
    (
        "registry.hostname.taken.fix",
        Message { fr: "Choisissez un autre sous-domaine pour cette route.", en: "Choose another subdomain for this route." },
    ),
    ("registry.hostname.invalid", Message { fr: "nom d'hôte invalide : %s", en: "invalid hostname: %s" }),
    (
        "registry.hostname.invalid.fix",
        Message {
            fr: "Un nom complet, minuscules, chiffres et tirets, au moins deux niveaux séparés par des points : api.shop.example.org.",
            en: "A whole name, lower case, digits and dashes, at least two levels separated by dots: api.shop.example.org.",
        },
    ),
    (
        "registry.hostname.foreign",
        Message { fr: "%s n'est pas sous le domaine de ce serveur (%s)", en: "%s is not under this server's domain (%s)" },
    ),
    (
        "registry.hostname.foreign.fix",
        Message {
            fr: "Donnez un nom sous %s : le tunnel et le DNS de ce serveur ne portent rien d'autre.",
            en: "Give a name under %s: the tunnel and the DNS of this server carry nothing else.",
        },
    ),
    (
        "registry.route.noDomain",
        Message { fr: "aucun domaine sur ce serveur pour publier %s", en: "no domain on this server to publish %s under" },
    ),
    (
        "registry.route.noDomain.fix",
        Message {
            fr: "Installez un module d'exposition (Cloudflare ou Caddy) avec son domaine, ou laissez ce port sans sous-domaine.",
            en: "Install an exposure module (Cloudflare or Caddy) with its domain, or leave this port without a subdomain.",
        },
    ),
    (
        "registry.route.both",
        Message {
            fr: "la route %s nomme un sous-domaine et un nom d'hôte à la fois",
            en: "route %s names a subdomain and a hostname at once",
        },
    ),
    (
        "registry.route.both.fix",
        Message {
            fr: "Donnez l'un ou l'autre : le sous-domaine, que l'agent complète, ou le nom d'hôte entier.",
            en: "Give one or the other: the subdomain, which the agent completes, or the whole hostname.",
        },
    ),
    ("registry.route.label.invalid", Message { fr: "libellé de route invalide : %s", en: "invalid route label: %s" }),
    (
        "registry.route.label.invalid.fix",
        Message {
            fr: "Un mot court en minuscules, chiffres et tirets, comme « web » ou « api ».",
            en: r#"A short word in lower case, digits and dashes, like "web" or "api"."#,
        },
    ),
    ("registry.route.label.duplicate", Message { fr: "deux routes portent le libellé %s", en: "two routes carry the label %s" }),
    (
        "registry.route.label.duplicate.fix",
        Message { fr: "Donnez un libellé différent à chaque port du projet.", en: "Give each port of the project its own label." },
    ),
    ("registry.port.taken", Message { fr: "le port %d est déjà pris par %s", en: "port %d is already taken by %s" }),
    ("registry.port.taken.fix", Message { fr: "Donnez un autre port à %s, par exemple %d.", en: "Give %s another port, for example %d." }),
    ("registry.dir.declared", Message { fr: "le dossier %s est déjà celui du projet %s", en: "folder %s already belongs to project %s" }),
    (
        "registry.dir.declared.fix",
        Message {
            fr: "Ajoutez un processus à ce projet plutôt qu'un second projet sur le même dossier.",
            en: "Add a process to that project rather than a second project on the same folder.",
        },
    ),
    ("registry.process.id.invalid", Message { fr: "identifiant de processus invalide : %s", en: "invalid process id: %s" }),
    (
        "registry.process.id.invalid.fix",
        Message {
            fr: "Une étiquette DNS : minuscules, chiffres et tirets, en commençant et en finissant par une lettre ou un chiffre, 63 caractères au plus.",
            en: "One DNS label: lower case, digits and dashes, starting and ending on a letter or a digit, 63 characters at most.",
        },
    ),
    ("registry.process.duplicate", Message { fr: "deux processus portent l'identifiant %s", en: "two processes carry the id %s" }),
    (
        "registry.process.duplicate.fix",
        Message {
            fr: "Donnez un identifiant différent à chaque processus du projet.",
            en: "Give each process of the project a different id.",
        },
    ),
    ("registry.process.dir.invalid", Message { fr: "dossier invalide pour le processus %s : %s", en: "invalid folder for process %s: %s" }),
    (
        "registry.process.dir.invalid.fix",
        Message {
            fr: "Donnez un chemin relatif au dossier du projet, sans « .. », ou « . » pour sa racine.",
            en: r#"Give a path relative to the project's folder, without "..", or "." for its root."#,
        },
    ),
    (
        "registry.port.shared",
        Message { fr: "le port %d est tenu par le processus %s et par %s", en: "port %d is held by process %s and by %s" },
    ),
    (
        "registry.port.shared.fix",
        Message {
            fr: "Donnez un port différent à chaque processus du projet.", en: "Give each process of the project a different port."
        },
    ),
    (
        "registry.local.unreadable",
        Message { fr: "le registre des projets %s ne se lit pas : %s", en: "the project registry %s cannot be read: %s" },
    ),
    (
        "registry.local.unreadable.fix",
        Message {
            fr: "Corrigez ou restaurez %s : rien n'y sera écrit tant qu'il ne se lit pas.",
            en: "Repair or restore %s: nothing is written to it until it reads again.",
        },
    ),
    (
        "registry.local.unreadable.backups.fix",
        Message {
            fr: "Corrigez ou restaurez %s, dont les sauvegardes de configuration sous %s gardent la dernière copie lisible (sudo pupitred migrate --status les nomme) : rien n'y sera écrit tant qu'il ne se lit pas.",
            en: "Repair or restore %s, whose last readable copy sits in the configuration backups under %s (sudo pupitred migrate --status names them): nothing is written to it until it reads again.",
        },
    ),
];
