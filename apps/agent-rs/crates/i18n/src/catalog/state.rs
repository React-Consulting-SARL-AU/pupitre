use crate::Message;

pub(crate) static CATALOG: &[(&str, Message)] = &[
    ("state.agent.unknown", Message { fr: "agent inconnu : %s", en: "unknown agent: %s" }),
    ("state.agent.unknown.fix", Message { fr: "Les agents sont %s.", en: "The agents are %s." }),
    ("state.clone.failed", Message { fr: "le clonage de %s a échoué", en: "cloning %s failed" }),
    (
        "state.repo.unreadable.fix",
        Message {
            fr: "Vérifiez que la machine a le droit de lire ce dépôt : ssh -T git@github.com.",
            en: "Check that the machine may read this repository: ssh -T git@github.com.",
        },
    ),
    ("state.git.said", Message { fr: "git répond : %s", en: "git says: %s" }),
    ("state.checkout.failed", Message { fr: "%s : le passage sur %s a échoué", en: "%s: switching to %s failed" }),
    (
        "state.git.read.fix",
        Message { fr: "Ouvrez un terminal sur %s et lisez ce que git répond.", en: "Open a terminal on %s and read what git answers." },
    ),
    ("state.project.clone.failed", Message { fr: "%s : le clonage de %s a échoué", en: "%s: cloning %s failed" }),
    ("state.pull.failed", Message { fr: "%s : le pull a échoué dans %s", en: "%s: the pull failed in %s" }),
    (
        "state.project.repo.other",
        Message { fr: "%s : le dossier tient déjà un autre dépôt, %s", en: "%s: the folder already holds another repository, %s" },
    ),
    (
        "state.project.repo.other.fix",
        Message {
            fr: "Videz %s, ou déclarez le projet dans un autre dossier ; il attend %s.",
            en: "Empty %s, or declare the project in another folder; it expects %s.",
        },
    ),
    ("state.project.notInGit", Message { fr: "%s n'est pas dans un dépôt git", en: "%s is not in a git repository" }),
    ("state.project.runtime.unknown", Message { fr: "%s n'est pas un runtime du catalogue", en: "%s is not a runtime of the catalogue" }),
    ("state.project.runtime.unknown.fix", Message { fr: "Nommez l'un de %s.", en: "Name one of %s." }),
    (
        "state.project.runtime.missing",
        Message { fr: "%s %s n'est pas installé sur ce serveur", en: "%s %s is not installed on this server" },
    ),
    (
        "state.project.runtime.missing.fix",
        Message {
            fr: "Cochez la version %s dans le service %s et appliquez, puis revenez au projet.",
            en: "Check version %s in the %s service and apply, then come back to the project.",
        },
    ),
    (
        "state.project.sync.fix",
        Message { fr: "Récupérez les sources avec project.sync %s.", en: "Fetch the sources with project.sync %s." },
    ),
    ("state.process.kill.failed", Message { fr: "impossible d'arrêter %s", en: "%s could not be stopped" }),
    (
        "state.process.kill.failed.fix",
        Message {
            fr: "Regardez s'il s'est terminé seul avec processes.list.",
            en: "Check with processes.list whether it ended on its own.",
        },
    ),
    ("state.pid.refused", Message { fr: "pid refusé : %s", en: "pid refused: %s" }),
    (
        "state.process.unknown",
        Message { fr: "le processus %s n'existe pas dans le projet %s", en: "process %s does not exist in project %s" },
    ),
    (
        "state.process.unknown.fix",
        Message {
            fr: "Nommez un processus que le projet déclare : ils sont listés par project.list.",
            en: "Name a process the project declares: project.list lists them.",
        },
    ),
    (
        "state.project.dir.busy",
        Message { fr: "%s : le dossier %s existe déjà et n'est pas vide", en: "%s: the folder %s already exists and is not empty" },
    ),
    (
        "state.project.dir.busy.fix",
        Message {
            fr: "Videz ce dossier ou choisissez-en un autre : %s sera cloné dedans.",
            en: "Empty that folder or choose another one: %s will be cloned into it.",
        },
    ),
    ("state.project.dir.missing", Message { fr: "%s : le dossier %s est absent", en: "%s: the folder %s is missing" }),
    (
        "state.port.held",
        Message { fr: "%s ne démarre pas : son port %d est tenu par %s", en: "%s does not start: its port %d is held by %s" },
    ),
    (
        "state.port.held.fix",
        Message {
            fr: "Arrêtez %s, ou donnez à %s un port libre, par exemple %d.", en: "Stop %s, or give %s a free port, for example %d."
        },
    ),
    ("state.project.install.failed", Message { fr: "%s : %s a échoué", en: "%s: %s failed" }),
    (
        "state.project.busy",
        Message {
            fr: "une installation, une synchronisation ou un pull tourne déjà sur cette machine",
            en: "an install, a sync or a pull is already running on this machine",
        },
    ),
    (
        "state.project.busy.fix",
        Message {
            fr: "laissez-la finir, puis relancez : deux exécutions dans les mêmes dossiers se corrompent l'une l'autre",
            en: "let it finish, then run yours again: two runs in the same directories corrupt each other",
        },
    ),
    (
        "state.debug.service",
        Message {
            fr: "%s est un service : systemd le tient, pas une fenêtre tmux",
            en: "%s is a service: systemd holds it, not a tmux window",
        },
    ),
    (
        "state.debug.service.fix",
        Message {
            fr: "Déboguer ne vaut que pour un projet lancé par la stack.",
            en: "Debugging only applies to a project the stack starts.",
        },
    ),
    ("state.attach.service.fix", Message { fr: "Son journal se lit avec service.logs.", en: "Its journal is read with service.logs." }),
    ("state.debug.undeclared", Message { fr: "%s n'expose aucun port de débogage", en: "%s exposes no debug port" }),
    (
        "state.debug.undeclared.fix",
        Message { fr: "Déclarez-le dans /etc/pupitre/env : %s=\"%s:5005\".", en: "Declare it in /etc/pupitre/env: %s=\"%s:5005\"." },
    ),
    (
        "state.project.install.failed.fix",
        Message {
            fr: "Ouvrez les logs du projet, ou corrigez la colonne install du registre.",
            en: "Open the project's journal, or fix the install column of the registry.",
        },
    ),
    ("state.service.unknown", Message { fr: "service inconnu : %s", en: "unknown service: %s" }),
    (
        "state.service.unknown.fix",
        Message {
            fr: "Appelez catalog pour la liste des modules de ce serveur.",
            en: "Call catalog for the list of this server's modules.",
        },
    ),
    (
        "state.service.noUnit",
        Message {
            fr: "%s ne tient aucun service : rien à démarrer, arrêter ou lire",
            en: "%s holds no service: nothing to start, stop or read",
        },
    ),
    (
        "state.service.noUnit.fix",
        Message {
            fr: "Seuls les modules qui déclarent une unité dans service.status répondent à ces commandes.",
            en: "Only the modules that declare a unit in service.status answer these commands.",
        },
    ),
    ("state.service.refused", Message { fr: "%s : systemd a refusé l'action : %s", en: "%s: systemd refused the action: %s" }),
    (
        "state.service.refused.fix",
        Message { fr: "Lisez service.logs %s pour ce que l'unité a dit.", en: "Read service.logs %s for what the unit said." },
    ),
    (
        "state.service.journal.unreadable",
        Message { fr: "%s : les logs de l'unité sont illisibles : %s", en: "%s: the unit's journal cannot be read: %s" },
    ),
    ("state.secret.foreign", Message { fr: "la clé %s n'appartient pas à %s", en: "the key %s does not belong to %s" }),
    (
        "state.secret.foreign.fix",
        Message {
            fr: "Appelez service.status %s pour la liste de ses identifiants.",
            en: "Call service.status %s for the list of its credentials.",
        },
    ),
    ("state.secret.missing", Message { fr: "aucune valeur enregistrée pour %s", en: "no value stored for %s" }),
    (
        "state.secret.missing.fix",
        Message {
            fr: "Enregistrez la valeur avec secrets.set, ou réinstallez %s.",
            en: "Store the value with secrets.set, or reinstall %s.",
        },
    ),
    ("state.reboot.refused", Message { fr: "le redémarrage a été refusé", en: "the restart was refused" }),
    (
        "state.reboot.refused.fix",
        Message { fr: "Connectez-vous en SSH et lancez sudo systemctl reboot.", en: "Sign in over SSH and run sudo systemctl reboot." },
    ),
    ("state.path.unreadable", Message { fr: "chemin illisible", en: "the path cannot be read" }),
    (
        "state.path.unreadable.fix",
        Message { fr: "Donnez un chemin relatif à la racine des projets.", en: "Give a path relative to the projects root." },
    ),
    ("state.path.absolute", Message { fr: "chemin absolu refusé : %s", en: "absolute path refused: %s" }),
    (
        "state.path.absolute.fix",
        Message {
            fr: "Donnez un chemin relatif à la racine des projets, par exemple flyleaf/api.",
            en: "Give a path relative to the projects root, for example flyleaf/api.",
        },
    ),
    ("state.path.outside", Message { fr: "chemin hors de la racine des projets : %s", en: "the path leaves the projects root: %s" }),
    (
        "state.path.outside.fix",
        Message { fr: "Restez sous la racine des projets, sans « .. ».", en: r#"Stay under the projects root, without ".."."# },
    ),
    (
        "state.detect.bothSources",
        Message {
            fr: "repo et dir ensemble : la détection lit une source, pas deux",
            en: "repo and dir together: detection reads one source, not two",
        },
    ),
    ("state.detect.noSource", Message { fr: "ni repo ni dir", en: "neither repo nor dir" }),
    (
        "state.detect.source.fix",
        Message {
            fr: "Donnez le dépôt à cloner, ou le dossier déjà présent sur le serveur.",
            en: "Give the repository to clone, or the folder already on the server.",
        },
    ),
    ("state.dir.outside", Message { fr: "dossier hors de la racine des projets : %s", en: "the folder is outside the projects root: %s" }),
    (
        "state.dir.outside.fix",
        Message {
            fr: "Donnez un chemin relatif à la racine des projets, sans « .. ».",
            en: r#"Give a path relative to the projects root, without ".."."#,
        },
    ),
    ("state.dir.absent", Message { fr: "dossier absent : %s", en: "folder missing: %s" }),
    (
        "state.dir.absent.fix",
        Message {
            fr: "Vérifiez le chemin avec completions, ou donnez le dépôt à cloner.",
            en: "Check the path with completions, or give the repository to clone.",
        },
    ),
    ("state.repo.invalid", Message { fr: "dépôt invalide : %s", en: "invalid repository: %s" }),
    (
        "state.repo.invalid.fix",
        Message { fr: "Donnez une adresse de dépôt, pas une option de git.", en: "Give a repository address, not a git option." },
    ),
    ("state.branch.invalid", Message { fr: "nom de branche invalide : %s", en: "invalid branch name: %s" }),
    (
        "state.branch.invalid.fix",
        Message { fr: "Lettres, chiffres, point, tiret, tiret bas et slash.", en: "Letters, digits, dot, dash, underscore and slash." },
    ),
    ("state.tree.dirty", Message { fr: "%s a des modifications non commitées", en: "%s has uncommitted changes" }),
    (
        "state.tree.dirty.fix",
        Message {
            fr: "Commitez-les, mettez-les de côté avec git stash, ou annulez-les avant de changer de branche.",
            en: "Commit them, set them aside with git stash, or drop them before switching branch.",
        },
    ),
    ("state.remote.unreachable", Message { fr: "dépôt distant inaccessible", en: "the remote repository cannot be reached" }),
    ("state.repo.root.missing", Message { fr: "dossier du dépôt introuvable", en: "the repository folder cannot be found" }),
    (
        "state.diff.path.refused",
        Message { fr: "ce nom de fichier ne peut pas être transmis à git", en: "this file name cannot be passed to git" },
    ),
    (
        "state.diff.truncated",
        Message {
            fr: "patch tronqué — ouvrez-le dans un terminal pour le lire en entier",
            en: "the patch is truncated — open it in a terminal to read it in full",
        },
    ),
    (
        "state.pid.refused.fix",
        Message { fr: "Donnez le pid d'une ligne de processes.list.", en: "Give the pid of a row of processes.list." },
    ),
    (
        "state.pid.gone.fix",
        Message { fr: "Rafraîchissez la liste : ce processus n'existe plus.", en: "Refresh the list: this process no longer exists." },
    ),
    ("state.pid.foreign", Message { fr: "%s appartient à %s", en: "%s belongs to %s" }),
    (
        "state.pid.foreign.fix",
        Message {
            fr: "Seuls les processus de %s peuvent être arrêtés depuis Pupitre.",
            en: "Only the processes of %s can be stopped from Pupitre.",
        },
    ),
    ("state.pid.carrier", Message { fr: "%s porte la session", en: "%s carries the session" }),
    (
        "state.pid.carrier.fix",
        Message {
            fr: "Arrêtez le projet avec project.down, ou fermez le terminal.",
            en: "Stop the project with project.down, or close the terminal.",
        },
    ),
    ("state.pid.ancestor", Message { fr: "%s est un parent de l'agent", en: "%s is a parent of the agent" }),
    (
        "state.pid.ancestor.fix",
        Message {
            fr: "L'arrêter couperait le canal par lequel l'ordre est arrivé.",
            en: "Stopping it would cut the channel the order arrived through.",
        },
    ),
    (
        "state.doctor.tool.fix",
        Message {
            fr: "Installez le module qui fournit %s, la liste vient de catalog.",
            en: "Install the module that provides %s, the list comes from catalog.",
        },
    ),
    ("state.doctor.service.fix", Message { fr: "Lisez son état avec service.status %s.", en: "Read its state with service.status %s." }),
    ("state.doctor.session", Message { fr: "session tmux « %s »", en: r#"tmux session "%s""# }),
    (
        "state.doctor.session.fix",
        Message {
            fr: "Elle naît au premier project.up : aucun projet n'a encore démarré.",
            en: "It is born on the first project.up: no project has started yet.",
        },
    ),
    ("state.diag.license", Message { fr: "licence : %s", en: "licence: %s" }),
    // One key for the whole line: labels, units and word order differ between the two languages.
    (
        "state.diag.machine",
        Message {
            fr: "charge %.2f %.2f %.2f · mémoire %d/%d Mo · disque %.0f/%.0f Go · démarrée depuis %s",
            en: "load %.2f %.2f %.2f · memory %d/%d MB · disk %.0f/%.0f GB · up for %s",
        },
    ),
    ("state.diag.megabytes", Message { fr: "Mo", en: "MB" }),
    ("state.diag.services", Message { fr: "services", en: "services" }),
    ("state.diag.projects", Message { fr: "projets", en: "projects" }),
    ("state.diag.sessions", Message { fr: "sessions", en: "sessions" }),
    ("state.diag.doctor", Message { fr: "doctor", en: "doctor" }),
    ("state.project.dir.file", Message { fr: "%s : %s est un fichier, pas un dossier", en: "%s: %s is a file, not a folder" }),
    (
        "state.project.dir.file.fix",
        Message { fr: "Déplacez ce fichier, ou déclarez un autre dossier.", en: "Move that file away, or declare another folder." },
    ),
    (
        "state.project.warning.hosts",
        Message { fr: "/etc/hosts n'a pas pu être mis à jour : %s", en: "/etc/hosts could not be updated: %s" },
    ),
    (
        "state.project.warning.dir",
        Message { fr: "un dossier du projet n'a pas pu être créé : %s", en: "a folder of the project could not be created: %s" },
    ),
    (
        "state.project.warning.taken",
        Message {
            fr: "le port %d est encore pris par %s (pid %d), que l'arrêt du projet n'a pas terminé",
            en: "port %d is still taken by %s (pid %d), which stopping the project did not end",
        },
    ),
    (
        "state.project.warning.takenUnknown",
        Message {
            fr: "le port %d est encore pris par un programme que Pupitre ne peut pas nommer",
            en: "port %d is still taken by a program Pupitre cannot name",
        },
    ),
    (
        "state.project.warning.port",
        Message {
            fr: "le port %d de %s est tenu en ce moment par %s, qui l'empêchera de démarrer ; %d est libre",
            en: "port %d of %s is held right now by %s, which will keep it from starting; %d is free",
        },
    ),
    (
        "state.project.warning.pin",
        Message {
            fr: "les versions épinglées des runtimes n'ont pas pu être écrites : %s",
            en: "the runtime pin could not be written: %s",
        },
    ),
    (
        "state.project.warning.origin",
        Message {
            fr: "le clone suit encore son ancien dépôt, git a refusé de changer origin : %s",
            en: "the clone still follows its old repository, git refused to change origin: %s",
        },
    ),
    (
        "state.project.warning.worktrees",
        Message {
            fr: "le projet est déplacé, mais git n'a pas pu suivre ses arbres de travail (worktrees) : %s",
            en: "the project moved, but git could not follow its worktrees: %s",
        },
    ),
    (
        "state.project.warning.trust",
        Message {
            fr: "le projet est déplacé, mais mise refuse encore ses versions épinglées dans le nouveau dossier : %s",
            en: "the project moved, but mise still refuses its pinned versions in the new folder: %s",
        },
    ),
    (
        "state.project.warning.service",
        Message {
            fr: "%s tourne sous systemd : son unité désigne encore l'ancien dossier, à remplacer par %s",
            en: "%s runs under systemd: its unit still names the old folder, to replace with %s",
        },
    ),
    (
        "state.project.move.part",
        Message {
            fr: "le dossier de %s fait partie du dépôt cloné dans %s",
            en: "the folder of %s is part of the repository cloned in %s",
        },
    ),
    (
        "state.project.move.part.fix",
        Message {
            fr: "Le sortir de ce dépôt casserait ses fichiers suivis par Git : laissez-le où il est.",
            en: "Taking it out would break the files Git tracks there: leave it where it is.",
        },
    ),
    (
        "state.project.move.repository",
        Message { fr: "%s est à l'intérieur du dépôt cloné dans %s", en: "%s is inside the repository cloned in %s" },
    ),
    (
        "state.project.move.repository.fix",
        Message { fr: "Choisissez un dossier qui n'est pas dans un dépôt.", en: "Choose a folder that is not inside a repository." },
    ),
    (
        "state.project.move.taken.fix",
        Message { fr: "Videz ce dossier ou choisissez-en un autre.", en: "Empty that folder or choose another one." },
    ),
    ("state.project.move.failed", Message { fr: "%s n'a pas pu être déplacé vers %s : %s", en: "%s could not be moved to %s: %s" }),
    (
        "state.project.move.failed.fix",
        Message { fr: "Le projet reste dans %s, rien n'a changé.", en: "The project stays in %s, nothing changed." },
    ),
    ("state.project.warning.stop", Message { fr: "%s n'a pas pu être arrêté : %s", en: "%s could not be stopped: %s" }),
    (
        "state.project.warning.start",
        Message {
            fr: "%s n'a pas pu démarrer sur sa nouvelle commande et reste arrêté : %s",
            en: "%s could not start on its new command and is left stopped: %s",
        },
    ),
    (
        "state.project.warning.restart",
        Message {
            fr: "%s n'a pas pu redémarrer dans son nouveau dossier et reste arrêté : %s",
            en: "%s could not start again in its new folder and is left stopped: %s",
        },
    ),
    (
        "state.registry.busy",
        Message { fr: "le registre des projets est tenu par une autre commande", en: "the project registry is held by another command" },
    ),
    ("state.registry.busy.fix", Message { fr: "Réessayez dans un instant.", en: "Try again in a moment." }),
];
