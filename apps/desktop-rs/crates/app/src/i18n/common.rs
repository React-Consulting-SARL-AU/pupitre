pub struct Common {
    pub cancel: &'static str,
    pub retry: &'static str,
    pub hide: &'static str,
    pub decrease: &'static str,
    pub increase: &'static str,
    pub copy: &'static str,
    pub copied: &'static str,
    pub field_required: &'static str,
    pub tabs_previous: &'static str,
    pub tabs_next: &'static str,
}

pub(super) const EN: Common = Common {
    cancel: "Cancel",
    retry: "Retry",
    hide: "Hide",
    decrease: "Decrease — {label}",
    increase: "Increase — {label}",
    copy: "Copy — {label}",
    copied: "Copied",
    field_required: "Required field",
    tabs_previous: "Previous tabs",
    tabs_next: "Next tabs",
};

pub(super) const FR: Common = Common {
    cancel: "Annuler",
    retry: "Réessayer",
    hide: "Masquer",
    decrease: "Diminuer — {label}",
    increase: "Augmenter — {label}",
    copy: "Copier — {label}",
    copied: "Copié",
    field_required: "Champ obligatoire",
    tabs_previous: "Onglets précédents",
    tabs_next: "Onglets suivants",
};
