//! Electron's `useRestore` behind its bridge, as the onboarding's restore and data steps ask it: a backup taken on a
//! new server, its configuration handed to the catalogue, then its data.

use std::rc::Rc;
use std::sync::Arc;

use agent_client::{Call, CallError};
use contract::schema::{BackupPart, BackupRestoreDataResult, ModuleConfigResult};
use contract::{AgentError, Event};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{App, Task};
use platform::PlatformBackup;
use serde_json::{Map, Value, json};

use crate::i18n::{Strings, t};
use crate::runtime::Runtime;
use crate::views::backups::connection::BackupConnection;
use crate::views::backups::problem::{Problem, worded};
use crate::views::backups::restore::{self, Restorer, Update};
use crate::views::onboarding::restore::{RestoredSetup, Restores, provide};

/// The code of the refusal that asks the passphrase again: the key taken at the setup left with a relaunch.
pub const PASSPHRASE_NEEDED: &str = "passphrase_needed";

/// The onboarding speaks the agent's refusals: ours are worded here, in the reader's language.
fn as_call(strings: &'static Strings, problem: Problem) -> CallError {
    if let Problem::Call(error) = problem {
        return error;
    }

    let (message, fix) = worded(strings, &problem);
    let code = if matches!(problem, Problem::PassphraseNeeded) {
        PASSPHRASE_NEEDED
    } else {
        "bad_request"
    };
    let mut error = AgentError::new(code, message);

    error.fix = fix;
    CallError::Agent(Box::new(error))
}

fn restorer(cx: &mut App) -> Restorer {
    let connection = BackupConnection::get(cx);

    Restorer {
        client: Runtime::client(cx),
        reach: connection.read(cx).reach().clone(),
        executor: cx.background_executor().clone(),
    }
}

struct BackupRestores;

impl Restores for BackupRestores {
    fn list(&self, cx: &mut App) -> Task<Result<Vec<PlatformBackup>, CallError>> {
        let restorer = restorer(cx);
        let strings = t(cx);

        cx.spawn(async move |_| {
            restorer
                .organization_backups()
                .await
                .map_err(|problem| as_call(strings, problem))
        })
    }

    fn setup(
        &self,
        server: &str,
        backup_id: &str,
        passphrase: String,
        cx: &mut App,
    ) -> Task<Result<RestoredSetup, CallError>> {
        let restorer = restorer(cx);
        let strings = t(cx);
        let (server, backup_id) = (server.to_owned(), backup_id.to_owned());

        cx.spawn(async move |cx| {
            let (updates, _) = unbounded::<Update>();
            let (setup, unlocked) = restorer
                .setup(&server, &backup_id, passphrase, false, false, updates)
                .await
                .map_err(|problem| as_call(strings, problem))?;
            let mut values = Map::new();
            let mut held = Map::new();

            for id in setup.modules.iter().filter(|id| !setup.defer.contains(id)) {
                let recorded = restorer
                    .client
                    .call::<ModuleConfigResult>(
                        &server,
                        "module.config",
                        json!({ "id": id }),
                        Call::new(),
                    )
                    .await?;

                values.insert(
                    id.clone(),
                    Value::Object(recorded.values.into_iter().collect()),
                );
                held.insert(id.clone(), Value::from(recorded.secrets));
            }

            cx.update(|cx| restore::remember(&server, unlocked, cx));

            Ok(RestoredSetup {
                backup_id: setup.id,
                parts: setup
                    .parts
                    .into_iter()
                    .filter(|part| !matches!(part, BackupPart::Setup(_)))
                    .collect(),
                selected: setup.modules,
                values,
                held,
                deferred: setup.defer,
            })
        })
    }

    fn data(
        &self,
        server: &str,
        backup_id: &str,
        parts: Vec<String>,
        passphrase: Option<String>,
        events: UnboundedSender<Event>,
        cx: &mut App,
    ) -> Task<Result<BackupRestoreDataResult, CallError>> {
        let restorer = restorer(cx);
        let strings = t(cx);
        let recalled = restore::recall(server, cx)
            .filter(|unlocked| unlocked.backup.declaration.id == backup_id);
        let (server, backup_id) = (server.to_owned(), backup_id.to_owned());

        cx.spawn(async move |cx| {
            let unlocked = match (recalled, passphrase) {
                (Some(unlocked), _) => unlocked,
                (None, Some(passphrase)) => Arc::new(
                    restorer
                        .unlock(&backup_id, passphrase)
                        .await
                        .map_err(|problem| as_call(strings, problem))?,
                ),
                (None, None) => return Err(as_call(strings, Problem::PassphraseNeeded)),
            };
            let (updates, mut heard) = unbounded::<Update>();
            let relay = async move {
                while let Some(update) = heard.next().await {
                    if let Update::Event(event) = update {
                        let _ = events.unbounded_send(event);
                    }
                }
            };
            let (answer, ()) =
                futures::join!(restorer.data(&server, parts, unlocked, updates), relay);
            let answer = answer.map_err(|problem| as_call(strings, problem))?;

            cx.update(|cx| restore::forget(&server, cx));

            Ok(answer)
        })
    }

    fn abort(&self, server: &str, cx: &mut App) {
        let restorer = restorer(cx);
        let server = server.to_owned();

        cx.spawn(async move |cx| {
            if restorer.abort(&server).await.is_ok() {
                cx.update(|cx| restore::forget(&server, cx));
            }
        })
        .detach();
    }
}

/// Lays the restore where the onboarding looks for it; called once at start.
pub fn provide_restores(cx: &mut App) {
    provide(Rc::new(BackupRestores), cx);
}
