pub struct Ui {
    pub journal_up: &'static str,
    pub journal_restart: &'static str,
    pub journal_down: &'static str,
    pub scroll_to_bottom: &'static str,
    pub agent_working: &'static str,
    pub agent_attention: &'static str,
    pub agent_idle: &'static str,
    pub agent_asleep: &'static str,
    pub agent_finished: &'static str,
}

pub(super) const EN: Ui = Ui {
    journal_up: "Process started at {time}",
    journal_restart: "Process restarted at {time}",
    journal_down: "Process stopped at {time}",
    scroll_to_bottom: "Back to the bottom",
    agent_working: "working",
    agent_attention: "waiting for your reply",
    agent_idle: "idle",
    agent_asleep: "idle for a while",
    agent_finished: "session ended",
};

pub(super) const FR: Ui = Ui {
    journal_up: "Processus démarré à {time}",
    journal_restart: "Processus redémarré à {time}",
    journal_down: "Processus arrêté à {time}",
    scroll_to_bottom: "Revenir en bas",
    agent_working: "au travail",
    agent_attention: "attend votre réponse",
    agent_idle: "au repos",
    agent_asleep: "au repos depuis un moment",
    agent_finished: "session terminée",
};
