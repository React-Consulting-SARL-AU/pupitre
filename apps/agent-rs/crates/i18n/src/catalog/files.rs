use crate::Message;

pub(crate) static CATALOG: &[(&str, Message)] = &[
    ("files.path.unreadable", Message { fr: "chemin illisible", en: "the path cannot be read" }),
    (
        "files.path.unreadable.fix",
        Message {
            fr: "Donnez un chemin relatif au dossier de travail, sans retour à la ligne ni octet nul.",
            en: "Give a path relative to the work folder, with no line break and no null byte.",
        },
    ),
    ("files.path.absolute", Message { fr: "chemin absolu refusé : %s", en: "absolute path refused: %s" }),
    (
        "files.path.absolute.fix",
        Message {
            fr: "Donnez un chemin relatif au dossier de travail, par exemple projects/flyleaf/api.",
            en: "Give a path relative to the work folder, for example projects/flyleaf/api.",
        },
    ),
    ("files.path.outside", Message { fr: "chemin hors du dossier de travail : %s", en: "the path leaves the work folder: %s" }),
    (
        "files.path.outside.fix",
        Message {
            fr: "Restez sous le dossier de travail, sans « .. » et sans lien qui en sort.",
            en: r#"Stay under the work folder, without ".." and without a link that leaves it."#,
        },
    ),
    ("files.missing", Message { fr: "introuvable : %s", en: "not found: %s" }),
    (
        "files.missing.fix",
        Message {
            fr: "Listez le dossier parent avec fs.list et reprenez le chemin d'une de ses entrées.",
            en: "List the parent folder with fs.list and take the path of one of its entries.",
        },
    ),
    ("files.notFolder", Message { fr: "ce n'est pas un dossier : %s", en: "this is not a folder: %s" }),
    (
        "files.notFolder.fix",
        Message {
            fr: "Lisez ce chemin avec fs.read, ou listez le dossier qui le contient.",
            en: "Read this path with fs.read, or list the folder that holds it.",
        },
    ),
    ("files.notFile", Message { fr: "ce n'est pas un fichier : %s", en: "this is not a file: %s" }),
    ("files.notFile.fix", Message { fr: "Listez ce chemin avec fs.list.", en: "List this path with fs.list." }),
    (
        "files.tooLarge",
        Message { fr: "fichier trop lourd : %d octets pour un maximum de %d", en: "the file is too heavy: %d bytes for a maximum of %d" },
    ),
    (
        "files.tooLarge.fix",
        Message {
            fr: "Téléchargez ce fichier au lieu de le lire : le canal porte ce qui s'affiche, pas un transfert.",
            en: "Download this file instead of reading it: the channel carries what is shown, not a transfer.",
        },
    ),
    ("files.unsupported", Message { fr: "type de fichier non pris en charge : %s", en: "unsupported file type: %s" }),
    (
        "files.unsupported.fix",
        Message {
            fr: "Téléchargez ce fichier : la lecture ne rend que du texte et des images png, jpeg, gif, webp, avif ou svg.",
            en: "Download this file: a read carries text and png, jpeg, gif, webp, avif or svg images only.",
        },
    ),
    ("files.unreadable", Message { fr: "fichier illisible : %s", en: "the file cannot be read: %s" }),
    (
        "files.special",
        Message {
            fr: "%s est un tube, une socket ou un périphérique, pas un fichier : il ne se lit pas",
            en: "%s is a pipe, a socket or a device, not a file: it cannot be read",
        },
    ),
    (
        "files.write.tooLarge",
        Message {
            fr: "écriture trop lourde : %d octets pour un maximum de %d",
            en: "the write is too heavy: %d bytes for a maximum of %d",
        },
    ),
    (
        "files.write.tooLarge.fix",
        Message {
            fr: "Déposez ce fichier autrement : le canal n'est pas un transfert.",
            en: "Put this file there another way: the channel is not a transfer.",
        },
    ),
    (
        "files.write.content",
        Message { fr: "contenu illisible : du base64 est attendu", en: "the content cannot be read: base64 is expected" },
    ),
    (
        "files.write.content.fix",
        Message { fr: "Encodez le contenu en base64, sans retour à la ligne.", en: "Encode the content as base64, with no line break." },
    ),
    ("files.write.changed", Message { fr: "%s a changé depuis la lecture", en: "%s has changed since it was read" }),
    (
        "files.write.changed.fix",
        Message {
            fr: "Relisez le fichier avec fs.read, reportez-y vos modifications, puis réécrivez avec la nouvelle empreinte.",
            en: "Read the file again with fs.read, carry your changes over, then write with the new digest.",
        },
    ),
    ("files.write.exists", Message { fr: "%s existe déjà", en: "%s already exists" }),
    (
        "files.write.exists.fix",
        Message {
            fr: "Lisez le fichier avec fs.read et accompagnez l'écriture de son empreinte sha256.",
            en: "Read the file with fs.read and give the write its sha256 digest.",
        },
    ),
    ("files.write.failed", Message { fr: "écriture refusée par la machine : %s", en: "the machine refused the write: %s" }),
    ("files.mkdir.taken", Message { fr: "un fichier porte déjà ce nom : %s", en: "a file already carries this name: %s" }),
    ("files.mkdir.taken.fix", Message { fr: "Choisissez un autre nom de dossier.", en: "Choose another folder name." }),
    ("files.mkdir.failed", Message { fr: "dossier non créé : %s", en: "the folder was not created: %s" }),
    ("files.rename.taken", Message { fr: "%s existe déjà", en: "%s already exists" }),
    (
        "files.rename.taken.fix",
        Message {
            fr: "Choisissez une destination libre, ou supprimez d'abord celle-ci.",
            en: "Choose a free destination, or delete that one first.",
        },
    ),
    ("files.rename.failed", Message { fr: "déplacement refusé par la machine : %s", en: "the machine refused the move: %s" }),
    (
        "files.remove.notEmpty",
        Message { fr: "dossier non vide : %s contient %d entrées", en: "the folder is not empty: %s holds %d entries" },
    ),
    (
        "files.remove.notEmpty.many",
        Message { fr: "dossier non vide : %s contient plus de %d entrées", en: "the folder is not empty: %s holds more than %d entries" },
    ),
    (
        "files.remove.notEmpty.fix",
        Message {
            fr: "Rappelez fs.remove avec recursive: true pour supprimer le dossier et ce qu'il contient.",
            en: "Call fs.remove again with recursive: true to delete the folder and what it holds.",
        },
    ),
    ("files.remove.failed", Message { fr: "suppression refusée par la machine : %s", en: "the machine refused the deletion: %s" }),
];
