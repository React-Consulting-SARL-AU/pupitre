use std::collections::{BTreeMap, BTreeSet, HashMap};

use contract::schema::ProbeResult;
use serde_json::{Map, Value};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use super::manifest::{FieldSpec, Kind, Module, Preset, Resources};

pub const CATEGORIES: [&str; 7] = [
    "core", "runtime", "database", "ai", "editor", "exposure", "tool",
];

const MB_PER_GB: f64 = 1024.;

pub type Values = BTreeMap<String, Map<String, Value>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Blocked {
    Installed,
    Arch(String),
    ConflictInstalled(String),
    Conflict(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ResourceWarning {
    Ram { asked: u64, has: u64 },
    Disk { asked_gb: f64, has_gb: f64 },
}

pub struct CategoryGroup<'a> {
    pub category: &'a str,
    pub modules: Vec<&'a Module>,
}

fn index(modules: &[Module]) -> HashMap<&str, &Module> {
    modules
        .iter()
        .map(|module| (module.id.as_str(), module))
        .collect()
}

fn ordered(modules: &[Module], ids: impl IntoIterator<Item = String>) -> Vec<String> {
    let wanted: BTreeSet<String> = ids.into_iter().collect();

    modules
        .iter()
        .filter(|module| wanted.contains(&module.id))
        .map(|module| module.id.clone())
        .collect()
}

pub fn mandatory(modules: &[Module], installed: &[String]) -> Vec<String> {
    modules
        .iter()
        .filter(|module| module.mandatory && !installed.contains(&module.id))
        .map(|module| module.id.clone())
        .collect()
}

pub fn by_category<'a>(modules: &[&'a Module]) -> Vec<CategoryGroup<'a>> {
    CATEGORIES
        .into_iter()
        .map(|category| CategoryGroup {
            category,
            modules: modules
                .iter()
                .copied()
                .filter(|module| module.category == category)
                .collect(),
        })
        .filter(|group| !group.modules.is_empty())
        .collect()
}

/// All requirements or nothing: half a choice would install a module without what it needs.
pub fn select(
    modules: &[Module],
    selected: &[String],
    id: &str,
    installed: &[String],
    probe: Option<&ProbeResult>,
) -> Vec<String> {
    let known = index(modules);
    let mut adding: Vec<String> = Vec::new();
    let mut queue = vec![id.to_owned()];

    while !queue.is_empty() {
        let next = queue.remove(0);

        if selected.contains(&next) || adding.contains(&next) || installed.contains(&next) {
            continue;
        }

        let chosen: Vec<String> = selected.iter().chain(&adding).cloned().collect();

        let Some(manifest) = known.get(next.as_str()) else {
            return selected.to_vec();
        };

        if blocked(modules, &chosen, probe, installed).contains_key(&next) {
            return selected.to_vec();
        }

        queue.extend(manifest.requires.iter().cloned());
        adding.push(next);
    }

    ordered(modules, selected.iter().cloned().chain(adding))
}

pub fn deselect(modules: &[Module], selected: &[String], id: &str) -> Vec<String> {
    let known = index(modules);

    if known.get(id).is_some_and(|module| module.mandatory) {
        return selected.to_vec();
    }

    let mut dropped: BTreeSet<&str> = BTreeSet::from([id]);
    let mut growing = true;

    while growing {
        growing = false;

        for candidate in selected {
            if dropped.contains(candidate.as_str()) {
                continue;
            }

            let needs = known
                .get(candidate.as_str())
                .map(|module| module.requires.as_slice())
                .unwrap_or_default();

            if needs.iter().any(|need| dropped.contains(need.as_str())) {
                dropped.insert(candidate);
                growing = true;
            }
        }
    }

    let kept = selected.iter().filter(|candidate| {
        !dropped.contains(candidate.as_str())
            || known
                .get(candidate.as_str())
                .is_some_and(|module| module.mandatory)
    });

    ordered(modules, kept.cloned())
}

pub fn toggle(
    modules: &[Module],
    selected: &[String],
    id: &str,
    installed: &[String],
    probe: Option<&ProbeResult>,
) -> Vec<String> {
    if selected.iter().any(|one| one == id) {
        deselect(modules, selected, id)
    } else {
        select(modules, selected, id, installed, probe)
    }
}

