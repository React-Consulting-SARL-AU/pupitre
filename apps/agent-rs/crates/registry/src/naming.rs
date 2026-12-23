use std::collections::BTreeSet;
use std::sync::LazyLock;

use i18n::t;
use regex::Regex;
use serde::Serialize;
use sys::Context;

use crate::validate::bad;
use crate::{LABEL_MAX, Process};

static AFFIX: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(&contract::PROJECT_RULES.affix_pattern));

/// What goes around a name on the web, without the dashes that join it; an empty one adds nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Naming {
    pub prefix: String,
    pub suffix: String,
}

impl Naming {
    pub fn new(prefix: &str, suffix: &str) -> Naming {
        let joined = |affix: &str| affix.trim().trim_matches('-').to_string();

        Naming { prefix: joined(prefix), suffix: joined(suffix) }
    }

    /// The exposure module's own, as it left them for the registry.
    pub fn of_server(ctx: &dyn Context) -> Naming {
        let held = |key: &str| sys::env::get(ctx, key).ok().flatten().unwrap_or_default();

        Naming::new(&held(sys::env::NAME_PREFIX_KEY), &held(sys::env::NAME_SUFFIX_KEY))
    }

    pub fn is_empty(&self) -> bool {
        self.prefix.is_empty() && self.suffix.is_empty()
    }

    /// Each affix left empty follows the server's.
    pub fn or(&self, server: &Naming) -> Naming {
        let either = |own: &str, theirs: &str| if own.is_empty() { theirs.to_string() } else { own.to_string() };

        Naming { prefix: either(&self.prefix, &server.prefix), suffix: either(&self.suffix, &server.suffix) }
    }

    pub(crate) fn validate(&self) -> Result<(), protocol::Error> {
        for affix in [&self.prefix, &self.suffix].into_iter().filter(|affix| !affix.is_empty()) {
            if affix.len() > contract::PROJECT_RULES.affix_max || !AFFIX.is_match(affix) {
                return Err(bad(
                    t!("registry.affix.invalid", affix.as_str()),
                    t!("registry.affix.invalid.fix", contract::PROJECT_RULES.affix_max as i64),
                ));
            }
        }

        Ok(())
    }

    /// Mirrors packages/shared/src/agent-protocol/naming.ts; naming.fixtures.json holds every side to the same names.
    pub fn affixed(&self, name: &str) -> Result<String, protocol::Error> {
        let named = edges(name, |label| with_prefix(label, &self.prefix), |label| with_suffix(label, &self.suffix));

        match named.split('.').find(|label| label.len() > LABEL_MAX) {
            Some(label) if named != name => {
                Err(bad(t!("registry.affix.long", label, label.len() as i64), t!("registry.affix.long.fix", LABEL_MAX as i64)))
            }
            _ => Ok(named),
        }
    }

    pub fn bare(&self, name: &str) -> String {
        edges(name, |label| without_prefix(label, &self.prefix), |label| without_suffix(label, &self.suffix))
    }

    /// Every name under the domain, its previous affixes off and these on.
    pub(crate) fn rename(&self, processes: &mut [Process], previous: &Naming, domain: &str) -> Result<(), protocol::Error> {
        let under = format!(".{domain}");

        for route in processes.iter_mut().flat_map(|process| &mut process.routes) {
            let Some(name) = route.hostname.strip_suffix(&under).filter(|_| !domain.is_empty()) else {
                continue;
            };

            route.hostname = format!("{}{under}", self.affixed(&previous.bare(name))?);
        }

        Ok(())
    }
}

/// Affixes can bring two routes of one project to the same name, which the check against the other projects never sees.
pub(crate) fn distinct(processes: &[Process]) -> Result<(), protocol::Error> {
    let mut seen = BTreeSet::new();

    for route in processes.iter().flat_map(|process| &process.routes).filter(|route| !route.hostname.is_empty()) {
        if !seen.insert(route.hostname.as_str()) {
            return Err(bad(t!("registry.affix.twice", &route.hostname), t!("registry.affix.twice.fix")));
        }
    }

    Ok(())
}

fn edges(name: &str, first: impl Fn(&str) -> String, last: impl Fn(&str) -> String) -> String {
    let mut labels: Vec<String> = name.split('.').map(str::to_string).collect();

    if let Some(label) = labels.first_mut() {
        *label = first(label);
    }

    if let Some(label) = labels.last_mut() {
        *label = last(label);
    }

    labels.join(".")
}

fn with_prefix(label: &str, prefix: &str) -> String {
    if prefix.is_empty() || label == prefix || label.starts_with(&format!("{prefix}-")) {
        return label.to_string();
    }

    format!("{prefix}-{label}")
}

fn with_suffix(label: &str, suffix: &str) -> String {
    if suffix.is_empty() || label == suffix || label.ends_with(&format!("-{suffix}")) {
        return label.to_string();
    }

    format!("{label}-{suffix}")
}

fn without_prefix(label: &str, prefix: &str) -> String {
    let joined = format!("{prefix}-");
    let mut bare = label;

    while let Some(rest) = bare.strip_prefix(&joined).filter(|_| !prefix.is_empty()) {
        bare = rest.trim_matches('-');
    }

    bare.to_string()
}

fn without_suffix(label: &str, suffix: &str) -> String {
    let joined = format!("-{suffix}");
    let mut bare = label;

    while let Some(rest) = bare.strip_suffix(&joined).filter(|_| !suffix.is_empty()) {
        bare = rest.trim_matches('-');
    }

    bare.to_string()
}
