use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::Arc;

use contract::Manifest;
use gocompat::fmt::quote;

use crate::Module;

/// What Go's init functions filled at start: each catalogue crate registers its modules here, explicitly.
#[derive(Default)]
pub struct Registry {
    pub(crate) modules: BTreeMap<String, Arc<dyn Module>>,
}

impl Registry {
    pub fn new() -> Registry {
        Registry::default()
    }

    /// Panics on a manifest the contract refuses or an id registered twice, as Go's Register does at start.
    pub fn register(&mut self, module: impl Module + 'static) {
        let manifest = module.manifest();

        if let Err(error) = contract::validate_value("Manifest", &manifest) {
            panic!("modules: manifest of {} violates the contract: {error}", quote(&manifest.id));
        }

        if self.modules.contains_key(&manifest.id) {
            panic!("modules: {} is already registered", quote(&manifest.id));
        }

        // A managed value derives from the app's connection; without one the field could only be typed.
        for field in &manifest.fields {
            if field.managed && manifest.connection.is_empty() {
                panic!("modules: {} marks {} managed without declaring a connection", quote(&manifest.id), quote(&field.key));
            }
        }

        self.modules.insert(manifest.id, Arc::new(module));
    }

    pub fn get(&self, id: &str) -> Option<Arc<dyn Module>> {
        self.modules.get(id).cloned()
    }

    pub fn all(&self) -> Vec<Arc<dyn Module>> {
        let mut modules: Vec<(Manifest, Arc<dyn Module>)> =
            self.modules.values().map(|module| (module.manifest(), module.clone())).collect();
        modules.sort_by(|(a, _), (b, _)| before(a, b));

        modules.into_iter().map(|(_, module)| module).collect()
    }

    pub fn manifests(&self) -> Vec<Manifest> {
        self.all().iter().map(|module| module.manifest()).collect()
    }
}

pub(crate) fn before(a: &Manifest, b: &Manifest) -> Ordering {
    category_rank(&a.category).cmp(&category_rank(&b.category)).then_with(|| a.id.cmp(&b.id))
}

fn category_rank(category: &str) -> usize {
    contract::CATEGORIES.iter().position(|known| *known == category).unwrap_or(contract::CATEGORIES.len())
}
