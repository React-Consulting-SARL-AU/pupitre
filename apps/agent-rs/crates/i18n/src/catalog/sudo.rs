use crate::Message;

pub(crate) static CATALOG: &[(&str, Message)] = &[
    (
        "protocol.privilege.required",
        Message {
            fr: "%s n'est pas ouvert à une session sans le mot de passe sudo de dev",
            en: "%s is not open to a session without the sudo password of dev",
        },
    ),
    (
        "protocol.privilege.required.fix",
        Message {
            fr: "L'app ouvre pour ce geste une session privilégiée avec le mot de passe sudo de dev qu'elle garde. Sur la machine : sudo pupitred serve --privileged, qui demande ce mot de passe.",
            en: "The app opens a privileged session for this gesture with the sudo password of dev it keeps. On the machine: sudo pupitred serve --privileged, which asks for that password.",
        },
    ),
    (
        "selfupdate.unsigned.refused",
        Message {
            fr: "cet agent n'a pas de clé de release : rien ne vérifie le binaire reçu, et sudo lance cette commande sans mot de passe",
            en: "this agent has no release key: nothing checks the binary it receives, and sudo runs this command without a password",
        },
    ),
    (
        "selfupdate.unsigned.refused.fix",
        Message {
            fr: "Un agent de développement se pose par sudo pupitred binary install --privileged, qui demande le mot de passe sudo de dev.",
            en: "A development agent is placed with sudo pupitred binary install --privileged, which asks for the sudo password of dev.",
        },
    ),
    ("cli.binary.header.invalid", Message { fr: "première ligne illisible : %s", en: "the first line cannot be read: %s" }),
    (
        "cli.binary.header.fix",
        Message {
            fr: r#"La première ligne de l'entrée standard porte ce que la signature couvre, {"version":"<v>","signature":"<base64>"}, et le binaire suit."#,
            en: r#"The first line of standard input carries what the signature covers, {"version":"<v>","signature":"<base64>"}, and the binary follows."#,
        },
    ),
    ("cli.binary.argument.unknown", Message { fr: "argument inconnu : %s", en: "unknown argument: %s" }),
    (
        "cli.binary.version.expected",
        Message {
            fr: "la version manque sur la première ligne : celle que la signature couvre",
            en: "the version is missing from the first line: the one the signature covers",
        },
    ),
    (
        "cli.binary.empty",
        Message {
            fr: "aucun binaire sur l'entrée standard : rien n'a été installé",
            en: "no binary on standard input: nothing was installed",
        },
    ),
    (
        "cli.binary.too_large",
        Message { fr: "le binaire dépasse %d Mio : rien n'a été installé", en: "the binary is over %d MiB: nothing was installed" },
    ),
    ("harden.sudo.hash.invalid", Message { fr: "empreinte du mot de passe refusée : %s", en: "the password hash is refused: %s" }),
    (
        "harden.sudo.hash.invalid.fix",
        Message {
            fr: "L'app envoie une empreinte crypt ($y$ ou $6$) sur la ligne de secrets, jamais le mot de passe : relancez la sécurisation depuis l'app.",
            en: "The app sends a crypt hash ($y$ or $6$) on the secrets line, never the password: run the securing again from the app.",
        },
    ),
    (
        "harden.sudo.ssh.passwords",
        Message {
            fr: "le serveur SSH accepte encore les mots de passe pour %s (%s) : un mot de passe ouvrirait SSH",
            en: "the SSH server still takes passwords for %s (%s): a password would open SSH",
        },
    ),
    (
        "harden.sudo.ssh.passwords.fix",
        Message {
            fr: "Relancez la sécurisation depuis l'app : elle ferme les mots de passe de SSH avant de poser celui de sudo.",
            en: "Run the securing again from the app: it closes SSH to passwords before it sets the one sudo asks for.",
        },
    ),
    ("harden.sudo.binary.missing", Message { fr: "%s est introuvable", en: "%s cannot be found" }),
    ("harden.sudo.binary.link", Message { fr: "%s est un lien", en: "%s is a link" }),
    ("harden.sudo.binary.owner", Message { fr: "%s appartient à %s", en: "%s belongs to %s" }),
    (
        "harden.sudo.binary.writable",
        Message { fr: "%s est modifiable par d'autres que root (%o)", en: "%s can be changed by others than root (%o)" },
    ),
    (
        "harden.sudo.binary.unsafe",
        Message {
            fr: "pupitred ne peut pas être la seule commande sans mot de passe : %s",
            en: "pupitred cannot be the one command without a password: %s",
        },
    ),
    (
        "harden.sudo.binary.unsafe.fix",
        Message {
            fr: "Remettez pupitred en place en root — propriétaire root, mode 755, dans un dossier que seul root modifie — puis relancez la sécurisation.",
            en: "Put pupitred back as root — owned by root, mode 755, in a folder only root changes — then run the securing again.",
        },
    ),
    ("harden.sudo.failed", Message { fr: "le mot de passe de sudo n'a pas été posé : %s", en: "the sudo password was not set: %s" }),
    (
        "harden.sudo.failed.fix",
        Message {
            fr: "Rien n'a changé pour sudo tant que la règle n'est pas écrite : relancez la sécurisation depuis l'app.",
            en: "Nothing changed for sudo until the rule is written: run the securing again from the app.",
        },
    ),
];
