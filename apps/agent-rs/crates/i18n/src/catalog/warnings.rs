use crate::Message;

pub(crate) static CATALOG: &[(&str, Message)] = &[
    (
        "warn.engine.state.unreadable",
        Message { fr: "état illisible, mise à jour ignorée : %s", en: "the state cannot be read, the update was skipped: %s" },
    ),
    (
        "cloudflared.tunnel.unknown",
        Message {
            fr: "Cloudflare ne connaît plus ce tunnel. Réappliquez ce service depuis l'app : elle en refera un et réécrira les identifiants du serveur.",
            en: "Cloudflare no longer knows this tunnel. Replay this service from the app: it makes a new one and rewrites the server's credentials.",
        },
    ),
    (
        "warn.cloudflare.tunnel.unready",
        Message {
            fr: "le tunnel n'est pas encore connecté à Cloudflare, il continue d'essayer : %s",
            en: "the tunnel is not connected to Cloudflare yet and keeps trying: %s",
        },
    ),
    (
        "warn.cloudflare.dns.refused",
        Message {
            fr: "%d enregistrement(s) DNS refusé(s) par Cloudflare : vérifiez les droits DNS du token sur la zone %s",
            en: "%d DNS record(s) refused by Cloudflare: check the token's DNS rights on zone %s",
        },
    ),
    (
        "warn.tailscale.ufw.refused",
        Message {
            fr: "règle ufw « allow in on %s » refusée : ouvrez-la à la main, sinon rien n'arrivera par le tailnet une fois le pare-feu levé",
            en: "ufw rule \"allow in on %s\" was refused: open it by hand, or nothing will arrive over the tailnet once the firewall is up",
        },
    ),
    (
        "warn.caddy.ufw.refused",
        Message {
            fr: "règle ufw %s refusée : ouvrez-la à la main, sinon les certificats ne seront pas émis",
            en: "ufw rule %s was refused: open it by hand, or no certificate will be issued",
        },
    ),
    ("warn.system.swap.failed", Message { fr: "swap non créé : %s", en: "the swap file was not created: %s" }),
    ("warn.system.unit.stop.failed", Message { fr: "unité %s non arrêtée : %s", en: "unit %s was not stopped: %s" }),
    (
        "warn.java.home.missing",
        Message {
            fr: "JAVA_HOME introuvable, à vérifier avant de compiler un projet JVM",
            en: "JAVA_HOME was not found, worth checking before building a JVM project",
        },
    ),
    (
        "warn.node.corepack.missing",
        Message {
            fr: "corepack indisponible, %s gardera sa version globale : %s",
            en: "corepack is unavailable, %s will keep its global version: %s",
        },
    ),
    (
        "warn.ruby.bundler.failed",
        Message {
            fr: "bundler non installé, la version livrée avec Ruby reste en place : %s",
            en: "bundler was not installed, the one shipped with Ruby stays in place: %s",
        },
    ),
    (
        "warn.browser.none",
        Message {
            fr: "aucun navigateur headless : les agents IA ne recevront pas Playwright MCP",
            en: "no headless browser: the AI agents will not be given Playwright MCP",
        },
    ),
    (
        "warn.browser.libraries.missing",
        Message {
            fr: "bibliothèques Playwright absentes de cette version d'Ubuntu : %s",
            en: "Playwright libraries missing from this Ubuntu version: %s",
        },
    ),
    (
        "warn.dumps.dir.unreadable",
        Message { fr: "dossier %s illisible, aucun dump importé : %s", en: "folder %s cannot be read, no dump was imported: %s" },
    ),
    (
        "warn.dumps.name.refused",
        Message {
            fr: "%s ignoré : le nom de base qu'il porte n'est pas utilisable",
            en: "%s was skipped: the database name it carries cannot be used",
        },
    ),
    (
        "warn.postgres.hba.missing",
        Message {
            fr: "%s est absent : le cluster n'a pas été créé par le paquet, les accès restent ceux de la machine",
            en: "%s is missing: the cluster was not created by the package, access stays as the machine has it",
        },
    ),
    (
        "warn.mysql.fallback",
        Message {
            fr: "%s installé à la place de %s : compatible avec la plupart des clients, mais ce n'est pas le même moteur",
            en: "%s was installed instead of %s: compatible with most clients, but it is not the same engine",
        },
    ),
    (
        "warn.vscode.extension.refused",
        Message { fr: "extension refusée par le Marketplace : %s", en: "the marketplace refused this extension: %s" },
    ),
    (
        "warn.vscode.tunnel.login",
        Message {
            fr: "le tunnel VS Code attend une authentification une fois : sudo -u dev %s tunnel user login",
            en: "the VS Code tunnel expects one sign-in: sudo -u dev %s tunnel user login",
        },
    ),
    (
        "warn.onepassword.vault.none",
        Message {
            fr: "op est installé mais le token n'ouvre aucun coffre : les .env.local retomberont sur le .env.example des dépôts",
            en: "op is installed but the token opens no vault: .env.local files will fall back on the repositories' .env.example",
        },
    ),
    (
        "warn.infisical.identity.refused",
        Message {
            fr: "le CLI Infisical est installé mais %s refuse l'identité machine : les .env.local retomberont sur le .env.example des dépôts",
            en: "the Infisical CLI is installed but %s refuses the machine identity: .env.local files will fall back on the repositories' .env.example",
        },
    ),
    (
        "warn.github.key.refused",
        Message {
            fr: "clé du serveur non enregistrée sur GitHub : il manque probablement le droit admin:public_key au token",
            en: "the server's key was not registered on GitHub: the token is probably missing the admin:public_key right",
        },
    ),
];
