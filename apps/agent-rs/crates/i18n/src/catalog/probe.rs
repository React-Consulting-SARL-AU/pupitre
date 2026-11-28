use crate::Message;

pub(crate) static CATALOG: &[(&str, Message)] = &[
    ("probe.label.unknown", Message { fr: "inconnue", en: "unknown" }),
    (
        "probe.bare",
        Message {
            fr: "Machine nue : %s %s %s, %d Mo de mémoire, %s Go libres.",
            en: "A bare machine: %s %s %s, %d MB of memory, %s GB free.",
        },
    ),
    (
        "probe.os.unsupported",
        Message {
            fr: "Distribution non prise en charge : %s. Pupitre demande Ubuntu 22.04 ou 24.04.",
            en: "Unsupported distribution: %s. Pupitre asks for Ubuntu 22.04 or 24.04.",
        },
    ),
    (
        "probe.os.unsupported.fix",
        Message {
            fr: "Réinstallez le serveur depuis une image Ubuntu 24.04 LTS, puis relancez l'inspection.",
            en: "Reinstall the server from an Ubuntu 24.04 LTS image, then run the inspection again.",
        },
    ),
    (
        "probe.arch.unsupported",
        Message {
            fr: "Architecture non prise en charge : %s. Pupitre ne fournit que des binaires amd64 et arm64.",
            en: "Unsupported architecture: %s. Pupitre ships amd64 and arm64 binaries only.",
        },
    ),
    (
        "probe.arch.unsupported.fix",
        Message { fr: "Choisissez un serveur amd64 (x86_64) ou arm64 (aarch64).", en: "Pick an amd64 (x86_64) or arm64 (aarch64) server." },
    ),
    (
        "probe.ram.low",
        Message {
            fr: "Mémoire insuffisante : %d Mo. Pupitre demande %d Mo au minimum.",
            en: "Not enough memory: %d MB. Pupitre asks for %d MB at least.",
        },
    ),
    (
        "probe.ram.low.fix",
        Message {
            fr: "Passez le serveur à une offre d'au moins 4 Go de mémoire.",
            en: "Move the server to a plan with at least 4 GB of memory.",
        },
    ),
    (
        "probe.sudo.missing",
        Message {
            fr: "sudo sans mot de passe indisponible pour l'utilisateur courant.",
            en: "Passwordless sudo is not available for the current user.",
        },
    ),
    (
        "probe.sudo.missing.fix",
        Message {
            fr: "Connectez-vous en root, ou donnez NOPASSWD à ce compte dans /etc/sudoers.d/.",
            en: "Sign in as root, or give this account NOPASSWD in /etc/sudoers.d/.",
        },
    ),
    (
        "probe.managed.upToDate",
        Message { fr: "Pupitre est déjà installé : agent %s, à jour.", en: "Pupitre is already installed: agent %s, up to date." },
    ),
    (
        "probe.managed.behind",
        Message {
            fr: "Pupitre est déjà installé : agent %s, la version courante est %s.",
            en: "Pupitre is already installed: agent %s, the current version is %s.",
        },
    ),
    (
        "probe.managed.behind.fix",
        Message {
            fr: "Mettez l'agent à jour depuis l'app avant d'installer des services.",
            en: "Update the agent from the app before installing any service.",
        },
    ),
    (
        "probe.docker.present",
        Message {
            fr: "Docker est installé : ses conteneurs, ses réseaux et ses règles de pare-feu resteraient en place.",
            en: "Docker is installed: its containers, its networks and its firewall rules would stay in place.",
        },
    ),
    (
        "probe.docker.present.fix",
        Message {
            fr: "Retirez Docker pour une machine dédiée, ou installez quand même : Pupitre n'y touchera pas.",
            en: "Remove Docker for a dedicated machine, or install anyway: Pupitre will not touch it.",
        },
    ),
    (
        "probe.panel.present",
        Message {
            fr: "Panneau d'hébergement détecté : %s. Il se dispute nginx, les utilisateurs et le pare-feu avec Pupitre.",
            en: "A hosting panel was found: %s. It fights Pupitre over nginx, the users and the firewall.",
        },
    ),
    (
        "probe.panel.present.fix",
        Message { fr: "Choisissez un serveur sans panneau d'hébergement.", en: "Pick a server without a hosting panel." },
    ),
    ("probe.port.taken", Message { fr: "Le port %d est déjà écouté.", en: "Port %d is already listened on." }),
    ("probe.port.taken.by", Message { fr: "Le port %d est déjà écouté par %s.", en: "Port %d is already listened on by %s." }),
    (
        "probe.ports.web.fix",
        Message {
            fr: "Libérez les ports 80 et 443, ou installez quand même : l'exposition par tunnel ne les utilise pas.",
            en: "Free ports 80 and 443, or install anyway: tunnel exposure does not use them.",
        },
    ),
    ("probe.users.present", Message { fr: "Des comptes non système existent déjà : %s.", en: "Non-system accounts already exist: %s." }),
    (
        "probe.users.present.fix",
        Message {
            fr: "Vérifiez que ces comptes cohabitent avec l'utilisateur dev créé par Pupitre.",
            en: "Check that these accounts live alongside the dev user Pupitre creates.",
        },
    ),
];
