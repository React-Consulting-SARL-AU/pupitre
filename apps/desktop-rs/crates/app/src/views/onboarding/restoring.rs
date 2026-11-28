//! Electron's `useRestore` as the onboarding drives it: the organization's backups, one taken on the new server,
//! its configuration handed to the catalogue, then its data.

use std::collections::BTreeMap;
use std::time::Instant;

use agent_client::CallError;
use contract::schema::{BackupPart, BackupRestoreDataResult};
use futures::StreamExt;
use futures::channel::mpsc::unbounded;
use gpui::{Context, Subscription, Task};
use platform::PlatformBackup;
use serde_json::{Value, json};

use super::machine::Event;
use super::restore::{RestoredSetup, restores};
use super::store::Onboarding;
use crate::stores::load::Load;
use crate::views::backups::words::part_key;
use crate::views::catalog::selection::Values;
use crate::views::catalog::store::Catalog;
use crate::views::install::progress::{ModuleProgress, record, step_of};

#[derive(Clone, Debug, PartialEq)]
pub enum SetupPhase {
    Idle,
    Running,
    Failed(CallError),
}

#[derive(Clone, Debug, PartialEq)]
pub enum DataPhase {
    Idle,
    Running,
    Done(BackupRestoreDataResult),
    Failed(CallError),
}

pub struct Restoring {
    pub backups: Load<Vec<PlatformBackup>>,
    pub setup: SetupPhase,
    pub data: DataPhase,
    pub steps: Vec<ModuleProgress>,
    pub restored: Option<RestoredSetup>,
    adopting: Option<Subscription>,
    listing: Option<Task<()>>,
    working: Option<Task<()>>,
}

impl Default for Restoring {
    fn default() -> Self {
        Self {
            backups: Load::Loading,
            setup: SetupPhase::Idle,
            data: DataPhase::Idle,
            steps: Vec::new(),
            restored: None,
            adopting: None,
            listing: None,
            working: None,
        }
    }
}

impl Restoring {
    /// What the shelf keeps of a taken backup, as Electron's `RestoredSetup` wrote it.
    pub fn shelved(&self) -> Value {
        self.restored.as_ref().map_or(
            Value::Null,
            |restored| json!({ "backupId": restored.backup_id, "parts": restored.parts }),
        )
    }

    /// A relaunch between the setup and the data finds the parts on the shelf.
    pub fn adopt_shelved(&mut self, shelved: &Value) {
        let Some(backup_id) = shelved.get("backupId").and_then(Value::as_str) else {
            return;
        };
        let parts: Vec<BackupPart> =
            serde_json::from_value(shelved["parts"].clone()).unwrap_or_default();

        self.restored = Some(RestoredSetup {
            backup_id: backup_id.to_owned(),
            parts,
            selected: Vec::new(),
            values: serde_json::Map::new(),
            held: serde_json::Map::new(),
            deferred: Vec::new(),
        });
    }
}

fn values_of(values: serde_json::Map<String, Value>) -> Values {
    values
        .into_iter()
        .filter_map(|(module, values)| match values {
            Value::Object(values) => Some((module, values)),
            _ => None,
        })
        .collect()
}

fn held_of(held: serde_json::Map<String, Value>) -> BTreeMap<String, Vec<String>> {
    held.into_iter()
        .map(|(module, keys)| (module, serde_json::from_value(keys).unwrap_or_default()))
        .collect()
}

impl Onboarding {
    /// Zero backups also when the platform could not say: the restore step is then never planned.
    pub fn list_backups(&mut self, cx: &mut Context<Self>) {
        let Some(restores) = restores(cx) else {
            return;
        };

        let listed = restores.list(cx);
        let sequence = self.sequence;

        self.restore.backups = Load::Loading;
        cx.notify();

        self.restore.listing = Some(cx.spawn(async move |this, cx| {
            let answer = listed.await;
            let any = answer.as_ref().is_ok_and(|backups| !backups.is_empty());

            let _ = this.update(cx, |onboarding, cx| {
                onboarding.restore.backups = Load::from_answer(answer);

                if onboarding.sequence == sequence {
                    onboarding.send(Event::BackupsListed { any }, cx);
                }

                cx.notify();
            });
        }));
    }

