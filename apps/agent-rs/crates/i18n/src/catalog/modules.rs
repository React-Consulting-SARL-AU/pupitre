use crate::Message;

pub(crate) static CATALOG: &[(&str, Message)] = &[
    (
        "module.ai.browser.summary",
        Message {
            fr: "Chrome headless et les bibliothèques dont il a besoin : l'agent IA le pilote lui-même à travers Playwright MCP, pour ouvrir une page, s'y connecter, cliquer et la capturer.",
            en: "Headless Chrome and the libraries it needs: the AI agent drives it itself through Playwright MCP, to open a page, sign in, click and capture it.",
        },
    ),
    (
        "module.ai.mcp.unregistered",
        Message {
            fr: "le serveur MCP pupitre n'apparaît pas dans ~/%s après son ajout",
            en: "the pupitre MCP server does not show in ~/%s after it was added",
        },
    ),
    (
        "module.ai.plugin.uninstalled",
        Message {
            fr: "Claude Code n'a pas enregistré le plugin %s en version %s après son installation",
            en: "Claude Code did not record the %s plugin at version %s after it was installed",
        },
    ),
    (
        "module.ai.settings.unreadable",
        Message {
            fr: "%s n'est pas du JSON lisible, il est laissé tel quel : %s", en: "%s is not readable JSON and is left as it is: %s"
        },
    ),
    ("module.ai.browser.name", Message { fr: "Navigateur headless", en: "Headless browser" }),
    (
        "module.ai.claude.summary",
        Message {
            fr: "Claude Code installé pour dev, avec le contexte de la machine et les skills Pupitre. La connexion se fait par l'URL que l'outil affiche au premier lancement.",
            en: "Claude Code installed for dev, with the machine's context and the Pupitre skills. Signing in happens through the URL the tool prints on first run.",
        },
    ),
    (
        "module.ai.codex.summary",
        Message {
            fr: "Codex installé pour dev, avec le contexte de la machine et les skills Pupitre. La connexion passe par l'URL affichée au premier lancement et votre abonnement.",
            en: "Codex installed for dev, with the machine's context and the Pupitre skills. Signing in goes through the URL printed on first run and your own subscription.",
        },
    ),
    (
        "module.ai.copilot.summary",
        Message {
            fr: "Le CLI de GitHub Copilot posé par mise, avec le contexte de la machine et les skills Pupitre. La connexion se fait par copilot login et le code d'appareil, sur votre abonnement Copilot.",
            en: "The GitHub Copilot CLI installed through mise, with the machine's context and the Pupitre skills. Signing in goes through copilot login and the device code, on your own Copilot subscription.",
        },
    ),
    (
        "module.ai.gemini.summary",
        Message {
            fr: "Gemini CLI posé par mise, avec le contexte de la machine et les skills Pupitre. La connexion se fait par votre compte Google — le niveau gratuit suffit — ou par une clé d'API.",
            en: "Gemini CLI installed through mise, with the machine's context and the Pupitre skills. Signing in goes through your Google account — the free tier is enough — or an API key.",
        },
    ),
    (
        "module.ai.cursor.summary",
        Message {
            fr: "Le CLI de Cursor installé pour dev, avec les skills Pupitre. Cursor n'a pas de fichier de contexte global : vos règles restent dans votre compte. La connexion passe par l'URL affichée par cursor-agent login et votre abonnement Cursor.",
            en: "The Cursor CLI installed for dev, with the Pupitre skills. Cursor has no global context file: your rules stay in your account. Signing in goes through the URL cursor-agent login prints and your own Cursor subscription.",
        },
    ),
    (
        "module.ai.openclaw.summary",
        Message {
            fr: "OpenClaw posé par mise sur le Node 24 de la machine : l'assistant personnel joignable depuis Telegram, Discord ou WhatsApp, avec les fournisseurs de modèles de votre choix, sa gateway en service systemd, et les skills Pupitre. Les canaux se branchent par openclaw onboard dans un terminal.",
            en: "OpenClaw installed through mise on the machine's Node 24: the personal assistant reached from Telegram, Discord or WhatsApp, with the model providers of your choice, its gateway as a systemd service, and the Pupitre skills. Channels are wired with openclaw onboard in a terminal.",
        },
    ),
    ("module.ai.openclaw.providers.label", Message { fr: "Fournisseurs de modèles", en: "Model providers" }),
    (
        "module.ai.openclaw.providers.help",
        Message {
            fr: "Un fournisseur par ligne, sous la forme nom:clé — anthropic:sk-…, openai:sk-…",
            en: "One provider per line, as name:key — anthropic:sk-…, openai:sk-…",
        },
    ),
    (
        "module.ai.openclaw.providers.hint",
        Message {
            fr: "Le nom devient la variable que la gateway lit : anthropic donne ANTHROPIC_API_KEY, openai OPENAI_API_KEY, gemini GEMINI_API_KEY. Les clés vivent dans un fichier que seul dev peut lire.",
            en: "The name becomes the variable the gateway reads: anthropic gives ANTHROPIC_API_KEY, openai OPENAI_API_KEY, gemini GEMINI_API_KEY. The keys live in a file only dev can read.",
        },
    ),
    ("module.ai.openclaw.always_on.label", Message { fr: "Gateway toujours active", en: "Gateway always on" }),
    (
        "module.ai.openclaw.always_on.help",
        Message {
            fr: "Un service systemd garde la gateway en marche sur 127.0.0.1:18789 : c'est elle que les canaux joignent.",
            en: "A systemd service keeps the gateway running on 127.0.0.1:18789: it is what the channels reach.",
        },
    ),
    (
        "modules.openclaw.node_too_old",
        Message {
            fr: "OpenClaw demande Node 24.16 ou plus récent, la machine tient %q : choisissez Node 24 dans le module Node.js et appliquez sa configuration",
            en: "OpenClaw needs Node 24.16 or later, the machine holds %q: choose Node 24 in the Node.js module and apply its configuration",
        },
    ),
    (
        "module.ai.t3code.summary",
        Message {
            fr: "Le serveur de T3 Code posé par mise sur le Node de la machine, en service systemd sur 127.0.0.1. T3 Code, sur votre ordinateur, s'y relie par un tunnel depuis Pupitre et pilote Claude Code, Codex ou OpenCode sur ce serveur.",
            en: "T3 Code's server installed through mise on the machine's Node, as a systemd service on 127.0.0.1. T3 Code on your computer links to it through a tunnel from Pupitre and drives Claude Code, Codex or OpenCode on this server.",
        },
    ),
    ("module.ai.t3code.port.label", Message { fr: "Port", en: "Port" }),
    (
        "module.ai.t3code.port.help",
        Message {
            fr: "Le serveur n'écoute que sur 127.0.0.1 : il n'est joignable qu'à travers le tunnel de Pupitre.",
            en: "The server listens on 127.0.0.1 only: it is reached through Pupitre's tunnel and nothing else.",
        },
    ),
    (
        "modules.t3code.pair.stopped",
        Message {
            fr: "Le serveur de T3 Code est arrêté : aucun appareil ne peut s'y relier",
            en: "T3 Code's server is stopped: no device can link to it",
        },
    ),
    (
        "modules.t3code.pair.stopped.fix",
        Message {
            fr: "Démarrez le service T3 Code, puis reliez cet ordinateur", en: "Start the T3 Code service, then link this computer"
        },
    ),
    ("modules.t3code.pair.failed", Message { fr: "T3 Code n'a pas créé de lien de pairage : %s", en: "T3 Code made no pairing link: %s" }),
    (
        "modules.t3code.pair.unreadable",
        Message {
            fr: "T3 Code a répondu sans adresse de pairage sur 127.0.0.1 : sa version ne parle peut-être plus la même langue que cet agent",
            en: "T3 Code answered without a pairing address on 127.0.0.1: its version may no longer speak this agent's language",
        },
    ),
    (
        "module.ai.opencode.summary",
        Message {
            fr: "OpenCode installé pour dev, avec le contexte de la machine et les skills Pupitre. Open source et sans fournisseur imposé : opencode auth login branche un abonnement Claude, ChatGPT ou Copilot, ou la clé d'un des fournisseurs qu'il connaît.",
            en: "OpenCode installed for dev, with the machine's context and the Pupitre skills. Open source and tied to no provider: opencode auth login connects a Claude, ChatGPT or Copilot subscription, or the key of any provider it knows.",
        },
    ),
    (
        "module.ai.hermes.always_on.help",
        Message {
            fr: "Un service systemd garde Hermes en marche entre deux sessions.",
            en: "A systemd service keeps Hermes running between two sessions.",
        },
    ),
    ("module.ai.hermes.always_on.label", Message { fr: "Toujours actif", en: "Always on" }),
    ("module.ai.hermes.providers.label", Message { fr: "Fournisseurs de modèles", en: "Model providers" }),
    (
        "module.ai.hermes.summary",
        Message {
            fr: "L'agent Hermes de Nous Research, posé par Python, avec les fournisseurs de modèles de votre choix et, si vous le voulez, un service qui le garde en marche.",
            en: "The Hermes agent from Nous Research, installed through Python, with the model providers of your choice and, if you want one, a service that keeps it running.",
        },
    ),
    (
        "module.core.hardening.keep_root.help",
        Message {
            fr: "Root reste joignable, par clé seulement, jamais par mot de passe. Pour qui veut garder la main sur son serveur.",
            en: "Root stays reachable, by key only, never by password. For those who want to keep a hand on their server.",
        },
    ),
    ("module.core.hardening.keep_root.label", Message { fr: "Garder l'accès root", en: "Keep root access" }),
    ("module.core.hardening.name", Message { fr: "Sécurisation", en: "Hardening" }),
    (
        "module.core.hardening.ssh_443.help",
        Message { fr: "Pour les réseaux qui filtrent le port 22.", en: "For networks that filter port 22." },
    ),
    ("module.core.hardening.ssh_443.label", Message { fr: "SSH aussi sur le port 443", en: "SSH on port 443 as well" }),
    (
        "module.core.hardening.summary",
        Message {
            fr: "Pare-feu ufw sur SSH seul, fail2ban, puis fermeture de root et des mots de passe une fois qu'une clé ouvre dev.",
            en: "ufw on SSH alone, fail2ban, then root and passwords closed once a key opens dev.",
        },
    ),
    ("module.core.system.git_email.label", Message { fr: "Email pour git", en: "Email for git" }),
    ("module.core.system.git_name.label", Message { fr: "Nom pour git", en: "Name for git" }),
    ("module.core.system.name", Message { fr: "Système", en: "System" }),
    ("module.core.system.projects_dir.label", Message { fr: "Dossier des projets", en: "Projects folder" }),
    (
        "module.core.system.summary",
        Message {
            fr: "Paquets de base, fuseau, mises à jour de sécurité, swap, garde-fou mémoire, utilisateur dev avec sudo, zsh, tmux, identité git et service de l'agent.",
            en: "Base packages, timezone, security updates, swap, memory guard, a dev user with sudo, zsh, tmux, git identity and the agent's service.",
        },
    ),
    (
        "module.core.system.timezone.help",
        Message { fr: "Nom IANA, par exemple Europe/Paris.", en: "An IANA name, for example Europe/Paris." },
    ),
    ("module.core.system.timezone.label", Message { fr: "Fuseau horaire", en: "Timezone" }),
    (
        "module.db.ai_access.help",
        Message {
            fr: "Claude, Codex et les autres agents du serveur ou de votre poste lisent et modifient cette base par le serveur MCP de Pupitre, sans son mot de passe ni sudo.",
            en: "Claude, Codex and the other agents on the server or your laptop read and change this database through Pupitre's MCP server, without its password or sudo.",
        },
    ),
    ("module.db.ai_access.label", Message { fr: "Accès des agents IA", en: "AI agents' access" }),
    (
        "module.db.mongodb.app_password.help",
        Message {
            fr: "Celui que vos applications et votre poste utilisent, à travers le tunnel SSH.",
            en: "The one your applications and your laptop use, through the SSH tunnel.",
        },
    ),
    ("module.db.mongodb.app_password.label", Message { fr: "Mot de passe de l'utilisateur applicatif", en: "Application user password" }),
    (
        "module.db.mongodb.app_user.help",
        Message { fr: "Celui que vos applications et votre poste utilisent.", en: "The one your applications and your laptop use." },
    ),
    ("module.db.mongodb.app_user.label", Message { fr: "Utilisateur applicatif", en: "Application user" }),
    (
        "module.db.mongodb.cache_mb.help",
        Message { fr: "0 : un quart de la mémoire de la machine.", en: "0: a quarter of the machine's memory." },
    ),
    ("module.db.mongodb.cache_mb.label", Message { fr: "Cache WiredTiger (Mo)", en: "WiredTiger cache (MB)" }),
    ("module.db.mongodb.port.help", Message { fr: "Sur 127.0.0.1 seulement.", en: "On 127.0.0.1 only." }),
    ("module.db.mongodb.port.label", Message { fr: "Port", en: "Port" }),
    (
        "module.db.mailpit.summary",
        Message {
            fr: "Mailpit, binaire de la release GitHub vérifié par son checksum, en service systemd sous dev : un serveur SMTP local qui capture tout ce que vos projets envoient, et l'interface qui le montre, sur localhost.",
            en: "Mailpit, the GitHub release binary checked against its digest, as a systemd service under dev: a local SMTP server that catches everything your projects send, and the interface that shows it, on the loopback.",
        },
    ),
    ("module.db.mailpit.smtp_port.label", Message { fr: "Port SMTP", en: "SMTP port" }),
    (
        "module.db.mailpit.smtp_port.help",
        Message {
            fr: "Celui que vos projets mettent dans leur configuration mail.",
            en: "The one your projects put in their mail configuration.",
        },
    ),
    ("module.db.mailpit.http_port.label", Message { fr: "Port de l'interface", en: "Interface port" }),
    (
        "module.db.mailpit.http_port.help",
        Message {
            fr: "L'interface qui liste les messages capturés, sur 127.0.0.1.",
            en: "The interface that lists the caught messages, on 127.0.0.1.",
        },
    ),
    (
        "module.db.mongodb.summary",
        Message {
            fr: "MongoDB à la version choisie, lié à 127.0.0.1 sur le port voulu, authentification active, un utilisateur applicatif et les archives mongodump de ~/dumps importées.",
            en: "MongoDB at the chosen version, bound to 127.0.0.1 on the port you want, authentication on, one application user, and the mongodump archives in ~/dumps imported.",
        },
    ),
    ("module.db.mongodb.version.label", Message { fr: "Version majeure", en: "Major version" }),
    ("module.db.mysql.app_password.label", Message { fr: "Mot de passe du compte applicatif", en: "Application account password" }),
    (
        "module.db.mysql.app_user.help",
        Message {
            fr: "Celui que vos applications utilisent en TCP sur localhost.",
            en: "The one your applications use over TCP on the loopback.",
        },
    ),
    ("module.db.mysql.app_user.label", Message { fr: "Compte applicatif", en: "Application account" }),
    (
        "module.db.mysql.buffer_pool.help",
        Message {
            fr: "Vide : un quart de la mémoire de la machine. Sinon une taille MySQL, par exemple 2G.",
            en: "Empty: a quarter of the machine's memory. Otherwise a MySQL size, for example 2G.",
        },
    ),
    ("module.db.mysql.buffer_pool.label", Message { fr: "Buffer pool InnoDB", en: "InnoDB buffer pool" }),
    (
        "module.db.mysql.engine.help",
        Message {
            fr: "MariaDB reste compatible avec la plupart des clients MySQL.",
            en: "MariaDB stays compatible with most MySQL clients.",
        },
    ),
    ("module.db.mysql.engine.label", Message { fr: "Moteur", en: "Engine" }),
    ("module.db.mysql.name", Message { fr: "MySQL 8 ou MariaDB", en: "MySQL 8 or MariaDB" }),
    ("module.db.mysql.port.help", Message { fr: "Sur 127.0.0.1 seulement.", en: "On 127.0.0.1 only." }),
    ("module.db.mysql.port.label", Message { fr: "Port", en: "Port" }),
    (
        "module.db.mysql.remote_password.help",
        Message { fr: "Celui que votre poste utilise à travers le tunnel SSH.", en: "The one your laptop uses through the SSH tunnel." },
    ),
    ("module.db.mysql.remote_password.label", Message { fr: "Mot de passe du compte distant", en: "Remote account password" }),
    (
        "module.db.mysql.remote_user.help",
        Message { fr: "Celui que votre poste utilise à travers le tunnel SSH.", en: "The one your laptop uses through the SSH tunnel." },
    ),
    ("module.db.mysql.remote_user.label", Message { fr: "Compte distant", en: "Remote account" }),
    (
        "module.db.mysql.summary",
        Message {
            fr: "Le moteur choisi, lié à 127.0.0.1 sur le port voulu, root sur socket, un compte pour les applications, un pour votre poste à travers SSH, et les dumps de ~/dumps importés.",
            en: "The engine you pick, bound to 127.0.0.1 on the port you want, root on socket, one account for applications, one for your laptop through SSH, and the dumps in ~/dumps imported.",
        },
    ),
    ("module.db.postgres.app_password.label", Message { fr: "Mot de passe du rôle applicatif", en: "Application role password" }),
    (
        "module.db.postgres.app_role.help",
        Message {
            fr: "Celui que vos applications utilisent, et qui possède les bases importées.",
            en: "The one your applications use, and the owner of the imported databases.",
        },
    ),
    ("module.db.postgres.app_role.label", Message { fr: "Rôle applicatif", en: "Application role" }),
    ("module.db.postgres.port.help", Message { fr: "Sur 127.0.0.1 seulement.", en: "On 127.0.0.1 only." }),
    ("module.db.postgres.port.label", Message { fr: "Port", en: "Port" }),
    (
        "module.db.postgres.remote_password.help",
        Message { fr: "Celui que votre poste utilise à travers le tunnel SSH.", en: "The one your laptop uses through the SSH tunnel." },
    ),
    ("module.db.postgres.remote_password.label", Message { fr: "Mot de passe du rôle distant", en: "Remote role password" }),
    (
        "module.db.postgres.remote_role.help",
        Message { fr: "Celui que votre poste utilise à travers le tunnel SSH.", en: "The one your laptop uses through the SSH tunnel." },
    ),
    ("module.db.postgres.remote_role.label", Message { fr: "Rôle distant", en: "Remote role" }),
    (
        "module.db.postgres.shared_buffers.help",
        Message {
            fr: "Vide : un quart de la mémoire de la machine. Sinon une taille PostgreSQL, par exemple 2GB.",
            en: "Empty: a quarter of the machine's memory. Otherwise a PostgreSQL size, for example 2GB.",
        },
    ),
    ("module.db.postgres.shared_buffers.label", Message { fr: "Mémoire partagée", en: "Shared buffers" }),
    (
        "module.db.postgres.summary",
        Message {
            fr: "PostgreSQL à la version choisie, lié à 127.0.0.1 sur le port voulu, un rôle pour les applications, un pour votre poste à travers SSH, les extensions courantes et les dumps de ~/dumps importés.",
            en: "PostgreSQL at the chosen version, bound to 127.0.0.1 on the port you want, one role for applications, one for your laptop through SSH, the usual extensions and the dumps in ~/dumps imported.",
        },
    ),
    ("module.db.postgres.version.label", Message { fr: "Version majeure", en: "Major version" }),
    (
        "module.db.redis.maxmemory_mb.help",
        Message { fr: "0 : aucune limite, Redis prend ce dont il a besoin.", en: "0: no cap, Redis takes what it needs." },
    ),
    ("module.db.redis.maxmemory_mb.label", Message { fr: "Mémoire maximale (Mo)", en: "Maximum memory (MB)" }),
    (
        "module.db.redis.maxmemory_policy.help",
        Message {
            fr: "Ce que Redis évince une fois le plafond atteint. Sans plafond, il n'évince rien.",
            en: "What Redis evicts once the cap is reached. Without a cap it evicts nothing.",
        },
    ),
    ("module.db.redis.maxmemory_policy.label", Message { fr: "Politique d'éviction", en: "Eviction policy" }),
    (
        "module.db.redis.auth.refused",
        Message { fr: "redis refuse le mot de passe : journalctl -u %s -n 40", en: "redis refuses the password: journalctl -u %s -n 40" },
    ),
    ("module.db.redis.password.label", Message { fr: "Mot de passe", en: "Password" }),
    (
        "module.db.redis.persistence.help",
        Message {
            fr: "Le fichier append-only : les données survivent à un redémarrage.",
            en: "The append-only journal: the data survives a restart.",
        },
    ),
    ("module.db.redis.persistence.label", Message { fr: "Persistance", en: "Persistence" }),
    ("module.db.redis.port.help", Message { fr: "Sur 127.0.0.1 seulement.", en: "On 127.0.0.1 only." }),
    ("module.db.redis.port.label", Message { fr: "Port", en: "Port" }),
    (
        "module.db.redis.summary",
        Message {
            fr: "Cache et files d'attente, liés à 127.0.0.1, avec mot de passe, persistance et limite mémoire au choix.",
            en: "Cache and queues, bound to 127.0.0.1, with a password, persistence and a memory cap of your choosing.",
        },
    ),
    ("module.editor.jetbrains.ide.label", Message { fr: "IDE", en: "IDE" }),
    (
        "module.editor.jetbrains.summary",
        Message {
            fr: "Le backend de développement distant posé d'avance là où JetBrains Gateway le cherche, JVM taillée pour la mémoire de la machine ; la licence reste la vôtre, rien à activer ici.",
            en: "The remote development backend put where JetBrains Gateway looks for it, with a JVM sized for the machine's memory; the licence stays yours, nothing to activate here.",
        },
    ),
    ("module.editor.jetbrains.version.label", Message { fr: "Version", en: "Version" }),
    ("module.editor.vscode.extensions.label", Message { fr: "Extensions", en: "Extensions" }),
    (
        "module.editor.vscode.summary",
        Message {
            fr: "La commande code et le serveur distant posés d'avance : la première connexion Remote SSH n'installe plus rien, extensions comprises. Vaut aussi pour Cursor et Windsurf, qui posent leur propre serveur par le même mécanisme.",
            en: "The code command and the remote server put in place ahead of time: the first Remote SSH connection installs nothing, extensions included. Works for Cursor and Windsurf too, which install their own server the same way.",
        },
    ),
    ("module.editor.vscode.tunnel.label", Message { fr: "Remote Tunnel", en: "Remote Tunnel" }),
    (
        "module.editor.zed.summary",
        Message {
            fr: "Le serveur distant de Zed posé d'avance pour la version que vous utilisez ; le projet s'ouvre par un lien zed://ssh, sans rien télécharger à la connexion.",
            en: "Zed's remote server put in place ahead of time for the version you run; the project opens through a zed://ssh link, with nothing to download on connection.",
        },
    ),
    ("module.editor.zed.version.label", Message { fr: "Version", en: "Version" }),
    ("module.exposure.caddy.credential.domain.label", Message { fr: "Domaine", en: "Domain" }),
    (
        "module.exposure.caddy.domain.help",
        Message {
            fr: "Le domaine sous lequel les sous-domaines des projets répondent, par exemple flyleaf.dev. Son enregistrement DNS doit déjà pointer sur ce serveur.",
            en: "The domain under which the projects' subdomains answer, for example flyleaf.dev. Its DNS record must already point at this server.",
        },
    ),
    (
        "module.exposure.caddy.domain.hint",
        Message {
            fr: "Chez votre registrar, créez un enregistrement A qui pointe ce domaine et le wildcard *.domaine sur l'adresse IP de ce serveur. Let's Encrypt vérifie ce chemin avant d'émettre le certificat : sans lui, l'installation démarre mais aucun projet n'obtient de certificat.",
            en: "At your registrar, create an A record pointing this domain and the wildcard *.domain at this server's IP address. Let's Encrypt checks that path before issuing the certificate: without it the install runs but no project gets one.",
        },
    ),
    ("module.exposure.caddy.domain.label", Message { fr: "Domaine des projets", en: "Projects domain" }),
    (
        "module.exposure.caddy.email.help",
        Message {
            fr: "Celle qui recevra les avis d'expiration de certificat.",
            en: "The one that will receive certificate expiry notices.",
        },
    ),
    (
        "module.exposure.caddy.email.hint",
        Message {
            fr: "Let's Encrypt s'en sert pour prévenir d'un certificat qui approche de son expiration ou d'un renouvellement qui échoue. Elle n'est jamais publiée et ne quitte pas ce serveur.",
            en: "Let's Encrypt uses it to warn about a certificate nearing expiry or a renewal that fails. It is never published and never leaves this server.",
        },
    ),
    ("module.exposure.caddy.email.label", Message { fr: "Adresse pour Let's Encrypt", en: "Address for Let's Encrypt" }),
    (
        "module.exposure.caddy.http_port.help",
        Message {
            fr: "Celui qui répond aux redirections et au défi ACME.", en: "The one that answers redirects and the ACME challenge."
        },
    ),
    ("module.exposure.caddy.http_port.label", Message { fr: "Port HTTP", en: "HTTP port" }),
    ("module.exposure.caddy.https_port.help", Message { fr: "Celui qui sert les projets.", en: "The one that serves the projects." }),
    ("module.exposure.caddy.https_port.label", Message { fr: "Port HTTPS", en: "HTTPS port" }),
    (
        "module.exposure.tailscale.summary",
        Message {
            fr: "Tailscale depuis le dépôt de l'éditeur, la machine jointe à votre tailnet par une clé d'authentification : SSH et URL de preview depuis votre téléphone ou un autre poste, sans rien exposer publiquement.",
            en: "Tailscale from the vendor's repository, the machine joined to your tailnet with an auth key: SSH and preview URLs from your phone or another computer, with nothing exposed publicly.",
        },
    ),
    ("module.exposure.tailscale.auth_key.label", Message { fr: "Clé d'authentification", en: "Auth key" }),
    (
        "module.exposure.tailscale.auth_key.help",
        Message {
            fr: "Elle ne sert qu'à joindre le tailnet une fois ; la machine garde ensuite sa propre clé de nœud.",
            en: "It only joins the tailnet once; the machine then keeps its own node key.",
        },
    ),
    (
        "module.exposure.tailscale.auth_key.hint",
        Message {
            fr: "Dans la console d'administration Tailscale, Settings › Keys › Generate auth key. Une clé pré-approuvée évite d'avoir à approuver la machine ensuite.",
            en: "In the Tailscale admin console, Settings › Keys › Generate auth key. A pre-approved key saves approving the machine afterwards.",
        },
    ),
    ("module.exposure.tailscale.hostname.label", Message { fr: "Nom sur le tailnet", en: "Name on the tailnet" }),
    (
        "module.exposure.tailscale.hostname.help",
        Message { fr: "Vide, c'est le nom d'hôte du serveur.", en: "Empty, the server's own hostname." },
    ),
    ("module.exposure.tailscale.ssh.label", Message { fr: "Tailscale SSH", en: "Tailscale SSH" }),
    (
        "module.exposure.tailscale.ssh.help",
        Message {
            fr: "Ouvre SSH aux membres du tailnet par leur identité Tailscale. Tailscale répond avant sshd : ni AllowUsers, ni la fermeture de root, ni fail2ban ne s'appliquent, seule la politique d'accès du tailnet décide qui entre et sous quel compte, root compris. Désactivé par défaut ; la clé de l'app continue d'ouvrir dev.",
            en: "Opens SSH to tailnet members by their Tailscale identity. Tailscale answers before sshd: neither AllowUsers, nor root being closed, nor fail2ban applies, only the tailnet's access policy decides who gets in and as which account, root included. Off by default; the app's key still opens dev.",
        },
    ),
    (
        "modules.tailscale.not_running",
        Message {
            fr: "tailscale up a répondu mais le nœud n'est pas en marche : tailscale status --json le dira",
            en: "tailscale up answered but the node is not running: tailscale status --json will say",
        },
    ),
    (
        "module.exposure.caddy.summary",
        Message {
            fr: "Reverse proxy avec certificats Let's Encrypt automatiques, une route par projet qui déclare un sous-domaine, pour un domaine qui n'est pas chez Cloudflare.",
            en: "A reverse proxy with automatic Let's Encrypt certificates, one route per project that declares a subdomain, for a domain that is not on Cloudflare.",
        },
    ),
    ("module.exposure.cloudflare.account_tag.label", Message { fr: "Compte du tunnel", en: "Tunnel account" }),
    ("module.exposure.cloudflare.credential.domain.label", Message { fr: "Domaine", en: "Domain" }),
    (
        "module.exposure.cloudflare.domain.help",
        Message {
            fr: "Le domaine sous lequel les sous-domaines des projets de ce serveur répondent. Il appartient à une zone de votre compte Cloudflare.",
            en: "The domain under which this server's project subdomains answer. It belongs to a zone of your Cloudflare account.",
        },
    ),
    (
        "module.exposure.cloudflare.domain.hint",
        Message {
            fr: "Pas d'enregistrement DNS à créer : l'app écrit elle-même un CNAME par projet vers le tunnel, et Cloudflare émet le certificat. Le domaine peut être la zone elle-même ou un sous-domaine de celle-ci, ce qui donne à chaque serveur le sien.",
            en: "No DNS record to create: the app writes one CNAME per project towards the tunnel itself, and Cloudflare issues the certificate. The domain may be the zone itself or a subdomain of it, which gives each server its own.",
        },
    ),
    ("module.exposure.cloudflare.domain.label", Message { fr: "Domaine des projets", en: "Projects domain" }),
    (
        "module.exposure.name_prefix.help",
        Message {
            fr: "Placé devant le sous-domaine de chaque projet : avec « dev », le site « shop » répond à dev-shop. Un nom qui le porte déjà reste tel quel, et les adresses déjà données ne changent pas.",
            en: "Put in front of each project's subdomain: with \"dev\", the site \"shop\" answers at dev-shop. A name that already carries it stays as it is, and addresses already given do not change.",
        },
    ),
    ("module.exposure.name_prefix.label", Message { fr: "Préfixe des sous-domaines", en: "Subdomain prefix" }),
    (
        "module.exposure.name_suffix.help",
        Message {
            fr: "Placé à la fin du sous-domaine de chaque projet : avec « dev », le site « shop » répond à shop-dev. Un nom qui le porte déjà reste tel quel, et les adresses déjà données ne changent pas.",
            en: "Put at the end of each project's subdomain: with \"dev\", the site \"shop\" answers at shop-dev. A name that already carries it stays as it is, and addresses already given do not change.",
        },
    ),
    ("module.exposure.name_suffix.label", Message { fr: "Suffixe des sous-domaines", en: "Subdomain suffix" }),
    (
        "module.exposure.cloudflare.summary",
        Message {
            fr: "Un tunnel et un sous-domaine par projet sur votre compte Cloudflare, le certificat étant géré par Cloudflare.",
            en: "A tunnel and one subdomain per project on your own Cloudflare account, with the certificate managed by Cloudflare.",
        },
    ),
    ("module.exposure.cloudflare.tunnel_id.label", Message { fr: "Identifiant du tunnel", en: "Tunnel identifier" }),
    ("module.exposure.cloudflare.tunnel_secret.label", Message { fr: "Secret du tunnel", en: "Tunnel secret" }),
    (
        "module.runtime.docker.compose.help",
        Message { fr: "Le plugin docker compose, et buildx avec lui.", en: "The docker compose plugin, and buildx with it." },
    ),
    ("module.runtime.docker.compose.label", Message { fr: "Compose", en: "Compose" }),
    (
        "module.runtime.docker.data_root.help",
        Message {
            fr: "Vide : /var/lib/docker. Sinon un chemin absolu, sur le disque qui a la place.",
            en: "Empty: /var/lib/docker. Otherwise an absolute path, on the disk that has the room.",
        },
    ),
    ("module.runtime.docker.data_root.label", Message { fr: "Dossier des images", en: "Images folder" }),
    (
        "module.runtime.docker.log_max_size.help",
        Message {
            fr: "Vide : 10m. La rotation garde trois fichiers par conteneur.",
            en: "Empty: 10m. Rotation keeps three files per container.",
        },
    ),
    ("module.runtime.docker.log_max_size.label", Message { fr: "Taille d'un fichier de log", en: "Size of one log file" }),
    (
        "module.runtime.docker.summary",
        Message {
            fr: "Docker Engine et Compose depuis le dépôt de Docker, l'utilisateur dev dans le groupe docker, le daemon lié à sa socket et à rien d'autre.",
            en: "Docker Engine and Compose from Docker's own repository, the dev user in the docker group, and the daemon bound to its socket and nothing else.",
        },
    ),
    ("module.runtime.go.go_versions.label", Message { fr: "Versions de Go", en: "Go versions" }),
    (
        "module.runtime.go.go_versions.help",
        Message {
            fr: "La plus récente cochée est celle par défaut ; un projet peut en choisir une autre.",
            en: "The newest checked is the default; a project may pick another.",
        },
    ),
    (
        "module.runtime.go.gopath.help",
        Message {
            fr: "Vide : ~/go. Sinon un chemin absolu, par exemple /srv/go.",
            en: "Empty: ~/go. Otherwise an absolute path, for example /srv/go.",
        },
    ),
    ("module.runtime.go.gopath.label", Message { fr: "GOPATH", en: "GOPATH" }),
    (
        "module.runtime.go.summary",
        Message {
            fr: "Go par mise, aux versions choisies, avec GOPATH et les binaires de go install actifs dans tous les shells.",
            en: "Go through mise, at the chosen versions, with GOPATH and the binaries of go install active in every shell.",
        },
    ),
    ("module.runtime.java.java_versions.label", Message { fr: "Versions de Java", en: "Java versions" }),
    (
        "module.runtime.java.java_versions.help",
        Message {
            fr: "La plus récente cochée est celle par défaut ; un projet peut en choisir une autre.",
            en: "The newest checked is the default; a project may pick another.",
        },
    ),
    (
        "module.runtime.java.summary",
        Message {
            fr: "Temurin par mise aux versions choisies, JAVA_HOME pour tous les shells et daemon Gradle dimensionné d'après la mémoire de la machine.",
            en: "Temurin through mise at the chosen versions, JAVA_HOME for every shell, and a Gradle daemon sized after the machine's memory.",
        },
    ),
    (
        "module.runtime.node.bun.help",
        Message { fr: "Runtime et gestionnaire de paquets JavaScript.", en: "A JavaScript runtime and package manager." },
    ),
    ("module.runtime.node.bun.label", Message { fr: "Bun", en: "Bun" }),
    ("module.runtime.node.node_versions.label", Message { fr: "Versions de Node", en: "Node versions" }),
    (
        "module.runtime.node.node_versions.help",
        Message {
            fr: "La plus récente cochée est celle par défaut ; un projet peut en choisir une autre.",
            en: "The newest checked is the default; a project may pick another.",
        },
    ),
    (
        "module.runtime.node.pnpm.help",
        Message {
            fr: "Avec corepack, chaque dépôt garde la version qu'il déclare.",
            en: "With corepack, every repository keeps the version it declares.",
        },
    ),
    ("module.runtime.node.pnpm.label", Message { fr: "pnpm", en: "pnpm" }),
    (
        "module.runtime.node.summary",
        Message {
            fr: "mise, Node aux versions choisies, Bun, pnpm et Yarn en option, actifs dans tous les shells y compris ceux d'une commande ssh.",
            en: "mise, Node at the chosen versions, Bun, pnpm and Yarn optional, active in every shell including those of an ssh command.",
        },
    ),
    (
        "module.runtime.node.yarn.help",
        Message {
            fr: "Par corepack, comme pnpm. Peu de dépôts récents en ont encore besoin.",
            en: "Through corepack, like pnpm. Few recent repositories still need it.",
        },
    ),
    ("module.runtime.node.yarn.label", Message { fr: "Yarn", en: "Yarn" }),
    (
        "module.runtime.php.composer.help",
        Message { fr: "Le gestionnaire de dépendances de l'écosystème PHP.", en: "The dependency manager of the PHP ecosystem." },
    ),
    ("module.runtime.php.composer.label", Message { fr: "Composer", en: "Composer" }),
    (
        "module.runtime.php.memory_limit.help",
        Message { fr: "La limite mémoire du CLI. Vide : 512M.", en: "The CLI's memory cap. Empty: 512M." },
    ),
    ("module.runtime.php.memory_limit.label", Message { fr: "memory_limit", en: "memory_limit" }),
    ("module.runtime.php.php_versions.label", Message { fr: "Versions de PHP", en: "PHP versions" }),
    (
        "module.runtime.php.php_versions.help",
        Message {
            fr: "La plus récente cochée est celle par défaut ; un projet peut en choisir une autre.",
            en: "The newest checked is the default; a project may pick another.",
        },
    ),
    (
        "module.runtime.php.summary",
        Message {
            fr: "PHP compilé par mise aux versions choisies, Composer en option, actifs dans tous les shells.",
            en: "PHP compiled by mise at the chosen versions, Composer optional, active in every shell.",
        },
    ),
    ("module.runtime.python.python_versions.label", Message { fr: "Versions de Python", en: "Python versions" }),
    (
        "module.runtime.python.python_versions.help",
        Message {
            fr: "La plus récente cochée est celle par défaut ; un projet peut en choisir une autre.",
            en: "The newest checked is the default; a project may pick another.",
        },
    ),
    (
        "module.runtime.python.summary",
        Message {
            fr: "uv et Python aux versions choisies, tous deux posés par mise et actifs dans tous les shells.",
            en: "uv and Python at the chosen versions, both installed by mise and active in every shell.",
        },
    ),
    (
        "module.runtime.ruby.bundler.help",
        Message { fr: "Le gestionnaire de dépendances de l'écosystème Ruby.", en: "The dependency manager of the Ruby ecosystem." },
    ),
    ("module.runtime.ruby.bundler.label", Message { fr: "Bundler", en: "Bundler" }),
    ("module.runtime.ruby.ruby_versions.label", Message { fr: "Versions de Ruby", en: "Ruby versions" }),
    (
        "module.runtime.ruby.ruby_versions.help",
        Message {
            fr: "La plus récente cochée est celle par défaut ; un projet peut en choisir une autre.",
            en: "The newest checked is the default; a project may pick another.",
        },
    ),
    (
        "module.runtime.rust.summary",
        Message {
            fr: "Rust par mise, qui pose rustup et les versions choisies ; cargo, rustc et ce que cargo install construit sont sur le PATH de tous les shells.",
            en: "Rust through mise, which installs rustup and the chosen versions; cargo, rustc and whatever cargo install builds are on the path of every shell.",
        },
    ),
    ("module.runtime.rust.rust_versions.label", Message { fr: "Versions de Rust", en: "Rust versions" }),
    (
        "module.runtime.rust.rust_versions.help",
        Message {
            fr: "La plus récente cochée est celle par défaut ; un projet peut en choisir une autre.",
            en: "The newest checked is the default; a project may pick another.",
        },
    ),
    (
        "module.runtime.ruby.summary",
        Message {
            fr: "Ruby compilé par mise aux versions choisies, Bundler en option, actifs dans tous les shells.",
            en: "Ruby compiled by mise at the chosen versions, Bundler optional, active in every shell.",
        },
    ),
    ("module.tool.1password.service_account_token.label", Message { fr: "Token du compte de service", en: "Service account token" }),
    (
        "module.tool.1password.summary",
        Message {
            fr: "La CLI op et un compte de service, pour produire le .env.local d'un projet depuis le template que son dépôt versionne.",
            en: "The op CLI and a service account, to produce a project's .env.local from the template its repository versions.",
        },
    ),
    (
        "module.tool.github.summary",
        Message {
            fr: "La commande gh, le clone HTTPS sans clé grâce au token, et la clé publique du serveur enregistrée sur le compte.",
            en: "The gh command, HTTPS clones without a key thanks to the token, and the server's public key registered on the account.",
        },
    ),
    ("module.tool.github.token.label", Message { fr: "Token d'accès", en: "Access token" }),
    ("module.tool.neon.api_key.label", Message { fr: "Clé d'API", en: "API key" }),
    (
        "module.tool.neon.summary",
        Message {
            fr: "Le CLI Neon posé, et la clé gardée sur la machine : vos projets parlent à votre compte Neon, et vous décidez de vos bases.",
            en: "The Neon CLI installed, and the key kept on the machine: your projects talk to your own Neon account, which stays yours to shape.",
        },
    ),
    ("module.tool.wrangler.api_token.label", Message { fr: "Token d'API", en: "API token" }),
    ("module.tool.wrangler.account_id.label", Message { fr: "Identifiant du compte", en: "Account identifier" }),
    (
        "module.tool.vercel.summary",
        Message {
            fr: "Le CLI Vercel posé par mise, avec le token de votre compte Vercel dans VERCEL_TOKEN : vercel deploy, vercel env et vercel logs répondent depuis le serveur sans connexion à refaire.",
            en: "The Vercel CLI installed through mise, with your Vercel account's token in VERCEL_TOKEN: vercel deploy, vercel env and vercel logs answer from the server with no sign-in to redo.",
        },
    ),
    ("module.tool.vercel.token.label", Message { fr: "Token Vercel", en: "Vercel token" }),
    (
        "module.tool.supabase.summary",
        Message {
            fr: "Le CLI Supabase, binaire de la release GitHub vérifié par son checksum, avec le token de votre compte dans SUPABASE_ACCESS_TOKEN : vous pushez migrations, types et fonctions depuis le serveur.",
            en: "The Supabase CLI, the GitHub release binary checked against its checksum, with your account's token in SUPABASE_ACCESS_TOKEN: migrations, types and functions push from the server.",
        },
    ),
    ("module.tool.supabase.access_token.label", Message { fr: "Token d'accès Supabase", en: "Supabase access token" }),
    (
        "module.tool.infisical.summary",
        Message {
            fr: "Le CLI Infisical, binaire de la release GitHub vérifié par son checksum, avec l'identité machine de votre organisation : les .env.local des projets qui versionnent un .infisical.json se remplissent depuis Infisical.",
            en: "The Infisical CLI, the GitHub release binary checked against its checksum, with your organization's machine identity: the .env.local of projects that version an .infisical.json fill in from Infisical.",
        },
    ),
    ("module.tool.infisical.domain.label", Message { fr: "Instance Infisical", en: "Infisical instance" }),
    ("module.tool.infisical.client_id.label", Message { fr: "Client ID de l'identité machine", en: "Machine identity client ID" }),
    (
        "module.tool.infisical.client_secret.label",
        Message { fr: "Client secret de l'identité machine", en: "Machine identity client secret" },
    ),
    (
        "module.tool.stripe.summary",
        Message {
            fr: "Le CLI Stripe, binaire de la release GitHub vérifié par son checksum, avec une clé de votre compte dans STRIPE_API_KEY : stripe listen renvoie les webhooks sur un projet de cette machine.",
            en: "The Stripe CLI, the GitHub release binary checked against its checksum, with a key of your account in STRIPE_API_KEY: stripe listen forwards the webhooks to a project on this machine.",
        },
    ),
    ("module.tool.stripe.api_key.label", Message { fr: "Clé d'API Stripe", en: "Stripe API key" }),
    (
        "module.tool.wrangler.summary",
        Message {
            fr: "Wrangler, le CLI de Cloudflare, et le token gardé sur la machine : vos Workers, vos bases D1 et vos Pages se déploient depuis le serveur.",
            en: "Wrangler, Cloudflare's CLI, with the token kept on the machine: your Workers, D1 databases and Pages deploy from the server.",
        },
    ),
    (
        "module.ai.hermes.providers.help",
        Message {
            fr: "Une entrée par fournisseur, sous la forme fournisseur:clé, par exemple openai:sk-…",
            en: "One entry per provider, as provider:key, for example openai:sk-…",
        },
    ),
    (
        "module.editor.jetbrains.ide.help",
        Message {
            fr: "Celui que vous ouvrez depuis Gateway ; un backend par IDE.",
            en: "The one you open from Gateway; one backend per IDE.",
        },
    ),
    (
        "module.editor.jetbrains.version.help",
        Message {
            fr: "latest, ou une version majeure comme 2026.2 ; le backend doit rester compatible avec votre Gateway.",
            en: "latest, or a major version such as 2026.2; the backend has to stay compatible with your Gateway.",
        },
    ),
    (
        "module.editor.vscode.extensions.help",
        Message {
            fr: "Un identifiant par ligne, comme esbenp.prettier-vscode ; vide, aucune extension n'est posée.",
            en: "One identifier per line, such as esbenp.prettier-vscode; empty, no extension is installed.",
        },
    ),
    (
        "module.editor.vscode.tunnel.help",
        Message {
            fr: "Un service garde le tunnel VS Code ouvert ; il demande une authentification une fois posé.",
            en: "A service keeps the VS Code tunnel open; it asks for one sign-in once installed.",
        },
    ),
    (
        "module.editor.zed.version.help",
        Message {
            fr: "latest, ou la version exacte de votre Zed (menu Zed, À propos) : le serveur distant doit correspondre au client.",
            en: "latest, or the exact version of your Zed (Zed menu, About): the remote server has to match the client.",
        },
    ),
    (
        "protocol.request.unreadable",
        Message {
            fr: "requête illisible : un objet JSON {id, cmd, params?} par ligne est attendu",
            en: "the request cannot be read: one JSON object {id, cmd, params?} per line is expected",
        },
    ),
    (
        "protocol.line.too_long",
        Message {
            fr: "ligne trop longue : aucune ligne du protocole ne dépasse quatre mébioctets",
            en: "the line is too long: no line of the protocol exceeds four mebibytes",
        },
    ),
    (
        "protocol.id.invalid",
        Message { fr: "id manquant ou invalide : entier ≥ 0 attendu", en: "the id is missing or invalid: an integer >= 0 is expected" },
    ),
    ("modules.step.failed", Message { fr: "étape en échec", en: "step failed" }),
    ("modules.step.replay", Message { fr: "  relance : %s", en: "  replay: %s" }),
    (
        "modules.uninstall.required",
        Message { fr: "%s ne peut pas être retiré : %s en dépend encore", en: "%s cannot be removed: %s still requires it" },
    ),
    (
        "modules.uninstall.required.fix",
        Message {
            fr: "Retirez d'abord %s, ou retirez les deux dans la même commande.",
            en: "Remove %s first, or remove both in the same command.",
        },
    ),
    (
        "harden.sshd.ignored",
        Message {
            fr: "sshd ne lit pas %s (%s) : ajoutez « Include /etc/ssh/sshd_config.d/*.conf » en tête de /etc/ssh/sshd_config, puis relancez harden ; fragment retiré, root reste ouvert",
            en: "sshd does not read %s (%s): add \"Include /etc/ssh/sshd_config.d/*.conf\" at the top of /etc/ssh/sshd_config, then run harden again; the fragment was removed, root stays open",
        },
    ),
    (
        "harden.sshd.ignored.unrestored",
        Message {
            fr: "sshd ne lit pas %s (%s) : ajoutez « Include /etc/ssh/sshd_config.d/*.conf » en tête de /etc/ssh/sshd_config, puis relancez harden ; fragment retiré mais sshd n'a pas pu être rechargé, root reste ouvert : %s",
            en: "sshd does not read %s (%s): add \"Include /etc/ssh/sshd_config.d/*.conf\" at the top of /etc/ssh/sshd_config, then run harden again; the fragment was removed but sshd could not be reloaded, root stays open: %s",
        },
    ),
    (
        "harden.keys.untrusted",
        Message {
            fr: "sshd (StrictModes) ignorerait %s : il doit appartenir à %s et n'être accessible en écriture qu'à lui ; chown -R %[2]s:%[2]s ~%[2]s/.ssh && chmod 700 ~%[2]s/.ssh && chmod 600 ~%[2]s/.ssh/authorized_keys, puis relancez harden",
            en: "sshd (StrictModes) would ignore %s: it must belong to %s and be writable by them alone; chown -R %[2]s:%[2]s ~%[2]s/.ssh && chmod 700 ~%[2]s/.ssh && chmod 600 ~%[2]s/.ssh/authorized_keys, then run harden again",
        },
    ),
    (
        "warn.hardening.root_stays_open",
        Message {
            fr: "le fragment sshd n'est pas réécrit : root ouvre encore par clé et seule la commande harden le ferme, après avoir vérifié qu'une clé ouvre dev",
            en: "the sshd fragment was left as it is: root still opens by key and only the harden command closes it, once a key is known to open dev",
        },
    ),
    (
        "warn.system.timezone.failed",
        Message {
            fr: "fuseau horaire %s non appliqué, l'horloge reste sur celui du système : %s",
            en: "the time zone was not set to %s, the clock stays on the system's: %s",
        },
    ),
    (
        "field.postgres.version.held",
        Message {
            fr: "le cluster tourne sur PostgreSQL %s : passez-le sur %[2]s à la main (apt-get install postgresql-%[2]s, puis pg_upgradecluster %[1]s main, puis pg_dropcluster %[1]s main) avant de changer la version ici",
            en: "the cluster runs on PostgreSQL %s: move it to %[2]s by hand (apt-get install postgresql-%[2]s, then pg_upgradecluster %[1]s main, then pg_dropcluster %[1]s main) before changing the version here",
        },
    ),
    (
        "field.mysql.engine.held",
        Message {
            fr: "%s tourne sur cette machine : retirez db.mysql, puis réinstallez-le sur %s ; les données de /var/lib/mysql restent en place",
            en: "%s runs on this machine: remove db.mysql, then install it again on %s; the data under /var/lib/mysql stays in place",
        },
    ),
    (
        "field.mongodb.version.unpublished",
        Message {
            fr: "MongoDB ne publie pas la %s pour Ubuntu %s : choisissez %s",
            en: "MongoDB does not publish %s for Ubuntu %s: choose %s",
        },
    ),
    (
        "field.mongodb.version.unsupported",
        Message {
            fr: "MongoDB ne publie aucune des versions proposées pour Ubuntu %s",
            en: "MongoDB publishes none of the offered versions for Ubuntu %s",
        },
    ),
    (
        "field.mongodb.version.held",
        Message {
            fr: "le serveur tourne sur MongoDB %s : montez-le sur %s à la main (db.adminCommand({ setFeatureCompatibilityVersion: \"%[1]s\", confirm: true }), puis les paquets de %[2]s) avant de changer la version ici",
            en: "the server runs on MongoDB %s: move it to %s by hand (db.adminCommand({ setFeatureCompatibilityVersion: \"%[1]s\", confirm: true }), then the %[2]s packages) before changing the version here",
        },
    ),
    ("db.name.invalid", Message { fr: "nom de base refusé : %s", en: "database name refused: %s" }),
    (
        "db.name.invalid.fix",
        Message {
            fr: "Un nom de base tient en lettres, chiffres, tirets et tirets bas, 64 caractères au plus.",
            en: "A database name is letters, digits, dashes and underscores, 64 characters at most.",
        },
    ),
    (
        "modules.caddy.invalid",
        Message {
            fr: "caddy refuse %s, le serveur garde la configuration précédente : %s",
            en: "caddy refuses %s, the server keeps the previous configuration: %s",
        },
    ),
    (
        "modules.caddy.invalid.fix",
        Message {
            fr: "le Caddyfile vient du domaine du service Caddy et des sous-domaines des projets : corrigez la valeur que caddy cite, puis synchronisez de nouveau",
            en: "the Caddyfile comes from the Caddy service's domain and the projects' subdomains: correct the value caddy quotes, then sync again",
        },
    ),
    (
        "modules.mise.list_failed",
        Message { fr: "mise ne peut pas dire ce qui est installé : %s", en: "mise cannot say what is installed: %s" },
    ),
    ("modules.mise.no_project", Message { fr: "aucun projet n'y est épinglé", en: "no project is pinned on it" }),
    (
        "warn.mise.options.rotated",
        Message {
            fr: "%s : les versions demandées (%s) ne sont plus proposées, %s est installée à leur place ; rouvrez le formulaire pour choisir",
            en: "%s: the versions asked for (%s) are no longer offered, %s is installed instead; open the form again to choose",
        },
    ),
    (
        "warn.mise.prune.foreign",
        Message {
            fr: "%s %s n'a pas été installé par Pupitre et reste en place : mise uninstall %[1]s@%[2]s pour le retirer",
            en: "%s %s was not installed by Pupitre and stays in place: mise uninstall %[1]s@%[2]s to remove it",
        },
    ),
    (
        "warn.mise.prune.pinned",
        Message {
            fr: "%s %s reste en place : %s l'épingle encore ; changez la version de ces projets pour le retirer",
            en: "%s %s stays in place: %s still pins it; change those projects' version to remove it",
        },
    ),
    (
        "warn.mise.upgrade.replaced",
        Message {
            fr: "%s %s remplacé par %s : les environnements virtuels, gems et paquets globaux construits dessus sont partis ; à resynchroniser : %s",
            en: "%s %s replaced by %s: the virtual environments, gems and global packages built on it are gone; to sync again: %s",
        },
    ),
    (
        "field.docker.data_root.busy",
        Message {
            fr: "des conteneurs tournent : arrêtez-les (docker stop $(docker ps -q)), déplacez /var/lib/docker vers %s, puis changez la racine ici",
            en: "containers are running: stop them (docker stop $(docker ps -q)), move /var/lib/docker to %s, then change the root here",
        },
    ),
    (
        "warn.docker.published.containers",
        Message {
            fr: "ces conteneurs publient encore sur toutes les adresses, sans qu'ufw les filtre : %s",
            en: "these containers still publish on every address, which ufw does not filter: %s",
        },
    ),
    (
        "warn.docker.published.networks",
        Message {
            fr: "ces réseaux publient encore sur toutes les adresses un port demandé sans adresse : %s",
            en: "these networks still publish a port asked without an address on every address: %s",
        },
    ),
    (
        "warn.docker.published.fix",
        Message {
            fr: "pour les fermer : arrêtez les conteneurs (docker stop $(docker ps -q)), relancez le démon (sudo systemctl restart docker), puis recréez chaque projet compose dans son dossier (docker compose down && docker compose up -d) et chaque réseau créé à la main (docker network rm <réseau> && docker network create <réseau>)",
            en: "to close them: stop the containers (docker stop $(docker ps -q)), restart the daemon (sudo systemctl restart docker), then recreate each compose project in its folder (docker compose down && docker compose up -d) and each network made by hand (docker network rm <network> && docker network create <network>)",
        },
    ),
    (
        "warn.docker.group.reopen",
        Message {
            fr: "%s vient de rejoindre le groupe %s : les terminaux et la session tmux déjà ouverts ne le voient pas, rouvrez-les avant d'appeler docker sans sudo",
            en: "%s just joined the %s group: the terminals and the tmux session already open do not see it, open them again before calling docker without sudo",
        },
    ),
    (
        "warn.php.memory_limit.normalised",
        Message {
            fr: "memory_limit %s écrit %s : PHP ne lit que K, M ou G, et aurait pris la valeur en octets",
            en: "memory_limit %s written as %s: PHP reads K, M or G alone, and would have taken the value in bytes",
        },
    ),
    (
        "warn.github.logout.failed",
        Message {
            fr: "gh n'a pas pu se déconnecter, %s a été retiré avec le token qu'il tenait : %s",
            en: "gh could not sign out, %s was removed with the token it held: %s",
        },
    ),
    ("engine.uninstall.foreign", Message { fr: "%s n'a pas été installé par Pupitre", en: "%s was not installed by Pupitre" }),
    (
        "engine.uninstall.foreign.fix",
        Message {
            fr: "Ce que vous avez installé vous-même se retire à la main ; installez %s depuis l'app pour que Pupitre le prenne en charge.",
            en: "What you installed yourself is removed by hand; install %s from the app for Pupitre to take it over.",
        },
    ),
    (
        "modules.download.checksum_mismatch",
        Message { fr: "le checksum SHA-256 de %s n'est pas celui publié : %s", en: "the SHA-256 of %s is not the published one: %s" },
    ),
    ("modules.download.checksum_missing", Message { fr: "sha256sum n'a rien dit de %s", en: "sha256sum said nothing of %s" }),
    ("modules.download.version_unreadable", Message { fr: "%s ne renvoie vers aucune version : %q", en: "%s points at no version: %q" }),
    (
        "modules.download.missing_after_extract",
        Message { fr: "%s est absent de %s après extraction", en: "%s is missing from %s after extraction" },
    ),
    (
        "modules.download.checksum_unpublished",
        Message { fr: "aucun checksum publié pour %s dans %s", en: "no published checksum for %s in %s" },
    ),
    (
        "apt.key.unpinned",
        Message {
            fr: "aucune empreinte épinglée pour la clé de dépôt %s : l'agent ne lui fait pas confiance",
            en: "no pinned fingerprint for the repository key at %s: the agent does not trust it",
        },
    ),
    ("apt.key.refused", Message { fr: "clé de dépôt refusée (%s) : %s", en: "repository key refused (%s): %s" }),
    (
        "apt.repository.dropped",
        Message {
            fr: "apt ne lit pas ce dépôt : %s est retiré avec sa clé, et les autres installations gardent un apt utilisable",
            en: "apt cannot read this repository: %s is taken back out with its key, so the other installs keep a working apt",
        },
    ),
    ("apt.key.empty", Message { fr: "le fichier ne contient aucune clé", en: "the file holds no key" }),
    ("apt.key.unexpected", Message { fr: "la clé %s n'est pas celle que l'éditeur publie", en: "key %s is not one the vendor publishes" }),
    ("modules.system.packages_refused", Message { fr: "paquets introuvables ou refusés : %s", en: "packages not found or refused: %s" }),
    (
        "modules.mise.missing_after_download",
        Message { fr: "mise absent de %s après le téléchargement", en: "mise missing from %s after the download" },
    ),
    (
        "modules.mise.tool_not_installed",
        Message { fr: "mise est revenu sans installer %s@%s", en: "mise returned without installing %s@%s" },
    ),
    (
        "modules.mise.version_unreadable",
        Message { fr: "mise.jdx.dev a répondu %q au lieu d'une version", en: "mise.jdx.dev answered %q instead of a version" },
    ),
    (
        "modules.php.composer_missing",
        Message { fr: "PHP est installé mais composer ne répond pas", en: "PHP is installed but composer does not answer" },
    ),
    (
        "modules.claude.version_unreadable",
        Message {
            fr: "downloads.claude.ai a répondu %q au lieu d'une version",
            en: "downloads.claude.ai answered %q instead of a version",
        },
    ),
    (
        "modules.claude.manifest_unreadable",
        Message { fr: "manifeste de Claude Code %s illisible : %s", en: "manifest of Claude Code %s unreadable: %s" },
    ),
    (
        "modules.claude.build_missing",
        Message { fr: "aucune version %s de Claude Code %s dans le manifeste", en: "no %s build of Claude Code %s in the manifest" },
    ),
    (
        "modules.claude.checksum_mismatch",
        Message {
            fr: "le checksum de Claude Code %s n'est pas celui du manifeste : %s",
            en: "checksum of Claude Code %s differs from the manifest: %s",
        },
    ),
    (
        "modules.claude.missing_after_install",
        Message { fr: "%s absent après l'installation de Claude Code %s", en: "%s missing after the install of Claude Code %s" },
    ),
    (
        "modules.cursor.version_unreadable",
        Message { fr: "cursor.com/install ne nomme aucune version de Cursor CLI", en: "cursor.com/install names no Cursor CLI version" },
    ),
    (
        "modules.cursor.missing_after_install",
        Message { fr: "cursor-agent %s est absent de %s après extraction", en: "cursor-agent %s is missing from %s after extraction" },
    ),
    (
        "modules.opencode.version_unreadable",
        Message { fr: "GitHub a répondu %q au lieu d'une version d'OpenCode", en: "GitHub answered %q instead of an OpenCode version" },
    ),
    ("modules.opencode.asset_missing", Message { fr: "aucun %s dans la version %s d'OpenCode", en: "no %s in OpenCode release %s" }),
    (
        "modules.opencode.missing_after_install",
        Message { fr: "opencode %s est absent de %s après extraction", en: "opencode %s is missing from %s after extraction" },
    ),
    ("modules.cloudflared.start_failed", Message { fr: "%s : %s", en: "%s: %s" }),
    (
        "modules.mongodb.user_refused",
        Message {
            fr: "création de l'utilisateur applicatif refusée : journalctl -u %s -n 40 · %s",
            en: "application user creation refused: journalctl -u %s -n 40 · %s",
        },
    ),
    (
        "modules.postgres.roles_refused",
        Message {
            fr: "création des rôles refusée : journalctl -u %s -n 40 · %s",
            en: "role creation refused: journalctl -u %s -n 40 · %s",
        },
    ),
    (
        "modules.mysql.accounts_refused",
        Message {
            fr: "création des comptes refusée : journalctl -u %s -n 40 · %s",
            en: "account creation refused: journalctl -u %s -n 40 · %s",
        },
    ),
    (
        "modules.zed.missing_after_download",
        Message {
            fr: "le serveur distant Zed %s est absent de %s après décompression",
            en: "the Zed remote server %s is missing from %s after decompression",
        },
    ),
    ("modules.zed.version_unreadable", Message { fr: "version de Zed illisible dans %q", en: "unreadable Zed version in %q" }),
    (
        "modules.jetbrains.missing_after_extract",
        Message { fr: "le backend %s est absent de %s après extraction", en: "the %s backend is missing from %s after extraction" },
    ),
    (
        "modules.jetbrains.index_unreadable",
        Message { fr: "index des versions JetBrains illisible pour %s", en: "unreadable JetBrains version index for %s" },
    ),
    (
        "modules.jetbrains.version_missing",
        Message { fr: "aucune version %s de %s pour cette machine", en: "no %s version of %s for this machine" },
    ),
    (
        "modules.vscode.cli_missing",
        Message { fr: "la commande code est absente de %s après extraction", en: "the code command is missing from %s after extraction" },
    ),
    (
        "modules.vscode.server_missing",
        Message {
            fr: "le serveur distant est absent de %s après extraction", en: "the remote server is missing from %s after extraction"
        },
    ),
    (
        "modules.vscode.no_server",
        Message {
            fr: "aucun serveur distant installé pour y poser les extensions",
            en: "no remote server installed to place the extensions",
        },
    ),
    ("modules.vscode.update_unreadable", Message { fr: "réponse illisible de %s", en: "unreadable answer from %s" }),
];
