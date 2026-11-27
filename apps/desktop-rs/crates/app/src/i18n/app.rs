pub struct AppWords {
    pub terminals_title: &'static str,
    pub terminals_empty_title: &'static str,
    pub terminals_empty_action: &'static str,
}

pub(super) const EN: AppWords = AppWords {
    terminals_title: "Terminals",
    terminals_empty_title: "No terminal open",
    terminals_empty_action: "Open a terminal",
};

pub(super) const FR: AppWords = AppWords {
    terminals_title: "Terminaux",
    terminals_empty_title: "Aucun terminal ouvert",
    terminals_empty_action: "Ouvrir un terminal",
};
