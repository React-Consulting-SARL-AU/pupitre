use std::cmp::Ordering;
use std::sync::LazyLock;

use regex::Regex;

use crate::schema::GENERATIONS;

const SEMVER_PATTERN: &str = r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-((?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*)(?:\.(?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*))*))?(?:\+([0-9a-zA-Z-]+(?:\.[0-9a-zA-Z-]+)*))?$";

static SEMVER: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(SEMVER_PATTERN).ok());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Generation {
    pub protocol: u32,
    pub app: &'static str,
    pub agent: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    App,
    Agent,
}

// `Unknown` is a development build: rejecting it in the name of a table being written helps no one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compatibility {
    Ok,
    AgentTooOld,
    AppTooOld,
    Unknown,
}

pub fn is_semver(version: &str) -> bool {
    SEMVER.as_ref().is_some_and(|regex| regex.is_match(version))
}

fn core(version: &str) -> Option<[u64; 3]> {
    let captures = SEMVER.as_ref()?.captures(version)?;
    let part = |index: usize| captures.get(index).and_then(|m| m.as_str().parse().ok());

    Some([part(1)?, part(2)?, part(3)?])
}

pub fn generations() -> impl Iterator<Item = Generation> {
    GENERATIONS
        .iter()
        .map(|&(protocol, app, agent)| Generation {
            protocol,
            app,
            agent,
        })
}

fn index_of(side: Side, version: &str) -> Option<usize> {
    let wanted = core(version)?;

    generations()
        .enumerate()
        .filter(|(_, generation)| {
            let floor = match side {
                Side::App => generation.app,
                Side::Agent => generation.agent,
            };
            core(floor).is_some_and(|floor| wanted.cmp(&floor) != Ordering::Less)
        })
        .map(|(index, _)| index)
        .last()
}

pub fn generation_of(side: Side, version: &str) -> Option<Generation> {
    index_of(side, version).and_then(|index| generations().nth(index))
}

pub fn agent_floor_for(app_version: &str) -> Option<&'static str> {
    generation_of(Side::App, app_version).map(|generation| generation.agent)
}

pub fn compatibility(app_version: &str, agent_version: &str) -> Compatibility {
    if !(is_semver(app_version) && is_semver(agent_version)) {
        return Compatibility::Unknown;
    }

    let (Some(app), Some(agent)) = (
        index_of(Side::App, app_version),
        index_of(Side::Agent, agent_version),
    ) else {
        return if index_of(Side::App, app_version).is_none() {
            Compatibility::AppTooOld
        } else {
            Compatibility::AgentTooOld
        };
    };

    match app.cmp(&agent) {
        Ordering::Equal => Compatibility::Ok,
        Ordering::Greater => Compatibility::AgentTooOld,
        Ordering::Less => Compatibility::AppTooOld,
    }
}
