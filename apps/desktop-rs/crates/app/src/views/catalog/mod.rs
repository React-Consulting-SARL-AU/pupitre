//! The service catalogue the agent declares: presets, search, categories, and the selection made under it.
//! Embedded by the services screen's add flow and by the onboarding, never a view of its own.

mod category;
pub mod manifest;
mod module_card;
mod presets;
mod resources;
pub mod screen;
#[cfg(test)]
mod screen_tests;
mod search;
pub mod secrets;
pub mod selection;
pub mod store;
pub mod validate;
pub mod words;

pub const DEMO_CATALOG: &str = include_str!("../../../demo/catalog/catalog.json");

#[cfg(test)]
pub mod fixtures {
    use contract::schema::ProbeResult;
    use serde_json::Value;

    use super::DEMO_CATALOG;
    use super::manifest::{CatalogView, Module};

    const MORE: &str = include_str!("fixtures.json");

    fn more(name: &str) -> Value {
        let all: Value = serde_json::from_str(MORE).unwrap_or_else(|error| panic!("{error}"));

        all[name].clone()
    }

    fn read(answer: Value) -> CatalogView {
        CatalogView::read(answer).unwrap_or_else(|error| panic!("{error}"))
    }

    pub fn catalog() -> CatalogView {
        read(serde_json::from_str(DEMO_CATALOG).unwrap_or_else(|error| panic!("{error}")))
    }

    /// A catalogue from a newer agent: one module more, which the app does not know.
    pub fn catalog_next() -> CatalogView {
        let mut answer: Value =
            serde_json::from_str(DEMO_CATALOG).unwrap_or_else(|error| panic!("{error}"));

        if let Some(modules) = answer["modules"].as_array_mut() {
            modules.push(more("clickhouse"));
        }

        read(answer)
    }

    /// `small`, `large`, `full` (disk) or `arm`.
    pub fn machine(name: &str) -> ProbeResult {
        serde_json::from_value(more(name)).unwrap_or_else(|error| panic!("{error}"))
    }

    pub fn ids<'a>(modules: impl IntoIterator<Item = &'a Module>) -> Vec<String> {
        modules
            .into_iter()
            .map(|module| module.id.clone())
            .collect()
    }

    pub fn strings(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }
}
