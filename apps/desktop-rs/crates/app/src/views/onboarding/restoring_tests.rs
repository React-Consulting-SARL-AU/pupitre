use std::cell::RefCell;
use std::rc::Rc;

use agent_client::CallError;
use contract::schema::{BackupPart, BackupRestoreDataResult};
use contract::{AgentError, Event as AgentEvent};
use futures::channel::mpsc::UnboundedSender;
use gpui::{App, Task, TestAppContext};
use platform::PlatformBackup;
use serde_json::json;

use super::flow::OnboardingFlow;
use super::machine::Step;
use super::restore::{RestoredSetup, Restores, provide};
use super::restoring::{DataPhase, SetupPhase};
use super::store::Onboarding;
use crate::i18n::Locale;
use crate::testing::{self, settle};
use crate::views::backups::restore_flow::PASSPHRASE_NEEDED;
use crate::views::servers::ServersArea;

const BACKUP: &str = "bk-1";

fn parts() -> Vec<BackupPart> {
    serde_json::from_value(json!([
        { "kind": "home", "key": "home", "bytes": 10, "sha256": "a", "paths": [] },
        { "kind": "path", "key": "path:www", "bytes": 10, "sha256": "b", "path": "www" },
    ]))
    .unwrap_or_default()
}

/// The backups lot's restore as the onboarding asks it, answering at once.
#[derive(Default)]
struct Fake {
    data_refusal: RefCell<Option<CallError>>,
    asked: RefCell<Vec<(Vec<String>, Option<String>)>>,
    aborted: RefCell<usize>,
}

impl Restores for Fake {
    fn list(&self, _: &mut App) -> Task<Result<Vec<PlatformBackup>, CallError>> {
        Task::ready(Ok(Vec::new()))
    }

    fn setup(
        &self,
        _: &str,
        backup_id: &str,
        _: String,
        _: &mut App,
    ) -> Task<Result<RestoredSetup, CallError>> {
        Task::ready(Ok(RestoredSetup {
            backup_id: backup_id.to_owned(),
            parts: parts(),
            selected: vec!["db.postgres".to_owned()],
            values: serde_json::Map::new(),
            held: serde_json::Map::new(),
            deferred: Vec::new(),
        }))
    }

    fn data(
        &self,
        _: &str,
        _: &str,
        parts: Vec<String>,
        passphrase: Option<String>,
        _: UnboundedSender<AgentEvent>,
        _: &mut App,
    ) -> Task<Result<BackupRestoreDataResult, CallError>> {
        self.asked.borrow_mut().push((parts.clone(), passphrase));

        if let Some(error) = self.data_refusal.borrow_mut().take() {
            return Task::ready(Err(error));
        }

        Task::ready(Ok(BackupRestoreDataResult {
            failed: Vec::new(),
            restored: parts,
            started: vec!["shop".to_owned()],
            warnings: Vec::new(),
        }))
    }

    fn abort(&self, _: &str, _: &mut App) {
        *self.aborted.borrow_mut() += 1;
    }
}

fn at_restore(cx: &mut TestAppContext) -> (gpui::Entity<Onboarding>, Rc<Fake>) {
    cx.update(|cx| testing::app(Locale::En, cx));

    let fake = Rc::new(Fake::default());
    let onboarding = cx.update(Onboarding::get);
    let server = cx.update(|cx| {
        ServersArea::get(cx)
            .read(cx)
            .servers()
            .first()
            .map(|server| server.id.clone())
            .unwrap_or_default()
    });

    cx.update(|cx| provide(fake.clone(), cx));
    onboarding.update(cx, |onboarding, cx| {
        onboarding.begin(&server, cx);
        onboarding.machine.step = Some(Step::Restore);
        cx.notify();
    });
    settle(&cx.executor());

    (onboarding, fake)
}