/// Drops what this machine cannot run, so a preset never yields a selection the install refuses.
pub fn from_preset(
    modules: &[Module],
    preset: &Preset,
    installed: &[String],
    probe: Option<&ProbeResult>,
) -> Vec<String> {
    let mut chosen: Vec<String> = Vec::new();

    for id in mandatory(modules, installed).iter().chain(&preset.modules) {
        chosen = select(modules, &chosen, id, installed, probe);
    }

    ordered(modules, chosen)
}

pub fn with_choice(preset: &Preset, chosen: Option<&str>) -> Preset {
    let mut preset = preset.clone();

    if let Some(chosen) = chosen.filter(|one| preset.choose_one.iter().any(|id| id == one)) {
        preset.modules.push(chosen.to_owned());
    }

    preset
}

pub fn dropped_by<'a>(
    modules: &'a [Module],
    preset: &Preset,
    selected: &[String],
    installed: &[String],
    probe: Option<&ProbeResult>,
) -> Vec<&'a Module> {
    let kept = from_preset(modules, preset, installed, probe);

    selected
        .iter()
        .filter(|id| !kept.contains(id))
        .filter_map(|id| modules.iter().find(|module| &module.id == id))
        .collect()
}

pub fn blocked(
    modules: &[Module],
    selected: &[String],
    probe: Option<&ProbeResult>,
    installed: &[String],
) -> BTreeMap<String, Blocked> {
    let known = index(modules);
    let name_of = |id: &str| {
        known
            .get(id)
            .map_or_else(|| id.to_owned(), |m| m.name.clone())
    };
    let mut why = BTreeMap::new();

    for module in modules {
        if selected.contains(&module.id) {
            continue;
        }

        if installed.contains(&module.id) {
            why.insert(module.id.clone(), Blocked::Installed);
            continue;
        }

        if let Some(probe) = probe.filter(|probe| !module.arch.contains(&probe.arch)) {
            why.insert(module.id.clone(), Blocked::Arch(probe.arch.clone()));
            continue;
        }

        let collides = |other: &String| {
            module.conflicts.contains(other)
                || known
                    .get(other.as_str())
                    .is_some_and(|them| them.conflicts.contains(&module.id))
        };

        if let Some(running) = installed.iter().find(|other| collides(other)) {
            why.insert(
                module.id.clone(),
                Blocked::ConflictInstalled(name_of(running)),
            );
            continue;
        }

        if let Some(against) = selected.iter().find(|other| collides(other)) {
            why.insert(module.id.clone(), Blocked::Conflict(name_of(against)));
        }
    }

    why
}

pub struct PresetOffer<'a> {
    pub preset: &'a Preset,
    /// Includes the mandatory core the preset implies.
    pub installs: Vec<&'a Module>,
    pub adds: Vec<&'a Module>,
    pub choices: Vec<&'a Module>,
    pub applied: bool,
}

impl PresetOffer<'_> {
    pub fn brings_nothing(&self) -> bool {
        self.installs.is_empty() && self.choices.is_empty()
    }
}

fn same(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && a.iter().all(|id| b.contains(id))
}

pub fn preset_offer<'a>(
    modules: &'a [Module],
    preset: &'a Preset,
    selected: &[String],
    installed: &[String],
    probe: Option<&ProbeResult>,
) -> PresetOffer<'a> {
    let base = from_preset(modules, preset, installed, probe);
    let unreachable = blocked(modules, &base, probe, installed);

    let choices: Vec<&Module> = preset
        .choose_one
        .iter()
        .filter(|id| !installed.contains(id) && !unreachable.contains_key(*id))
        .filter_map(|id| modules.iter().find(|module| &module.id == id))
        .collect();

    let installs: Vec<&Module> = base
        .iter()
        .filter_map(|id| modules.iter().find(|module| &module.id == id))
        .collect();

    let applied = same(&base, selected)
        || choices
            .iter()
            .any(|one| same(&select(modules, &base, &one.id, installed, probe), selected));

    PresetOffer {
        preset,
        adds: installs
            .iter()
            .copied()
            .filter(|one| !one.mandatory)
            .collect(),
        installs,
        choices,
        applied,
    }
}

pub fn preset_offers<'a>(
    modules: &'a [Module],
    presets: &'a [Preset],
    selected: &[String],
    installed: &[String],
    probe: Option<&ProbeResult>,
) -> Vec<PresetOffer<'a>> {
    presets
        .iter()
        .map(|preset| preset_offer(modules, preset, selected, installed, probe))
        .collect()
}

