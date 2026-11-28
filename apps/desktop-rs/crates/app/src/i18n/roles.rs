pub struct Roles {
    pub owner: &'static str,
    pub admin: &'static str,
    pub member: &'static str,
}

impl Roles {
    /// A role the platform names but this version does not is shown as it came.
    pub fn named<'a>(&self, role: &'a str) -> &'a str {
        match role {
            "owner" => self.owner,
            "admin" => self.admin,
            "member" => self.member,
            other => other,
        }
    }
}

pub(super) const EN: Roles = Roles {
    owner: "Owner",
    admin: "Administrator",
    member: "Member",
};

pub(super) const FR: Roles = Roles {
    owner: "Propriétaire",
    admin: "Administrateur",
    member: "Membre",
};
