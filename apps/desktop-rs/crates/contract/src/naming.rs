use crate::schema::{NAME_AFFIX_MAX, Process, ProjectNaming};

const LABEL_MAX: usize = 63;

/// What goes around a name on the web, without the dashes that join it; an empty one adds nothing.
/// Mirrors packages/shared/src/agent-protocol/naming.ts; naming.fixtures.json holds every side to the same names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Naming {
    pub prefix: String,
    pub suffix: String,
}

impl Naming {
    pub fn new(prefix: &str, suffix: &str) -> Self {
        let joined = |affix: &str| affix.trim().trim_matches('-').to_owned();

        Self {
            prefix: joined(prefix),
            suffix: joined(suffix),
        }
    }

    pub fn of(naming: Option<&ProjectNaming>) -> Self {
        let held = |affix: Option<&String>| affix.cloned().unwrap_or_default();

        naming.map_or_else(Self::default, |naming| {
            Self::new(&held(naming.prefix.as_ref()), &held(naming.suffix.as_ref()))
        })
    }

    pub fn is_empty(&self) -> bool {
        self.prefix.is_empty() && self.suffix.is_empty()
    }

    /// Each affix left empty follows the server's.
    pub fn or(&self, server: &Self) -> Self {
        let either = |own: &str, theirs: &str| if own.is_empty() { theirs } else { own }.to_owned();

        Self {
            prefix: either(&self.prefix, &server.prefix),
            suffix: either(&self.suffix, &server.suffix),
        }
    }

    /// None when the affixes make a label longer than DNS carries.
    pub fn affixed(&self, name: &str) -> Option<String> {
        let named = edges(
            name,
            |label| with_prefix(label, &self.prefix),
            |label| with_suffix(label, &self.suffix),
        );
        let long = named.split('.').any(|label| label.len() > LABEL_MAX);

        (!long || named == name).then_some(named)
    }

    pub fn bare(&self, name: &str) -> String {
        edges(
            name,
            |label| without_prefix(label, &self.prefix),
            |label| without_suffix(label, &self.suffix),
        )
    }
}

impl From<&Naming> for ProjectNaming {
    fn from(naming: &Naming) -> Self {
        Self {
            prefix: Some(naming.prefix.clone()),
            suffix: Some(naming.suffix.clone()),
        }
    }
}

/// How the agent names, under the domain it publishes, what it is asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebNames {
    /// Empty while unknown: the names then stand without it.
    pub domain: String,
    pub naming: Naming,
    /// The affixes in place, when a patch takes them off every name to put `naming` on.
    pub previous: Option<Naming>,
}

impl WebNames {
    fn named(&self, name: &str) -> Option<String> {
        match &self.previous {
            Some(previous) => self.naming.affixed(&previous.bare(name)),
            None => self.naming.affixed(name),
        }
    }

    /// The whole hostname of a subdomain, none when the affixes make it longer than a name can be.
    pub fn composed(&self, subdomain: &str) -> Option<String> {
        let name = self.named(subdomain)?;

        Some(if self.domain.is_empty() {
            name
        } else {
            format!("{name}.{}", self.domain)
        })
    }

    /// What a hostname already in place becomes: itself, unless a patch carries new affixes.
    pub fn renamed(&self, hostname: &str) -> Option<String> {
        let under = format!(".{}", self.domain);
        let name = hostname
            .strip_suffix(&under)
            .filter(|_| self.previous.is_some() && !self.domain.is_empty());

        match name {
            Some(name) => self.composed(name),
            None => Some(hostname.to_owned()),
        }
    }

    /// Every address of `processes` new affixes rename, from and to.
    pub fn renames(&self, processes: &[Process]) -> Vec<(String, String)> {
        processes
            .iter()
            .flat_map(|process| &process.routes)
            .filter_map(|route| route.hostname.as_ref())
            .filter_map(|from| Some((from.clone(), self.renamed(from)?)))
            .filter(|(from, to)| from != to)
            .collect()
    }

    /// The bare names a new subdomain must avoid, for it would end up as one of `hostnames`.
    pub fn taken(&self, hostnames: &[String]) -> Vec<String> {
        let under = format!(".{}", self.domain);

        hostnames
            .iter()
            .filter_map(|hostname| {
                let name = hostname
                    .strip_suffix(&under)
                    .filter(|_| !self.domain.is_empty())
                    .unwrap_or_else(|| hostname.split('.').next().unwrap_or_default());
                let bare = self.naming.bare(name);

                (self.naming.affixed(&bare).as_deref() == Some(name)).then_some(bare)
            })
            .collect()
    }
}

/// An empty one is valid: it follows the server's.
pub fn valid_affix(typed: &str) -> bool {
    let affix = typed.trim().trim_matches('-');

    affix.len() as u64 <= NAME_AFFIX_MAX
        && (typed.trim().is_empty() || !affix.is_empty())
        && affix
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn edges(name: &str, first: impl Fn(&str) -> String, last: impl Fn(&str) -> String) -> String {
    let mut labels: Vec<String> = name.split('.').map(str::to_owned).collect();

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
        return label.to_owned();
    }

    format!("{prefix}-{label}")
}

fn with_suffix(label: &str, suffix: &str) -> String {
    if suffix.is_empty() || label == suffix || label.ends_with(&format!("-{suffix}")) {
        return label.to_owned();
    }

    format!("{label}-{suffix}")
}

fn without_prefix(label: &str, prefix: &str) -> String {
    let joined = format!("{prefix}-");
    let mut bare = label;

    while let Some(rest) = bare.strip_prefix(&joined).filter(|_| !prefix.is_empty()) {
        bare = rest.trim_matches('-');
    }

    bare.to_owned()
}

fn without_suffix(label: &str, suffix: &str) -> String {
    let joined = format!("-{suffix}");
    let mut bare = label;

    while let Some(rest) = bare.strip_suffix(&joined).filter(|_| !suffix.is_empty()) {
        bare = rest.trim_matches('-');
    }

    bare.to_owned()
}
