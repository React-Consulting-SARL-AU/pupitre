use super::Plural;

pub struct Ports {
    pub title: &'static str,
    pub reserved: &'static str,
    pub next_free: &'static str,
    pub filter: &'static str,
    pub unmatched: &'static str,
    pub empty: &'static str,
    pub empty_detail: &'static str,
    pub conflicts: Plural,
    pub held_by: &'static str,
    pub shares_with: &'static str,
    pub service: &'static str,
    pub route: &'static str,
    pub open: &'static str,
}

pub(super) const EN: Ports = Ports {
    title: "Ports",
    reserved: "Reserved ports",
    next_free: "Next free ports: {ports}",
    filter: "Port, project or process",
    unmatched: "No reserved port matches.",
    empty: "No port is reserved",
    empty_detail: "A project reserves its ports when you add it to this server.",
    conflicts: Plural {
        one: "{count} conflict",
        other: "{count} conflicts",
    },
    held_by: "In use by {name}",
    shares_with: "Also reserved by {name}",
    service: "Service",
    route: "route {label}",
    open: "Open {address}",
};

pub(super) const FR: Ports = Ports {
    title: "Ports",
    reserved: "Ports réservés",
    next_free: "Prochains ports libres : {ports}",
    filter: "Port, projet ou processus",
    unmatched: "Aucun port réservé ne correspond.",
    empty: "Aucun port n'est réservé",
    empty_detail: "Un projet réserve ses ports quand vous l'ajoutez à ce serveur.",
    conflicts: Plural {
        one: "{count} conflit",
        other: "{count} conflits",
    },
    held_by: "Occupé par {name}",
    shares_with: "Réservé aussi par {name}",
    service: "Service",
    route: "route {label}",
    open: "Ouvrir {address}",
};
