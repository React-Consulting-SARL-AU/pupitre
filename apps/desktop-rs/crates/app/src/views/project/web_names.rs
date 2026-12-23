use std::sync::Arc;

use agent_client::{AgentClient, Call};
use contract::Project;
use contract::naming::{Naming, WebNames, valid_affix};
use contract::schema::{PROJECT_NAMING_CAPABILITY, ProjectNaming};
use serde_json::json;

use crate::views::project::ports::PortRow;

const EXPOSURES: [&str; 2] = ["exposure.cloudflare", "exposure.caddy"];

/// The domain a server publishes and the affixes it puts around the names under it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerNames {
    pub domain: String,
    /// None for an agent that predates the affixes: nothing about them is shown or sent.
    pub naming: Option<Naming>,
}

/// None when the server says nothing: the names then read as they always did, without their domain.
pub async fn read_server_names(client: &Arc<AgentClient>, server: &str) -> Option<ServerNames> {
    for module in EXPOSURES {
        let answer = client
            .request(
                server,
                "module.config",
                Some(json!({ "id": module })),
                Call::new(),
            )
            .await
            .ok();
        let Some(values) = answer
            .map(|answer| answer["values"].clone())
            .filter(|values| values["domain"].as_str().is_some_and(|it| !it.is_empty()))
        else {
            continue;
        };
        let text = |key: &str| values[key].as_str().unwrap_or_default().to_owned();
        let reads = client
            .session(server)
            .is_some_and(|hello| hello.allows(PROJECT_NAMING_CAPABILITY));

        return Some(ServerNames {
            domain: text("domain"),
            naming: reads.then(|| Naming::new(&text("name_prefix"), &text("name_suffix"))),
        });
    }

    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Affix {
    Prefix,
    Suffix,
}

impl Affix {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Prefix => "prefix",
            Self::Suffix => "suffix",
        }
    }
}

/// A project's own affixes as they are typed; an empty one follows the server's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypedNaming {
    pub prefix: String,
    pub suffix: String,
}

impl TypedNaming {
    pub fn of(project: &Project) -> Self {
        let naming = Naming::of(project.naming.as_ref());

        Self {
            prefix: naming.prefix,
            suffix: naming.suffix,
        }
    }

    pub fn set(&mut self, affix: Affix, value: String) {
        match affix {
            Affix::Prefix => self.prefix = value,
            Affix::Suffix => self.suffix = value,
        }
    }

    pub fn naming(&self) -> Naming {
        Naming::new(&self.prefix, &self.suffix)
    }

    pub fn refused(&self) -> bool {
        !valid_affix(&self.prefix) || !valid_affix(&self.suffix)
    }

    /// What travels with a new project: nothing when it follows the server for both.
    pub fn sent(&self) -> Option<ProjectNaming> {
        let naming = self.naming();

        (!naming.is_empty()).then(|| ProjectNaming::from(&naming))
    }
}

/// How the agent will name what a form holds.
pub fn web_names(server: Option<&ServerNames>, own: &TypedNaming) -> WebNames {
    let Some(server) = server else {
        return WebNames::default();
    };
    let own = if own.refused() {
        Naming::default()
    } else {
        own.naming()
    };

    WebNames {
        domain: server.domain.clone(),
        naming: server
            .naming
            .as_ref()
            .map(|naming| own.or(naming))
            .unwrap_or_default(),
        previous: None,
    }
}

/// The whole address a row ends up with, none when the affixes make it longer than a name can be.
pub fn address(names: &WebNames, row: &PortRow) -> Option<String> {
    let web = row.web.trim();

    if row.whole {
        names.renamed(web)
    } else {
        names.composed(web)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::project::ports::first_row;

    fn names(suffix: &str) -> WebNames {
        WebNames {
            domain: "example.org".into(),
            naming: Naming::new("", suffix),
            previous: None,
        }
    }

    fn row(web: &str, whole: bool) -> PortRow {
        PortRow {
            web: web.into(),
            whole,
            ..first_row(3000, true)
        }
    }

    #[test]
    fn a_typed_name_reads_whole_and_an_affix_already_there_is_not_doubled() {
        let names = names("dev");

        for typed in ["shop", "shop-dev"] {
            assert_eq!(
                address(&names, &row(typed, false)).as_deref(),
                Some("shop-dev.example.org")
            );
        }

        assert_eq!(
            address(&names, &row("old.example.org", true)).as_deref(),
            Some("old.example.org"),
            "a stored name stays while the affixes do"
        );
        assert_eq!(address(&names, &row(&"a".repeat(62), false)), None);
    }

    #[test]
    fn new_affixes_take_the_previous_ones_off_every_name_under_the_domain() {
        let names = WebNames {
            previous: Some(Naming::new("", "dev")),
            ..names("qa")
        };

        assert_eq!(
            address(&names, &row("shop-dev.example.org", true)).as_deref(),
            Some("shop-qa.example.org")
        );
        assert_eq!(
            address(&names, &row("shop.other.org", true)).as_deref(),
            Some("shop.other.org")
        );
        assert_eq!(
            address(&names, &row("shop-dev", false)).as_deref(),
            Some("shop-qa.example.org")
        );
    }

    #[test]
    fn a_proposal_only_avoids_the_names_it_would_reach() {
        let held = [
            "shop.example.org".to_owned(),
            "api-dev.example.org".to_owned(),
        ];

        assert_eq!(names("dev").taken(&held), ["api"]);
        assert_eq!(names("").taken(&held), ["shop", "api-dev"]);
        assert_eq!(WebNames::default().taken(&held), ["shop", "api-dev"]);
    }

    #[test]
    fn an_affix_left_empty_or_refused_follows_the_server() {
        let server = ServerNames {
            domain: "example.org".into(),
            naming: Some(Naming::new("", "dev")),
        };
        let own = |suffix: &str| TypedNaming {
            suffix: suffix.into(),
            ..TypedNaming::default()
        };

        assert_eq!(web_names(Some(&server), &own("")).naming.suffix, "dev");
        assert_eq!(web_names(Some(&server), &own("-qa")).naming.suffix, "qa");
        assert_eq!(web_names(Some(&server), &own("a b")).naming.suffix, "dev");
        assert_eq!(own("-").sent(), None);
        assert_eq!(web_names(None, &own("qa")), WebNames::default());
    }
}