fn plain(text: &str) -> String {
    text.nfd()
        .filter(|c| !is_combining_mark(*c))
        .collect::<String>()
        .to_lowercase()
}

pub fn matching<'a>(modules: &'a [Module], query: &str) -> Vec<&'a Module> {
    let folded = plain(query);
    let terms: Vec<&str> = folded.split_whitespace().collect();

    modules
        .iter()
        .filter(|module| {
            let words = plain(&format!("{} {} {}", module.name, module.summary, module.id));

            terms.iter().all(|term| words.contains(term))
        })
        .collect()
}

pub fn totals(modules: &[Module], selected: &[String]) -> Resources {
    modules
        .iter()
        .filter(|module| selected.contains(&module.id))
        .fold(Resources::default(), |sum, module| Resources {
            ram_mb: sum.ram_mb + module.resources.ram_mb,
            disk_mb: sum.disk_mb + module.resources.disk_mb,
        })
}

/// Silent without a probe: an unmeasured machine is not one that is too small.
pub fn resource_warnings(
    modules: &[Module],
    selected: &[String],
    probe: Option<&ProbeResult>,
) -> Vec<ResourceWarning> {
    let Some(probe) = probe else {
        return Vec::new();
    };

    let asked = totals(modules, selected);
    let mut warnings = Vec::new();

    if asked.ram_mb > probe.ram_mb {
        warnings.push(ResourceWarning::Ram {
            asked: asked.ram_mb,
            has: probe.ram_mb,
        });
    }

    if asked.disk_mb as f64 > probe.disk_free_gb * MB_PER_GB {
        warnings.push(ResourceWarning::Disk {
            asked_gb: asked.disk_mb as f64 / MB_PER_GB,
            has_gb: probe.disk_free_gb,
        });
    }

    warnings
}

/// Optional, yet read with the domain they complete: folded away, nobody would find them.
const BESIDE_THE_DOMAIN: [&str; 2] = ["name_prefix", "name_suffix"];

/// Decided by the manifest, not the value, so a field never moves once answered.
pub fn asked(field: &FieldSpec) -> bool {
    if BESIDE_THE_DOMAIN.contains(&field.key.as_str()) {
        return true;
    }

    match field.kind() {
        Kind::Secret => true,
        Kind::List => field.secret_items() || field.min.unwrap_or(0) > 0,
        Kind::Boolean | Kind::Version | Kind::Versions => false,
        Kind::Text | Kind::Number | Kind::Select => field.required && field.default.is_none(),
    }
}

/// A version always has a value (the runtime's at least) and a checkbox never needs one.
pub fn is_required(field: &FieldSpec) -> bool {
    match field.kind() {
        Kind::Version | Kind::Versions => true,
        Kind::Boolean => false,
        _ => field.required,
    }
}

pub fn defaults_of(module: &Module) -> Map<String, Value> {
    let mut values = Map::new();

    for field in &module.fields {
        if field.kind() == Kind::Secret || field.managed {
            continue;
        }

        match (field.kind(), &field.default) {
            (Kind::List, _) => {
                values.insert(field.key.clone(), Value::Array(Vec::new()));
            }
            (Kind::Version | Kind::Versions | Kind::Boolean, default) => {
                values.insert(field.key.clone(), default.clone().unwrap_or(Value::Null));
            }
            (_, Some(default)) => {
                values.insert(field.key.clone(), default.clone());
            }
            (_, None) => {}
        }
    }

    values
}

pub fn generated_keys_of(module: &Module) -> Vec<String> {
    module
        .fields
        .iter()
        .filter(|field| field.kind() == Kind::Secret && field.generate && !field.managed)
        .map(|field| field.key.clone())
        .collect()
}

/// A selection resumed after the fact: in the catalogue's order, without what it no longer declares or the machine runs.
pub fn restored(modules: &[Module], selected: &[String], installed: &[String]) -> Vec<String> {
    modules
        .iter()
        .filter(|module| selected.contains(&module.id) && !installed.contains(&module.id))
        .map(|module| module.id.clone())
        .collect()
}

/// The first of `versions` options the reader ticked: the runtime's default.
pub fn default_version(field: &FieldSpec, chosen: &[String]) -> Option<String> {
    field
        .options
        .iter()
        .find(|option| chosen.contains(option))
        .cloned()
}

#[cfg(test)]
#[path = "selection_tests.rs"]
mod tests;
