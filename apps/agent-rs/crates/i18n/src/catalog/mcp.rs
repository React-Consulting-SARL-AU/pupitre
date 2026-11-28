use crate::Message;

pub(crate) static CATALOG: &[(&str, Message)] = &[
    ("mcp.line.tooLong", Message { fr: "message de plus de %d octets refusé", en: "message longer than %d bytes refused" }),
    ("mcp.parse", Message { fr: "message JSON illisible : %s", en: "unreadable JSON message: %s" }),
    (
        "mcp.request.invalid",
        Message { fr: "requête JSON-RPC 2.0 attendue, avec une méthode", en: "a JSON-RPC 2.0 request with a method is expected" },
    ),
    ("mcp.method.unknown", Message { fr: "méthode inconnue : %s", en: "unknown method: %s" }),
    ("mcp.params.invalid", Message { fr: "paramètres illisibles : %s", en: "unreadable parameters: %s" }),
    ("mcp.tool.unknown", Message { fr: "outil inconnu : %s", en: "unknown tool: %s" }),
    ("mcp.arguments.invalid", Message { fr: "arguments refusés : %s", en: "arguments refused: %s" }),
    ("mcp.project.unknown", Message { fr: "projet inconnu : %s", en: "unknown project: %s" }),
    ("mcp.project.unknown.fix", Message { fr: "Projets de ce serveur : %s.", en: "Projects on this server: %s." }),
    ("mcp.process.unknown", Message { fr: "processus %s inconnu dans le projet %s", en: "no process %s in project %s" }),
    ("mcp.process.unknown.fix", Message { fr: "Processus du projet : %s.", en: "The project's processes: %s." }),
];
