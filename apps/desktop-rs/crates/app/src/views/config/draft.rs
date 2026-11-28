//! Electron's service configuration draft (`stores/services.ts`): one installed service read on the values the
//! server recorded, changed here, then applied as a whole. Each page that embeds one owns its own.

use agent_client::{Call, CallError};
use gpui::{App, AppContext, Context, Entity, Subscription, Task};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::runtime::Runtime;
use crate::views::catalog::manifest::CatalogView;
use crate::views::catalog::selection::defaults_of;
use crate::views::catalog::store::{Adopted, Catalog};
use crate::views::install::store::{Install, InstallState};

pub enum DraftState {
    Reading,
    Ready,
    Failed(CallError),
}

#[derive(Deserialize)]
struct Recorded {
    #[serde(default)]
    values: Map<String, Value>,
    /// Names only: the server never says a secret back.
    #[serde(default)]
    secrets: Vec<String>,
}

struct Read {
    view: CatalogView,
    recorded: Recorded,
}

pub struct ModuleDraft {
    server: String,
    module: String,
    pub state: DraftState,
    /// The recorded values completed by the manifest's defaults: what "nothing changed" means.
    baseline: Map<String, Value>,
    applying: bool,
    /// Bumped whenever the values are put back from outside the fields, so a form draws its lines again.
    revision: u64,
    answers: Entity<Catalog>,
    run: Entity<Install>,
    reading: Option<Task<()>>,
    _observed: [Subscription; 2],
}

fn same(left: Option<&Value>, right: Option<&Value>) -> bool {
    left.unwrap_or(&Value::Null) == right.unwrap_or(&Value::Null)
}

fn unknown(module: &str) -> CallError {
    CallError::Shape {
        cmd: "catalog".to_owned(),
        detail: format!("no service {module} in the catalogue"),
    }
}