    pub fn restore_from(&mut self, backup_id: String, passphrase: String, cx: &mut Context<Self>) {
        let (Some(restores), Some(server)) = (restores(cx), self.machine.server_id.clone()) else {
            return;
        };

        if self.restore.setup == SetupPhase::Running {
            return;
        }

        let sequence = self.sequence;
        let taken = restores.setup(&server, &backup_id, passphrase, cx);

        self.restore.setup = SetupPhase::Running;
        cx.notify();

        self.restore.working = Some(cx.spawn(async move |this, cx| {
            let answer = taken.await;

            let _ = this.update(cx, |onboarding, cx| match answer {
                Err(error) => {
                    onboarding.restore.setup = SetupPhase::Failed(error);
                    cx.notify();
                }
                Ok(setup) if onboarding.sequence == sequence => {
                    onboarding.adopt_restore(&server, setup, cx);
                }
                Ok(_) => {}
            });
        }));
    }

    /// The catalogue read again for the machine, then the backup's choice laid over it.
    fn adopt_restore(&mut self, server: &str, setup: RestoredSetup, cx: &mut Context<Self>) {
        let catalog = Catalog::get(cx);
        let probe = self.probes.get(server).cloned();

        catalog.update(cx, |catalog, cx| {
            catalog.load(server, Vec::new(), probe, cx)
        });

        let mut held = Some(setup);

        self.restore.adopting = Some(cx.observe(&catalog, move |onboarding, catalog, cx| {
            if matches!(catalog.read(cx).catalog, Some(Load::Loading) | None) {
                return;
            }

            let Some(setup) = held.take() else {
                return;
            };

            catalog.update(cx, |catalog, cx| {
                catalog.adopt_restore(
                    &setup.selected,
                    values_of(setup.values.clone()),
                    held_of(setup.held.clone()),
                    setup.deferred.clone(),
                    cx,
                );
            });

            let backup_id = setup.backup_id.clone();

            onboarding.restore.adopting = None;
            onboarding.restore.setup = SetupPhase::Idle;
            onboarding.restore.restored = Some(setup);
            onboarding.send(Event::Restored { backup_id }, cx);
        }));
    }

    /// `parts` by key; `passphrase` only when the key taken at the setup left with a relaunch.
    pub fn bring_data(
        &mut self,
        parts: Vec<String>,
        passphrase: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let (Some(restores), Some(server)) = (restores(cx), self.machine.server_id.clone()) else {
            return;
        };
        let Some(backup_id) = self
            .restore
            .restored
            .as_ref()
            .map(|restored| restored.backup_id.clone())
        else {
            return;
        };

        if self.restore.data == DataPhase::Running {
            return;
        }

        let (events, mut heard) = unbounded();
        let brought = restores.data(&server, &backup_id, parts, passphrase, events, cx);

        self.restore.data = DataPhase::Running;
        self.restore.steps.clear();
        cx.notify();

        self.restore.working = Some(cx.spawn(async move |this, cx| {
            let listened = this.clone();
            let mut cx_events = cx.clone();
            let relay = async move {
                while let Some(event) = heard.next().await {
                    let Some((module, entry)) = step_of(&event, Instant::now()) else {
                        continue;
                    };

                    let _ = listened.update(&mut cx_events, |onboarding, cx| {
                        record(&mut onboarding.restore.steps, &module, entry);
                        cx.notify();
                    });
                }
            };
            let (answer, ()) = futures::join!(brought, relay);

            let _ = this.update(cx, |onboarding, cx| {
                onboarding.restore.data = match answer {
                    Ok(result) => DataPhase::Done(result),
                    Err(error) => DataPhase::Failed(error),
                };
                cx.notify();
            });
        }));
    }

    pub fn skip_data(&mut self, cx: &mut Context<Self>) {
        if let (Some(restores), Some(server)) = (restores(cx), self.machine.server_id.clone()) {
            restores.abort(&server, cx);
        }

        self.restore.data = DataPhase::Idle;
        self.restore.restored = None;
        self.restore.steps.clear();
        self.send(Event::DataSkipped, cx);
    }

    pub fn data_restored(&mut self, cx: &mut Context<Self>) {
        self.send(Event::DataRestored, cx);
    }

    pub fn skip_restore(&mut self, cx: &mut Context<Self>) {
        self.send(Event::RestoreSkipped, cx);
    }

    /// Every part goes unless unticked: Electron's choice starts full.
    pub fn part_keys(&self) -> Vec<String> {
        self.restore
            .restored
            .as_ref()
            .map(|restored| {
                restored
                    .parts
                    .iter()
                    .map(|part| part_key(part).to_owned())
                    .collect()
            })
            .unwrap_or_default()
    }
}
