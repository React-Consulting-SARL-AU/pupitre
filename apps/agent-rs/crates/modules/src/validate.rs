use std::collections::BTreeSet;
use std::sync::Arc;

use contract::{ErrorCode, FIELD_LIST, FIELD_SECRET, FieldProblem, ITEMS_SECRET, InstallCheck, Remedy};
use i18n::t;

use crate::context::listed;
use crate::engine::{Secrets, Sink, refuse_deferring_mandatory};
use crate::{Engine, Module, Request, Result};

/// The refusal sentence names at most three fields; the whole list travels in the remedy.
const NAMED: usize = 3;

fn held<'a>(secrets: &'a Secrets) -> impl Fn(&str, &str) -> Vec<String> + 'a {
    move |module, key| secrets.get(module).map(|values| listed(values, key)).unwrap_or_default()
}

pub(crate) fn field_problems(modules: &[Arc<dyn Module>], request: &Request) -> Vec<FieldProblem> {
    let kept = held(&request.secrets);
    let empty = Default::default();

    modules
        .iter()
        .map(|module| module.manifest())
        .filter(|manifest| !request.deferred(&manifest.id))
        .flat_map(|manifest| contract::validate_module(&manifest, request.config.get(&manifest.id).unwrap_or(&empty), &kept))
        .collect()
}

fn without_secrets(modules: &[Arc<dyn Module>], problems: Vec<FieldProblem>) -> Vec<FieldProblem> {
    let mut secret = BTreeSet::new();

    for manifest in modules.iter().map(|module| module.manifest()) {
        for field in &manifest.fields {
            if field.kind == FIELD_SECRET || (field.kind == FIELD_LIST && field.items == ITEMS_SECRET) {
                secret.insert(format!("{}.{}", manifest.id, field.key));
            }
        }
    }

    problems.into_iter().filter(|problem| !secret.contains(&format!("{}.{}", problem.module, problem.field))).collect()
}

pub(crate) fn invalid_config(problems: Vec<FieldProblem>) -> protocol::Error {
    let labels: Vec<String> = problems
        .iter()
        .take(NAMED)
        .map(|problem| t!("field.invalid.one", problem.module.as_str(), problem.field.as_str(), problem.message.as_str()))
        .collect();

    protocol::Error::new(ErrorCode::InvalidConfig, t!("field.invalid.config", labels.join(" · ")))
        .with_fix(t!("field.invalid.config.fix"))
        .with_remedy(Remedy::invalid_fields(problems))
}

impl Engine {
    pub fn check(&self, request: Request, sink: Option<Sink>) -> Result<InstallCheck> {
        if !self.licensed() {
            return Err(protocol::license_required().into());
        }

        let modules = self.registry.resolve(&request.modules)?;

        let r = self.new_run(&request, sink);

        // Secrets the server already holds count as filled: a port change must not read as a missing password.
        let recalled = self.recall(&r);
        self.refuse_installed_conflicts(&r, &modules, &recalled)?;

        let request = request.completed_by(&recalled);

        refuse_deferring_mandatory(&modules, &request)?;

        // Only the app's vault knows every secret; the server would wrongly call the ones it lacks missing.
        let mut problems = without_secrets(&modules, field_problems(&modules, &request));

        for module in &modules {
            let manifest = module.manifest();

            let Some(looking) = module.preflighter() else {
                continue;
            };

            if request.deferred(&manifest.id) {
                continue;
            }

            let ctx = r.context(
                &manifest,
                request.config.get(&manifest.id),
                request.secrets.get(&manifest.id),
                recalled.config.get(&manifest.id),
            );
            problems.extend(looking.preflight(&ctx));
        }

        problems.sort_by(|a, b| a.module.cmp(&b.module));

        Ok(InstallCheck { problems, warnings: Vec::new() })
    }
}
