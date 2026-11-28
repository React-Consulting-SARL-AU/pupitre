use std::collections::BTreeMap;

use contract::fields::{Held, ValidateOptions, validate_config};
use contract::schema::Manifest;
use serde::Deserialize;
use serde_json::{Map, Value};

use super::secrets::Marks;
use super::selection::Values;

/// A field the form or the agent refused; `message` is set only when the agent wrote it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Problem {
    pub module: String,
    #[serde(default)]
    pub field: String,
    pub code: String,
    #[serde(default)]
    pub expected: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
}

impl Problem {
    pub fn key(&self) -> String {
        format!("{}.{}", self.module, self.field)
    }
}

pub struct Weighing<'a> {
    pub connected: &'a dyn Fn(&str) -> bool,
    pub deferred: &'a [String],
    /// Secrets a restored machine already holds, by module: they count as answered.
    pub held: &'a BTreeMap<String, Vec<String>>,
}

/// What the screen knows of a secret: how many values are held, never which.
fn held(marks: &Marks, weighing: &Weighing, module: &str, key: &str) -> Held {
    if weighing
        .held
        .get(module)
        .is_some_and(|keys| keys.iter().any(|one| one == key))
    {
        return Held::Count(1);
    }

    let Some(marks) = marks.get(module) else {
        return Held::Count(0);
    };

    if marks.get(key).is_some_and(|mark| mark.filled) {
        return Held::Count(1);
    }

    Held::Count(
        (0..)
            .take_while(|index| {
                marks
                    .get(&format!("{key}.{index}"))
                    .is_some_and(|mark| mark.filled)
            })
            .count(),
    )
}

/// The agent's own rules, so what this screen accepts the server accepts; managed fields are filled on the way out.
pub fn problems_of(
    manifests: &[Manifest],
    selected: &[String],
    values: &Values,
    marks: &Marks,
    weighing: &Weighing,
) -> Vec<Problem> {
    let values: Map<String, Value> = values
        .iter()
        .map(|(module, given)| (module.clone(), Value::Object(given.clone())))
        .collect();
    let options = ValidateOptions {
        connected: Some(weighing.connected),
        skip_managed: true,
        deferred: weighing.deferred,
    };

    validate_config(
        manifests,
        selected,
        &values,
        &|module, key| held(marks, weighing, module, key),
        &options,
    )
    .into_iter()
    .map(|wrong| Problem {
        module: wrong.module,
        field: wrong.field,
        code: wrong.code,
        expected: (!wrong.expected.is_empty()).then_some(wrong.expected),
        message: None,
    })
    .collect()
}
