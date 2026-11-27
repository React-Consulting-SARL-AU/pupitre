use super::Plural;

pub struct Activity {
    pub title: &'static str,
    pub weighs: &'static str,
    pub sessions_title: &'static str,
    pub processes_empty: &'static str,
    pub process_question: &'static str,
    pub process_force_question: &'static str,
    pub force: &'static str,
    pub kind_agent: &'static str,
    pub kind_ide: &'static str,
    pub kind_shell: &'static str,
    pub sessions_empty: &'static str,
    pub session: Plural,
    pub session_question: &'static str,
    pub stop: &'static str,
    pub clean_question: &'static str,
    pub clean_action: &'static str,
}

pub(super) const EN: Activity = Activity {
    title: "Processes and sessions",
    weighs: "What weighs",
    sessions_title: "Background sessions",
    processes_empty: "No notable process",
    process_question: "Stop {command} (process {pid})? The process is asked to close cleanly; what it has not saved is lost.",
    process_force_question: "{command} (process {pid}) ignored the stop: forcing ends it at once, and nothing it held is saved.",
    force: "Force stop",
    kind_agent: "agent",
    kind_ide: "remote editor",
    kind_shell: "shell",
    sessions_empty: "No background session",
    session: Plural {
        one: "{count} session",
        other: "{count} sessions",
    },
    session_question: "Stop the session {command} ({pid})? What runs in it ends, with no way back.",
    stop: "Stop",
    clean_question: "Sessions idle for a long time are stopped along with what runs in them, with no way back.",
    clean_action: "Stop idle sessions",
};

pub(super) const FR: Activity = Activity {
    title: "Processus et sessions",
    weighs: "Ce qui pèse",
    sessions_title: "Sessions en arrière-plan",
    processes_empty: "Aucun processus notable",
    process_question: "Arrêter {command} (processus {pid}) ? Le processus est prié de se fermer proprement ; ce qu'il n'a pas enregistré est perdu.",
    process_force_question: "{command} (processus {pid}) a ignoré l'arrêt : forcer le termine sur-le-champ, et rien de ce qu'il tenait n'est sauvé.",
    force: "Forcer l'arrêt",
    kind_agent: "agent",
    kind_ide: "éditeur distant",
    kind_shell: "shell",
    sessions_empty: "Aucune session en arrière-plan",
    session: Plural {
        one: "{count} session",
        other: "{count} sessions",
    },
    session_question: "Arrêter la session {command} ({pid}) ? Ce qui y tourne s'arrête, sans retour possible.",
    stop: "Arrêter",
    clean_question: "Les sessions inactives depuis longtemps sont arrêtées avec ce qui y tourne, sans retour possible.",
    clean_action: "Arrêter les sessions inactives",
};
