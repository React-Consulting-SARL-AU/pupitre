use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::SPEC;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Generation {
    pub protocol: i64,
    pub app: String,
    pub agent: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    App,
    Agent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Ok,
    AgentTooOld,
    AppTooOld,
    /// A dev build has no semver version, so it cannot be placed in the sheet.
    Unknown,
}

static CORE: LazyLock<Regex> = LazyLock::new(|| gocompat::regex::must(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:[-+].*)?$"));

impl Generation {
    fn side(&self, side: Side) -> &str {
        match side {
            Side::App => &self.app,
            Side::Agent => &self.agent,
        }
    }
}

pub fn compatibility_sheet() -> &'static [Generation] {
    &SPEC.compatibility
}

fn generation_index(side: Side, version: &str) -> Option<usize> {
    let core = core_of(version)?;

    SPEC.compatibility.iter().rposition(|generation| compare_cores(core, generation.side(side)) >= 0)
}

pub fn generation_of(side: Side, version: &str) -> Option<&'static Generation> {
    generation_index(side, version).map(|index| &SPEC.compatibility[index])
}

pub fn app_floor(agent_version: &str) -> String {
    generation_of(Side::Agent, agent_version).map(|generation| generation.app.clone()).unwrap_or_default()
}

pub fn agent_floor(app_version: &str) -> String {
    generation_of(Side::App, app_version).map(|generation| generation.agent.clone()).unwrap_or_default()
}

pub fn compatibility(app_version: &str, agent_version: &str) -> Verdict {
    if core_of(app_version).is_none() || core_of(agent_version).is_none() {
        return Verdict::Unknown;
    }

    match (generation_index(Side::App, app_version), generation_index(Side::Agent, agent_version)) {
        (None, _) => Verdict::AppTooOld,
        (_, None) => Verdict::AgentTooOld,
        (Some(app), Some(agent)) if app == agent => Verdict::Ok,
        (Some(app), Some(agent)) if app > agent => Verdict::AgentTooOld,
        _ => Verdict::AppTooOld,
    }
}

/// Places a pre-release in the line it announces: 0.2.0-beta.1 is generation 0.2.0, not the one before it.
pub fn core_of(version: &str) -> Option<[i64; 3]> {
    let captures = CORE.captures(version)?;
    let mut core = [0; 3];

    for (index, part) in core.iter_mut().enumerate() {
        *part = captures.get(index + 1)?.as_str().parse().ok()?;
    }

    Some(core)
}

pub fn compare_cores(core: [i64; 3], version: &str) -> i32 {
    let Some(other) = core_of(version.trim()) else {
        return 1;
    };

    for (part, theirs) in core.iter().zip(other) {
        if *part != theirs {
            return if *part < theirs { -1 } else { 1 };
        }
    }

    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol_version;

    #[test]
    fn the_compatibility_sheet_is_ordered() {
        let generations = compatibility_sheet();

        assert_eq!(generations.last().unwrap().protocol, protocol_version());

        for pair in generations.windows(2) {
            let (previous, generation) = (&pair[0], &pair[1]);

            assert!(generation.protocol >= previous.protocol);
            assert!(compare_cores(core_of(&generation.app).unwrap(), &previous.app) > 0);
            assert!(compare_cores(core_of(&generation.agent).unwrap(), &previous.agent) > 0);
        }
    }

    #[test]
    fn the_one_zero_app_and_agent_only_pair_with_each_other() {
        let cases = [
            ("1.0.0", "1.0.0", Verdict::Ok),
            ("1.2.0", "1.0.3", Verdict::Ok),
            ("0.9.1", "0.9.1", Verdict::Ok),
            ("0.9.1", "1.0.0", Verdict::AppTooOld),
            ("1.0.0", "0.9.1", Verdict::AgentTooOld),
        ];

        for (app, agent, want) in cases {
            assert_eq!(compatibility(app, agent), want, "{app} {agent}");
        }

        assert_eq!(app_floor("1.0.0"), "1.0.0");
        assert_eq!(agent_floor("1.0.0"), "1.0.0");
    }

    #[test]
    fn floors_name_the_other_side() {
        let first = &compatibility_sheet()[0];

        assert_eq!(app_floor(&first.agent), first.app);
        assert_eq!(agent_floor(&first.app), first.agent);
        assert_eq!(app_floor("v0.1.0-3-gabc1234"), "");
    }

    #[test]
    fn compatibility_names_the_side_to_update() {
        let first = &compatibility_sheet()[0];

        assert_eq!(compatibility(&first.app, &first.agent), Verdict::Ok);
        assert_eq!(compatibility(&format!("{}-beta.1", first.app), &first.agent), Verdict::Ok);
        assert_eq!(compatibility("0.0.1", &first.agent), Verdict::AppTooOld);
        assert_eq!(compatibility(&first.app, "0.0.1"), Verdict::AgentTooOld);
        assert_eq!(compatibility("dev", &first.agent), Verdict::Unknown);
    }
}