impl ModuleDraft {
    /// `configured` false: the service was installed for later and still owes its generated passwords.
    pub fn open(server: &str, module: &str, configured: bool, cx: &mut App) -> Entity<Self> {
        let answers = Catalog::apart(cx);
        let run = Install::on(answers.clone(), cx);

        cx.new(|cx| {
            let observed = [
                cx.observe(&answers, |_, _, cx| cx.notify()),
                cx.observe(&run, |draft: &mut Self, _, cx| draft.run_moved(cx)),
            ];
            let mut draft = Self {
                server: server.to_owned(),
                module: module.to_owned(),
                state: DraftState::Reading,
                baseline: Map::new(),
                applying: false,
                revision: 0,
                answers,
                run,
                reading: None,
                _observed: observed,
            };

            draft.read(None, !configured, cx);
            draft
        })
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The answers under the fields: values, marks, problems and what the server refused.
    pub fn answers(&self) -> &Entity<Catalog> {
        &self.answers
    }

    /// The run an Apply started: its steps while it works, then its verdict.
    pub fn run(&self) -> &Entity<Install> {
        &self.run
    }

    pub fn value(&self, key: &str, cx: &App) -> Option<Value> {
        self.answers
            .read(cx)
            .values
            .get(&self.module)
            .and_then(|values| values.get(key))
            .cloned()
    }

    pub fn set_value(&mut self, key: &str, value: Value, cx: &mut Context<Self>) {
        let module = self.module.clone();

        self.answers
            .update(cx, |answers, cx| answers.set_value(&module, key, value, cx));
    }

    /// A typed or generated secret counts: the server would take it at the next Apply.
    pub fn dirty(&self, cx: &App) -> bool {
        if !matches!(self.state, DraftState::Ready) {
            return false;
        }

        let answers = self.answers.read(cx);

        if answers.typed_secrets() {
            return true;
        }

        let empty = Map::new();
        let values = answers.values.get(&self.module).unwrap_or(&empty);

        values
            .keys()
            .chain(self.baseline.keys())
            .any(|key| !same(values.get(key), self.baseline.get(key)))
    }

    /// Checking with the server, or installing.
    pub fn applying(&self, cx: &App) -> bool {
        self.applying || self.answers.read(cx).checking()
    }

    pub fn discard(&mut self, cx: &mut Context<Self>) {
        let (module, baseline) = (self.module.clone(), self.baseline.clone());

        self.revision += 1;
        self.answers
            .update(cx, |answers, cx| answers.revert(&module, baseline, cx));
    }

    /// The form's own refusals first, then the server's, then the run. An untyped secret is not sent: the
    /// server keeps the one it holds.
    pub fn reconfigure(&mut self, cx: &mut Context<Self>) {
        self.answers.update(cx, |answers, cx| answers.attempt(cx));

        if !self.answers.read(cx).problems().is_empty() {
            return;
        }

        let draft = cx.entity().downgrade();
        let module = self.module.clone();

        self.answers.update(cx, |answers, cx| {
            answers.check(vec![module], cx, move |_, refused, cx| {
                if !refused.is_empty() {
                    return;
                }

                // Deferred: the run reads these answers, which are still being written here.
                cx.defer(move |cx| {
                    let _ = draft.update(cx, |draft, cx| draft.start(cx));
                });
            });
        });
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let server = self.server.clone();
        let module = self.module.clone();
        // Sent whole: the agent replaces a module's configuration, it never merges.
        let config = self.answers.read(cx).config();

        self.applying = true;
        self.run.update(cx, |run, cx| {
            run.start(&server, vec![module], config, Vec::new(), cx);
        });
        cx.notify();
    }

    fn run_moved(&mut self, cx: &mut Context<Self>) {
        let run = self.run.read(cx);
        let applied =
            matches!(&run.state, InstallState::Done { result, .. } if result.failed.is_empty());

        if self.applying && !run.working() {
            self.applying = false;

            if applied {
                let kept = self
                    .answers
                    .read(cx)
                    .values
                    .get(&self.module)
                    .cloned()
                    .unwrap_or_default();

                self.read(Some(kept), false, cx);
            }
        }

        cx.notify();
    }

    /// `kept`: after an Apply, what was just sent stands where an older agent recorded nothing.
    fn read(&mut self, kept: Option<Map<String, Value>>, owed: bool, cx: &mut Context<Self>) {
        let client = Runtime::client(cx);
        let (server, module) = (self.server.clone(), self.module.clone());

        self.reading = Some(cx.spawn(async move |this, cx| {
            let answer: Result<Read, CallError> = async {
                let catalog = client
                    .request(&server, "catalog", Some(json!({})), Call::new())
                    .await?;
                let view = CatalogView::read(catalog).map_err(|error| CallError::Shape {
                    cmd: "catalog".to_owned(),
                    detail: error.to_string(),
                })?;
                let recorded = client
                    .call::<Recorded>(
                        &server,
                        "module.config",
                        json!({ "id": module }),
                        Call::new(),
                    )
                    .await?;

                Ok(Read { view, recorded })
            }
            .await;

            let _ = this.update(cx, |draft, cx| draft.adopt(answer, kept, owed, cx));
        }));
    }

    /// What the server would have recorded, laid in as its answer: a screenshot shows the draft it really reads.
    #[cfg(test)]
    pub fn adopt_recorded(
        &mut self,
        view: CatalogView,
        values: Map<String, Value>,
        cx: &mut Context<Self>,
    ) {
        let recorded = Recorded {
            values,
            secrets: Vec::new(),
        };

        self.adopt(Ok(Read { view, recorded }), None, false, cx);
    }

    fn adopt(
        &mut self,
        answer: Result<Read, CallError>,
        kept: Option<Map<String, Value>>,
        owed: bool,
        cx: &mut Context<Self>,
    ) {
        let read = answer.and_then(|read| match read.view.module(&self.module) {
            Some(manifest) => {
                let defaults = kept.unwrap_or_else(|| defaults_of(manifest));

                Ok((defaults, read))
            }
            None => Err(unknown(&self.module)),
        });

        match read {
            Err(error) => self.state = DraftState::Failed(error),
            Ok((mut baseline, read)) => {
                baseline.extend(read.recorded.values);

                let (server, module) = (self.server.clone(), self.module.clone());
                let answers = Adopted {
                    values: baseline.clone(),
                    held: read.recorded.secrets,
                    owed,
                };

                self.baseline = baseline;
                self.revision += 1;
                self.state = DraftState::Ready;
                self.answers.update(cx, |store, cx| {
                    store.adopt_module(&server, read.view, &module, answers, cx);
                });
            }
        }

        cx.notify();
    }
}

#[cfg(test)]
#[path = "draft_tests.rs"]
mod tests;
