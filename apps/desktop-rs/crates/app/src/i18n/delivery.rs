/// The agent's delivery to a new server, where the app itself refuses.
pub struct Delivery {
    pub unpublished: &'static str,
    pub unpublished_fix: &'static str,
}

pub(super) const EN: Delivery = Delivery {
    unpublished: "The platform has no agent release published for this server yet.",
    unpublished_fix: "Try again in a few minutes; if it lasts, write to support.",
};

pub(super) const FR: Delivery = Delivery {
    unpublished: "La plateforme n'a encore publié aucune version de l'agent pour ce serveur.",
    unpublished_fix: "Réessayez dans quelques minutes ; si cela dure, écrivez au support.",
};
