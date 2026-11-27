use crate::Message;

pub(crate) static CATALOG: &[(&str, Message)] = &[
    ("uninstall.usage", Message { fr: "usage : sudo pupitred uninstall [--yes]", en: "usage: sudo pupitred uninstall [--yes]" }),
    (
        "uninstall.root",
        Message {
            fr: "uninstall retire des services et des fichiers qui appartiennent à root : lancez-le en root, `sudo pupitred uninstall`",
            en: "uninstall removes services and files that belong to root: run it as root, `sudo pupitred uninstall`",
        },
    ),
    (
        "uninstall.terminal",
        Message {
            fr: "uninstall demande une confirmation sur un terminal, et l'entrée standard n'en est pas un : ajoutez --yes, `sudo pupitred uninstall --yes`",
            en: "uninstall asks for confirmation on a terminal, and standard input is not one: add --yes, `sudo pupitred uninstall --yes`",
        },
    ),
    ("uninstall.removes", Message { fr: "Retiré de ce serveur :", en: "Removed from this server:" }),
    ("uninstall.keeps", Message { fr: "Gardé :", en: "Kept:" }),
    (
        "uninstall.confirm",
        Message { fr: "Retirer l'agent Pupitre de ce serveur ? [o/N] ", en: "Remove the Pupitre agent from this server? [y/N] " },
    ),
    ("uninstall.declined", Message { fr: "Rien n'a été retiré.", en: "Nothing was removed." }),
    (
        "uninstall.nothing",
        Message {
            fr: "Il ne reste rien de l'agent Pupitre à retirer sur ce serveur.",
            en: "Nothing of the Pupitre agent is left to remove on this server.",
        },
    ),
    (
        "uninstall.unit.stopped",
        Message {
            fr: "le service %s : arrêté, désactivé, son unité supprimée", en: "the %s service: stopped, disabled, its unit deleted"
        },
    ),
    (
        "uninstall.unit.resume",
        Message {
            fr: "le service %s : désactivé et son unité supprimée, sans l'arrêter — les projets qu'il a lancés tournent jusqu'au prochain redémarrage, après quoi plus rien ne les lance",
            en: "the %s service: disabled and its unit deleted, without stopping it — the projects it started run until the next reboot, after which nothing starts them",
        },
    ),
    ("uninstall.command", Message { fr: "la commande %s, qui est l'agent", en: "the %s command, which is the agent" }),
    ("uninstall.binary", Message { fr: "l'agent, %s", en: "the agent, %s" }),
    (
        "uninstall.binary.kept",
        Message {
            fr: "%s est gardé pour relancer la commande une fois les échecs ci-dessus réglés",
            en: "%s is kept so the command can run again once the failures above are fixed",
        },
    ),
    (
        "uninstall.sudo",
        Message {
            fr: "les deux lignes sans mot de passe de pupitred dans %s : dev garde sudo sur son mot de passe",
            en: "the two passwordless pupitred lines of %s: dev keeps sudo on its password",
        },
    ),
    ("uninstall.config", Message { fr: "%s, sauf %s", en: "%s, except %s" }),
    ("uninstall.state", Message { fr: "%s, l'état de l'agent", en: "%s, the agent's state" }),
    ("uninstall.logs", Message { fr: "%s et ses copies tournées", en: "%s and its rotated copies" }),
    ("uninstall.rotation", Message { fr: "%s, la rotation de ce journal", en: "%s, the rotation of that journal" }),
    (
        "uninstall.keep.services",
        Message {
            fr: "chaque paquet et service installé, les bases de données et leurs données",
            en: "every installed package and service, the databases and their data",
        },
    ),
    (
        "uninstall.keep.dev",
        Message {
            fr: "l'utilisateur dev et /home/dev : vos projets, leurs sessions tmux, la configuration du shell",
            en: "the dev user and /home/dev: your projects, their tmux sessions, the shell configuration",
        },
    ),
    (
        "uninstall.keep.exposure",
        Message {
            fr: "les configurations de Caddy et de cloudflared, et le bloc des projets dans /etc/hosts",
            en: "the Caddy and cloudflared configurations, and the projects' block in /etc/hosts",
        },
    ),
    (
        "uninstall.keep.hardening",
        Message {
            fr: "la sécurisation : ufw, fail2ban, /etc/ssh/sshd_config.d, /etc/sysctl.d",
            en: "the hardening: ufw, fail2ban, /etc/ssh/sshd_config.d, /etc/sysctl.d",
        },
    ),
    (
        "uninstall.keep.keys",
        Message {
            fr: "chaque clé de l'authorized_keys de dev, le bloc des appareils Pupitre compris",
            en: "every key in dev's authorized_keys, the Pupitre devices' block included",
        },
    ),
    (
        "uninstall.keep.env",
        Message {
            fr: "%s, lisible par root seul : les mots de passe et jetons de vos services",
            en: "%s, readable by root only: the passwords and tokens of your services",
        },
    ),
    (
        "uninstall.keep.sudo.password",
        Message {
            fr: "la règle sudo de %s : dev garde sudo sur son mot de passe",
            en: "the sudo rule of %s: dev keeps sudo on its password",
        },
    ),
    (
        "uninstall.keep.sudo.open",
        Message {
            fr: "la règle sudo de %s telle quelle : dev garde sudo sans mot de passe, comme avant que la sécurisation en demande un",
            en: "the sudo rule of %s as it is: dev keeps sudo without a password, as before the hardening asked for one",
        },
    ),
    (
        "uninstall.keep.sudo.other",
        Message {
            fr: "la règle sudo de %s telle quelle, que Pupitre n'a pas écrite",
            en: "the sudo rule of %s as it is, which Pupitre did not write",
        },
    ),
    ("uninstall.fix", Message { fr: "à la main : %s", en: "by hand: %s" }),
    ("uninstall.done", Message { fr: "L'agent Pupitre est retiré de ce serveur.", en: "The Pupitre agent is removed from this server." }),
    (
        "uninstall.failed",
        Message {
            fr: "%d étape(s) en échec. Faites ce que chacune indique, puis relancez `sudo pupitred uninstall`.",
            en: "%d step(s) failed. Do what each one says, then run `sudo pupitred uninstall` again.",
        },
    ),
    (
        "uninstall.seat",
        Message {
            fr: "Le serveur occupe encore un siège : supprimez-le dans l'app (Réglages › Serveurs) ou dans la console (Serveurs › Supprimer le serveur) pour le libérer.",
            en: "The server still holds a seat: delete it in the app (Settings › Servers) or in the console (Servers › Delete the server) to free it.",
        },
    ),
];