#[gpui::test]
fn a_taken_backup_hands_its_parts_to_the_data_step_and_goes_on_to_the_catalogue(
    cx: &mut TestAppContext,
) {
    let (onboarding, _) = at_restore(cx);

    onboarding.update(cx, |onboarding, cx| {
        onboarding.restore_from(BACKUP.to_owned(), "a passphrase".to_owned(), cx);
        assert_eq!(onboarding.restore.setup, SetupPhase::Running);
    });
    settle(&cx.executor());

    onboarding.read_with(cx, |onboarding, _| {
        assert_eq!(onboarding.restore.setup, SetupPhase::Idle);
        assert_eq!(onboarding.machine.restored.as_deref(), Some(BACKUP));
        assert_eq!(onboarding.machine.step, Some(Step::Catalog));
        assert_eq!(onboarding.part_keys(), vec!["home", "path:www"]);
        assert_eq!(onboarding.restore.shelved()["backupId"], json!(BACKUP));
    });
}

#[gpui::test]
fn the_data_comes_back_for_the_parts_asked_then_the_onboarding_finishes(cx: &mut TestAppContext) {
    let (onboarding, fake) = at_restore(cx);

    onboarding.update(cx, |onboarding, cx| {
        onboarding.restore_from(BACKUP.to_owned(), "a passphrase".to_owned(), cx);
    });
    settle(&cx.executor());
    onboarding.update(cx, |onboarding, cx| {
        onboarding.machine.step = Some(Step::Data);
        onboarding.bring_data(vec!["home".to_owned()], None, cx);
    });
    settle(&cx.executor());

    onboarding.read_with(cx, |onboarding, _| {
        assert!(matches!(&onboarding.restore.data, DataPhase::Done(result) if result.restored == ["home"]));
    });
    assert_eq!(
        fake.asked.borrow().as_slice(),
        [(vec!["home".to_owned()], None)]
    );

    onboarding.update(cx, |onboarding, cx| onboarding.data_restored(cx));
    onboarding.read_with(cx, |onboarding, _| {
        assert_eq!(onboarding.machine.step, Some(Step::Done))
    });
}

#[gpui::test]
fn a_key_lost_with_a_relaunch_asks_the_passphrase_and_skipping_lets_the_backup_go(
    cx: &mut TestAppContext,
) {
    let (onboarding, fake) = at_restore(cx);

    *fake.data_refusal.borrow_mut() = Some(CallError::Agent(Box::new(AgentError::new(
        PASSPHRASE_NEEDED,
        "type it again",
    ))));
    onboarding.update(cx, |onboarding, cx| {
        onboarding.restore_from(BACKUP.to_owned(), "a passphrase".to_owned(), cx);
    });
    settle(&cx.executor());
    onboarding.update(cx, |onboarding, cx| {
        onboarding.machine.step = Some(Step::Data);
        onboarding.bring_data(onboarding.part_keys(), None, cx);
    });
    settle(&cx.executor());

    onboarding.read_with(cx, |onboarding, _| {
        assert!(matches!(&onboarding.restore.data, DataPhase::Failed(CallError::Agent(error)) if error.code == PASSPHRASE_NEEDED));
    });

    onboarding.update(cx, |onboarding, cx| onboarding.skip_data(cx));

    assert_eq!(*fake.aborted.borrow(), 1);
    onboarding.read_with(cx, |onboarding, _| {
        assert!(onboarding.restore.restored.is_none());
        assert_eq!(onboarding.machine.step, Some(Step::Done));
    });
}

#[gpui::test]
fn the_restore_and_data_steps_draw(cx: &mut TestAppContext) {
    let (onboarding, _) = at_restore(cx);
    let (flow, cx) = cx.add_window_view(|_, cx| OnboardingFlow::new(cx));

    onboarding.update(cx, |onboarding, cx| {
        onboarding.restore_from(BACKUP.to_owned(), "a passphrase".to_owned(), cx);
    });
    settle(&cx.executor());

    for step in [Step::Restore, Step::Data] {
        onboarding.update(cx, |onboarding, cx| {
            onboarding.machine.step = Some(step);
            cx.notify();
        });
        flow.update(cx, |_, cx| cx.notify());
        settle(&cx.executor());
    }
}
