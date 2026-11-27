use std::collections::{BTreeMap, BTreeSet};

use agent_client::{Call, CallError};
use contract::schema::ProbeResult;
use gpui::{App, AppContext, Context, Entity, Global};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::manifest::{CatalogView, Module};
use super::secrets::{Marks, Vault};
use super::selection::{
    self, Blocked, ResourceWarning, Values, defaults_of, from_preset, generated_keys_of, mandatory,
    restored, with_choice,
};
use super::validate::{Problem, Weighing, problems_of};
use crate::runtime::Runtime;
use crate::stores::load::Load;
use crate::stores::pending::{Gestures, Pending};
use crate::views::install::managed;

pub const CHECK: &str = "check";

/// A catalogue read for one server, and the selection and answers made under it.
pub struct Catalog {
    pub server: Option<String>,
    pub catalog: Option<Load<CatalogView>>,
    pub selected: Vec<String>,
    pub values: Values,
    /// Only marks: the values stay in the vault until the install sends them.
    pub secrets: Marks,
    pub installed: Vec<String>,
    pub probe: Option<ProbeResult>,
    /// Keys are `<module>.<key>`.
    touched: BTreeSet<String>,
    attempted: bool,
    refused: Vec<Problem>,
    /// Installed unconfigured: nothing of theirs is weighed and the server stops after placing them.
    pub deferred: Vec<String>,
    /// Secrets a restored machine already holds: they count as answered and are never regenerated.
    pub held: BTreeMap<String, Vec<String>>,
    /// A connection missing on this computer does not hold these back.
    restored_modules: Vec<String>,
    connected: BTreeSet<String>,
    pub query: String,
    pending: Pending,
}

impl Gestures for Catalog {
    fn pending(&mut self) -> &mut Pending {
        &mut self.pending
    }
}

/// What the server recorded of one installed service: its values, and the names of the secrets it holds.
pub struct Adopted {
    pub values: Map<String, Value>,
    pub held: Vec<String>,
    pub owed: bool,
}

struct Held(Entity<Catalog>);

impl Global for Held {}

#[derive(Deserialize)]
struct Remedy {
    code: String,
    #[serde(default)]
    problems: Vec<Problem>,
}

#[derive(Deserialize)]
struct Checked {
    problems: Vec<Problem>,
}

/// The fields an `invalid_fields` refusal names, read from the agent's remedy.
pub fn refused_fields(error: &CallError) -> Option<Vec<Problem>> {
    let CallError::Agent(error) = error else {
        return None;
    };

    let remedy: Remedy = serde_json::from_value(error.remedy.clone()?).ok()?;

    (remedy.code == "invalid_fields").then_some(remedy.problems)
}

impl Catalog {
    fn new() -> Self {
        Self {
            server: None,
            catalog: None,
            selected: Vec::new(),
            values: Values::new(),
            secrets: Marks::new(),
            installed: Vec::new(),
            probe: None,
            touched: BTreeSet::new(),
            attempted: false,
            refused: Vec::new(),
            deferred: Vec::new(),
            held: BTreeMap::new(),
            restored_modules: Vec::new(),
            connected: BTreeSet::new(),
            query: String::new(),
            pending: Pending::default(),
        }
    }

    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let catalog = cx.new(|_| Self::new());

