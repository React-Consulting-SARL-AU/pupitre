use crate::Message;

pub(crate) static CATALOG: &[(&str, Message)] = &[
    (
        "harden.sshd.invalid",
        Message {
            fr: "configuration sshd invalide, fragment retiré, root reste ouvert : %s",
            en: "the sshd configuration is invalid, the fragment was removed, root stays open: %s",
        },
    ),
    (
        "harden.sshd.reload.failed",
        Message {
            fr: "rechargement de sshd en échec, fragment retiré et sshd rechargé sur la configuration précédente, root reste ouvert : %s",
            en: "reloading sshd failed, the fragment was removed and sshd reloaded on the previous configuration, root stays open: %s",
        },
    ),
    (
        "harden.sshd.reload.unrestored",
        Message {
            fr: "rechargement de sshd en échec, fragment retiré mais sshd n'a pas pu être rechargé non plus, root reste ouvert : %s · %s",
            en: "reloading sshd failed, the fragment was removed but sshd could not be reloaded either, root stays open: %s · %s",
        },
    ),
    (
        "harden.sshd.restored",
        Message { fr: "sshd rechargé sur la configuration précédente", en: "sshd reloaded on the previous configuration" },
    ),
    (
        "harden.sshd.unrestored",
        Message {
            fr: "sshd n'a pas pu être rechargé sur la configuration précédente : %s",
            en: "sshd could not be reloaded on the previous configuration: %s",
        },
    ),
    (
        "harden.ports.unreadable",
        Message {
            fr: "impossible de lire les ports où sshd écoute, pare-feu laissé tel quel : %s",
            en: "the ports sshd listens on cannot be read, the firewall is left as it is: %s",
        },
    ),
    (
        "warn.hardening.links.deferred",
        Message {
            fr: "/proc/sys est en lecture seule, le noyau garde ses valeurs pour fs.protected_hardlinks et fs.protected_symlinks : %s les fixe à 1 au prochain démarrage",
            en: "/proc/sys is read-only, the kernel keeps its values for fs.protected_hardlinks and fs.protected_symlinks: %s sets them to 1 at the next boot",
        },
    ),
    (
        "harden.user.missing",
        Message {
            fr: "l'utilisateur %s n'existe pas : installez core.system puis relancez harden",
            en: "the user %s does not exist: install core.system, then run harden again",
        },
    ),
    (
        "harden.keys.none",
        Message {
            fr: "aucune clé dans %s : ajoutez la clé publique du poste puis relancez harden",
            en: "no key in %s: add the laptop's public key, then run harden again",
        },
    ),
    (
        "harden.keys.malformed",
        Message {
            fr: "aucune clé bien formée dans %s (%d ligne(s) illisible(s)) : ajoutez la clé publique du poste puis relancez harden",
            en: "no well-formed key in %s (%d unreadable line(s)): add the laptop's public key, then run harden again",
        },
    ),
    ("command.params.unreadable", Message { fr: "paramètres illisibles : %s", en: "the parameters cannot be read: %s" }),
];
