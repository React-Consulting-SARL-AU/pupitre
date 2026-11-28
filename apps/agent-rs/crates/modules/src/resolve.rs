use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use contract::ErrorCode;
use i18n::t;

use crate::registry::before;
use crate::{Module, Registry};

type Modules = BTreeMap<String, Arc<dyn Module>>;

impl Registry {
    pub fn resolve(&self, ids: &[String]) -> Result<Vec<Arc<dyn Module>>, protocol::Error> {
        let mut selected = Modules::new();
        let mut queue: VecDeque<String> = ids.iter().cloned().collect();

        while let Some(id) = queue.pop_front() {
            if selected.contains_key(&id) {
                continue;
            }

            let Some(module) = self.modules.get(&id) else {
                return Err(module_not_found(&id));
            };

            queue.extend(module.manifest().requires);
            selected.insert(id, module.clone());
        }

        check_conflicts(&selected)?;

        order(&selected)
    }

    pub fn lookup(&self, ids: &[String]) -> Result<Vec<Arc<dyn Module>>, protocol::Error> {
        let mut modules = Vec::with_capacity(ids.len());
        let mut seen = BTreeSet::new();

        for id in ids {
            if !seen.insert(id) {
                continue;
            }

            let Some(module) = self.modules.get(id) else {
                return Err(module_not_found(id));
            };

            modules.push(module.clone());
        }

        Ok(modules)
    }
}

fn check_conflicts(selected: &Modules) -> Result<(), protocol::Error> {
    for (id, module) in selected {
        for other in module.manifest().conflicts {
            if !selected.contains_key(&other) {
                continue;
            }

            let (first, second) = if *id > other { (other.as_str(), id.as_str()) } else { (id.as_str(), other.as_str()) };

            return Err(protocol::Error::bad_request(t!("resolve.conflict", first, second)).with_fix(t!("resolve.conflict.fix")));
        }
    }

    Ok(())
}

pub(crate) fn order(selected: &Modules) -> Result<Vec<Arc<dyn Module>>, protocol::Error> {
    let mut remaining: BTreeMap<String, usize> = BTreeMap::new();
    let mut dependents: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for (id, module) in selected {
        let count = remaining.entry(id.clone()).or_default();

        for required in module.manifest().requires {
            if selected.contains_key(&required) {
                *count += 1;
                dependents.entry(required).or_default().push(id.clone());
            }
        }
    }

    let mut ordered = Vec::with_capacity(selected.len());

    while !remaining.is_empty() {
        let Some(next) = ready(selected, &remaining) else {
            return Err(dependency_cycle(&remaining));
        };

        ordered.push(selected[&next].clone());
        remaining.remove(&next);

        for dependent in dependents.get(&next).into_iter().flatten() {
            if let Some(count) = remaining.get_mut(dependent) {
                *count -= 1;
            }
        }
    }

    Ok(ordered)
}

fn ready(selected: &Modules, remaining: &BTreeMap<String, usize>) -> Option<String> {
    remaining
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(id, _)| (selected[id].manifest(), id))
        .min_by(|(a, _), (b, _)| before(a, b))
        .map(|(_, id)| id.clone())
}

fn dependency_cycle(remaining: &BTreeMap<String, usize>) -> protocol::Error {
    let ids: Vec<&str> = remaining.keys().map(String::as_str).collect();

    protocol::Error::new(ErrorCode::Internal, t!("resolve.cycle", ids.join(", ")))
}

pub(crate) fn module_not_found(id: &str) -> protocol::Error {
    protocol::Error::new(ErrorCode::ModuleNotFound, t!("resolve.module.unknown", id)).with_fix(t!("resolve.module.unknown.fix"))
}