        cx.set_global(Held(catalog.clone()));
        catalog
    }

    /// Answers of their own, beside the add flow's: one installed service being configured again.
    pub fn apart(cx: &mut App) -> Entity<Self> {
        cx.new(|_| Self::new())
    }

    /// One installed service on the values the server recorded; a secret it holds is neither asked nor drawn
    /// again. `owed`: installed for later, it never got its generated passwords.
    pub fn adopt_module(
        &mut self,
        server: &str,
        view: CatalogView,
        module: &str,
        answers: Adopted,
        cx: &mut Context<Self>,
    ) {
        self.server = Some(server.to_owned());
        self.catalog = Some(Load::Ready(view));
        self.connected = connected_here(cx);
        self.clear_answers();
        Vault::global(cx).forget(server);

        self.held.insert(module.to_owned(), answers.held);
        self.values.insert(module.to_owned(), answers.values);
        self.selected = vec![module.to_owned()];

        if answers.owed {
            let modules = self.modules().to_vec();

            self.generate_for(&modules, &self.selected.clone(), cx);
        }

        cx.notify();
    }

    /// Back to recorded values: what was typed, refused or marked since is forgotten.
    pub fn revert(&mut self, module: &str, values: Map<String, Value>, cx: &mut Context<Self>) {
        self.attempted = false;
        self.refused.clear();
        self.touched.clear();
        self.values.insert(module.to_owned(), values);
        self.forget(cx);
    }

    pub fn view(&self) -> Option<&CatalogView> {
        self.catalog.as_ref().and_then(Load::ready)
    }

    pub fn modules(&self) -> &[Module] {
        self.view().map_or(&[], |view| view.modules.as_slice())
    }

    pub fn module(&self, id: &str) -> Option<&Module> {
        self.view().and_then(|view| view.module(id))
    }

    pub fn name_of(&self, id: &str) -> String {
        self.module(id)
            .map_or_else(|| id.to_owned(), |module| module.name.clone())
    }

    /// Reloading would throw away the selection made under the catalogue already read.
    pub fn holds(&self, server: &str) -> bool {
        self.server.as_deref() == Some(server)
            && self
                .catalog
                .as_ref()
                .is_some_and(|catalog| catalog.refusal().is_none())
    }

    pub fn load(
        &mut self,
        server: &str,
        installed: Vec<String>,
        probe: Option<ProbeResult>,
        cx: &mut Context<Self>,
    ) {
        self.server = Some(server.to_owned());
        self.catalog = Some(Load::Loading);
        self.installed = installed;
        self.probe = probe;
        self.connected = connected_here(cx);
        cx.notify();

        let client = Runtime::client(cx);
        let asked = server.to_owned();
        let work = async move {
            let answer = client
                .request(&asked, "catalog", Some(json!({})), Call::new())
                .await?;

            CatalogView::read(answer).map_err(|error| CallError::Shape {
                cmd: "catalog".to_owned(),
                detail: error.to_string(),
            })
        };

        self.gesture("load", cx, work, |this, answer, cx| match answer {
            Ok(view) => {
                let core = mandatory(&view.modules, &this.installed);

                this.catalog = Some(Load::Ready(view));
                this.clear_answers();
                this.reselect(core, cx);
            }
            Err(error) => this.catalog = Some(Load::Refused(error)),
        });
    }

    #[cfg(test)]
    pub fn show(
        &mut self,
        server: &str,
        view: CatalogView,
        installed: Vec<String>,
        probe: Option<ProbeResult>,
        cx: &mut Context<Self>,
    ) {
        let core = mandatory(&view.modules, &installed);

        self.server = Some(server.to_owned());
        self.catalog = Some(Load::Ready(view));
        self.installed = installed;
        self.probe = probe;
        self.clear_answers();
        self.reselect(core, cx);
    }

    fn clear_answers(&mut self) {
        self.attempted = false;
        self.deferred.clear();
        self.held.clear();
        self.refused.clear();
        self.restored_modules.clear();
        self.secrets.clear();
        self.selected.clear();
        self.touched.clear();
        self.values.clear();
        self.query.clear();
    }

    fn reselect(&mut self, next: Vec<String>, cx: &mut Context<Self>) {
        let added: Vec<String> = next
            .iter()
            .filter(|id| !self.selected.contains(id))
            .cloned()
            .collect();
        let modules = self.modules().to_vec();

        for module in &modules {
            if added.contains(&module.id) {
                let mut values = defaults_of(module);

                values.extend(self.values.remove(&module.id).unwrap_or_default());
                self.values.insert(module.id.clone(), values);
            } else if !next.contains(&module.id) {
                self.values.remove(&module.id);
            }
        }

        self.selected = next;
        self.generate_for(&modules, &added, cx);
        cx.notify();
    }

    /// Drawn in the vault on selection, so the value never reaches the screen.
    fn generate_for(&mut self, modules: &[Module], added: &[String], cx: &mut Context<Self>) {
        let Some(server) = self.server.clone() else {
            return;
        };

        for module in modules.iter().filter(|module| added.contains(&module.id)) {
            for key in generated_keys_of(module) {
                let filled = self
                    .secrets
                    .get(&module.id)
                    .and_then(|marks| marks.get(&key))
                    .is_some_and(|mark| mark.filled);
                let held = self
                    .held
                    .get(&module.id)
                    .is_some_and(|keys| keys.contains(&key));

                if !(filled || held) {
                    Vault::global(cx).generate(&server, &module.id, &key);
                }
            }
        }

        self.secrets = Vault::global(cx).marks(&server);
    }

    /// Secrets are not restored; reselecting regenerates the generated ones.
    pub fn restore(&mut self, selected: &[String], values: Values, cx: &mut Context<Self>) {
        if self.view().is_none() {
            return;
        }

        self.values = values;

        let next = restored(self.modules(), selected, &self.installed);

        self.reselect(next, cx);
    }

    /// Held secrets are never redrawn: a new database password would lock restored projects out.
    pub fn adopt_restore(
        &mut self,
        selected: &[String],
        values: Values,
        held: BTreeMap<String, Vec<String>>,
        deferred: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        if self.view().is_none() {
            return;
        }

        self.deferred = deferred;
        self.held = held;
        self.restored_modules = selected.to_vec();
        self.values = values;

        let next = restored(self.modules(), selected, &self.installed);

        self.reselect(next, cx);
    }

    pub fn defer(&mut self, module: &str, later: bool, cx: &mut Context<Self>) {
        if later == self.deferred.iter().any(|one| one == module) {
            return;
        }

        if later {
            self.deferred.push(module.to_owned());
            self.refused.retain(|one| one.module != module);
        } else {
            self.deferred.retain(|one| one != module);
        }

        cx.notify();
    }

    pub fn toggle(&mut self, module: &str, cx: &mut Context<Self>) {
        let next = selection::toggle(
            self.modules(),
            &self.selected,
            module,
            &self.installed,
            self.probe.as_ref(),
        );

        self.reselect(next, cx);
    }

    /// `chosen` picks among the preset's mutually exclusive modules.
    pub fn use_preset(&mut self, preset: &str, chosen: Option<&str>, cx: &mut Context<Self>) {
        let Some(preset) = self
            .view()
            .and_then(|view| view.presets.iter().find(|one| one.id == preset))
        else {
            return;
        };

        let next = from_preset(
            self.modules(),
            &with_choice(preset, chosen),
            &self.installed,
            self.probe.as_ref(),
        );

        self.reselect(next, cx);
    }

    pub fn set_value(&mut self, module: &str, key: &str, value: Value, cx: &mut Context<Self>) {
        self.refused
            .retain(|problem| !(problem.module == module && problem.field == key));
        self.values
            .entry(module.to_owned())
            .or_default()
            .insert(key.to_owned(), value);
        self.touch(module, key, cx);
    }

    pub fn set_secret(&mut self, module: &str, key: &str, value: &str, cx: &mut Context<Self>) {
        let Some(server) = self.server.clone() else {
            return;
        };
        let declared = self.carries_secret(module, key);
        let vault = Vault::global(cx);

        if declared {
            vault.set(&server, module, key, value);
        }

        self.secrets = vault.marks(&server);
        cx.notify();
    }

    /// Checked against the catalogue, so a name invented on screen never becomes a vault slot.
    fn carries_secret(&self, module: &str, key: &str) -> bool {
        let root = key.split('.').next().unwrap_or(key);

        self.module(module)
            .and_then(|module| module.field(root))
            .is_some_and(|field| field.carries_secret())
    }

    pub fn generate(&mut self, module: &str, key: &str, cx: &mut Context<Self>) {
        let Some(server) = self.server.clone() else {
            return;
        };
        let declared = self.carries_secret(module, key);
        let vault = Vault::global(cx);

        if declared {
            vault.generate(&server, module, key);
        }

        self.secrets = vault.marks(&server);
        cx.notify();
    }

    /// The only time a secret reaches a screen: shown once by the caller, then dropped.
    pub fn reveal(&mut self, module: &str, key: &str, cx: &mut Context<Self>) -> Option<String> {
        let server = self.server.clone()?;
        let vault = Vault::global(cx);
        let value = vault.reveal(&server, module, key);

        self.secrets = vault.marks(&server);
        cx.notify();

        value
    }

    /// A refused install whose vault was emptied: marks still saying "filled" would resend without the secrets.
    pub fn drop_secrets(&mut self, cx: &mut Context<Self>) {
        self.secrets.clear();
        cx.notify();
    }

    pub fn typed_secrets(&self) -> bool {
        self.secrets
            .values()
            .any(|marks| marks.values().any(|mark| mark.filled))
    }

    /// A secret typed and kept for the run only, then forgotten when the flow closes.
    pub fn forget(&mut self, cx: &mut Context<Self>) {
        if let Some(server) = &self.server {
            Vault::global(cx).forget(server);
        }

        self.secrets.clear();
        cx.notify();
    }

    /// A machine just restored already holds what an absent connection would have given.
    pub fn restored(&self) -> bool {
        !self.restored_modules.is_empty()
    }

    /// The accounts connected on this computer, given again once the connections screen changed them.
    pub fn set_connected(&mut self, kinds: BTreeSet<String>, cx: &mut Context<Self>) {
        self.connected = kinds;
        cx.notify();
    }

    pub fn problems(&self) -> Vec<Problem> {
        let restored_kinds: BTreeSet<&str> = self
            .modules()
            .iter()
            .filter(|module| self.restored_modules.contains(&module.id))
            .filter_map(|module| module.connection.as_deref())
            .collect();
        let connected = |kind: &str| self.connected.contains(kind) || restored_kinds.contains(kind);
        let manifests = self
            .view()
            .map_or(&[][..], |view| view.manifests.as_slice());

        let mut problems = problems_of(
            manifests,
            &self.selected,
            &self.values,
            &self.secrets,
            &Weighing {
                connected: &connected,
                deferred: &self.deferred,
                held: &self.held,
            },
        );

        problems.extend(self.refused.iter().cloned());
        problems
    }

    /// Held back until touched or an install is attempted, so a fresh form is not all red.
    pub fn shown(&self) -> Vec<Problem> {
        self.problems()
            .into_iter()
            .filter(|problem| {
                self.attempted
                    || problem.code == "connection"
                    || self.touched.contains(&problem.key())
            })
            .collect()
    }

    pub fn touch(&mut self, module: &str, key: &str, cx: &mut Context<Self>) {
        self.touched.insert(format!("{module}.{key}"));
        cx.notify();
    }

    pub fn attempt(&mut self, cx: &mut Context<Self>) {
        self.attempted = true;
        cx.notify();
    }

    /// Managed values come from a connected account at install; no field here can answer them.
    pub fn note_problems(&mut self, problems: Vec<Problem>, cx: &mut Context<Self>) {
        let refused = problems
            .into_iter()
            .filter(|problem| {
                !self
                    .module(&problem.module)
                    .and_then(|module| module.field(&problem.field))
                    .is_some_and(|field| field.managed)
            })
            .collect();

        self.attempted = true;
        self.refused = refused;
        cx.notify();
    }

    pub fn refused(&self) -> &[Problem] {
        &self.refused
    }

    /// An agent too old to check, or a channel that does not answer, lets the install through: it re-checks.
    pub fn check(
        &mut self,
        modules: Vec<String>,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Vec<Problem>, &mut Context<Self>) + 'static,
    ) {
        let Some(server) = self.server.clone().filter(|_| !modules.is_empty()) else {
            done(self, Vec::new(), cx);
            return;
        };

        let client = Runtime::client(cx);
        let connected = managed::provided(cx);
        let manifests = self.modules().to_vec();
        let deferred = self.deferred.clone();
        let asked: Vec<String> = modules
            .iter()
            .filter(|id| !deferred.contains(id))
            .cloned()
            .collect();
        // Without the managed values, every field the app fills itself would read as missing.
        let weighing = cx.background_spawn(async move {
            connected.map_or_else(Map::new, |connected| {
                managed::weighed_values(&asked, &manifests, connected.as_ref())
            })
        });
        let config = self.config_of(&modules);
        let work = async move {
            let weighed = weighing.await;
            let params = json!({
                "config": managed::merged(config, &weighed),
                "modules": modules,
            });
            let mut checked = client
                .call::<Checked>(
                    &server,
                    "install.check",
                    deferring(params, &deferred),
                    Call::new(),
                )
                .await?;

            // The agent judged the connection without the secret the install will carry.
            checked.problems.retain(|problem| {
                problem.code != "connection" || !weighed.contains_key(&problem.module)
            });

            Ok::<_, CallError>(checked)
        };

        self.gesture(CHECK, cx, work, move |this, answer, cx| match answer {
            Ok(checked) => {
                this.note_problems(checked.problems, cx);

                let refused = this.refused.clone();

                done(this, refused, cx);
            }
            Err(_) => done(this, Vec::new(), cx),
        });
    }

    pub fn checking(&self) -> bool {
        self.pending.is(CHECK)
    }

    pub fn unreachable(&self) -> BTreeMap<String, Blocked> {
        selection::blocked(
            self.modules(),
            &self.selected,
            self.probe.as_ref(),
            &self.installed,
        )
    }

    pub fn warnings(&self) -> Vec<ResourceWarning> {
        selection::resource_warnings(self.modules(), &self.selected, self.probe.as_ref())
    }

    pub fn config(&self) -> Map<String, Value> {
        self.config_of(&self.selected)
    }

    fn config_of(&self, modules: &[String]) -> Map<String, Value> {
        modules
            .iter()
            .map(|id| {
                let values = self.values.get(id).cloned().unwrap_or_default();

                (id.clone(), Value::Object(values))
            })
            .collect()
    }

    pub fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.query = query;
        cx.notify();
    }

    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.server = None;
        self.catalog = None;
        self.installed.clear();
        self.probe = None;
        self.pending = Pending::default();
        self.clear_answers();
        cx.notify();
    }
}

/// Connections are weighed with the fields, so they are read with the catalogue, not when a field shows.
fn connected_here(cx: &App) -> BTreeSet<String> {
    let Some(folder) = Runtime::data_folder(cx) else {
        return BTreeSet::new();
    };
    let connections = data::connections::Connections::new(folder);

    data::connections::CONNECTION_KINDS
        .iter()
        .filter(|kind| connections.holds(kind))
        .map(|kind| (*kind).to_owned())
        .collect()
}

/// An agent older than `defer` refuses any request carrying it: its parameters are a closed shape.
pub fn deferring(mut params: Value, defer: &[String]) -> Value {
    if !defer.is_empty() {
        params["defer"] = json!(defer);
    }

    params
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
