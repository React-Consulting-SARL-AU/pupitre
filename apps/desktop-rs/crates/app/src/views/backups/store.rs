use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use agent_client::{AgentClient, Call, CallError};
use contract::Event;
use contract::schema::{
    BackupDeleteParams, BackupDeleteResult, BackupRunParams, BackupRunResult, BackupStatusResult,
};
use futures::StreamExt;
use gpui::{Context, Task};
use serde::Deserialize;

use crate::stores::load::Load;
use crate::stores::pending::{Gestures, Pending};

/// A scheduled backup starts on its own, so the state is read again while the page is open.
pub const STATUS_POLL: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Counts {
    pub databases: usize,
    pub projects: usize,
    pub paths: usize,
    pub home: bool,
}

/// What the console lists of one backup (`PlatformBackup`): sizes and counts, never a name it holds.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Listed {
    pub id: String,
    pub created_at: String,
    #[serde(default)]
    pub name: Option<String>,
    pub trigger: Trigger,
    pub bytes: u64,
    pub counts: Counts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Trigger {
    Manual,
    Schedule,
}

/// The console's list of a server's backups; the agent declares them there, the app only reads.
pub trait Platform {
    fn backups(&self, server: &str) -> Result<Vec<Listed>, CallError>;

    /// What the agent tells the console after a run or a deletion, so a console held in memory follows.
    fn declared(&self, server: &str, run: &BackupRunResult, name: Option<&str>);

    fn forgotten(&self, server: &str, id: &str);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub step: String,
    pub status: String,
    pub message: Option<String>,
}

pub enum Run {
    Idle,
    Running,
    Done(BackupRunResult),
    Failed(CallError),
}

/// One server's Backups page: what the agent and the console said, and the gestures out.
pub struct BackupsPage {
    client: Arc<AgentClient>,
    platform: Option<Rc<dyn Platform>>,
    pub server: String,
    pub status: Load<BackupStatusResult>,
    pub list: Option<Load<Vec<Listed>>>,
    pub run: Run,
    pub steps: Vec<Step>,
    pub problem: Option<CallError>,
    pub naming: bool,
    pending: Pending,
    run_task: Option<Task<()>>,
    events_task: Option<Task<()>>,
    status_task: Option<Task<()>>,
    poll: Option<Task<()>>,
}

impl Gestures for BackupsPage {
    fn pending(&mut self) -> &mut Pending {
        &mut self.pending
    }
}

impl BackupsPage {
    pub fn new(
        client: Arc<AgentClient>,
        platform: Option<Rc<dyn Platform>>,
        server: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut page = Self {
            client,
            list: platform.as_ref().map(|_| Load::Loading),
            platform,
            server,
            status: Load::Loading,
            run: Run::Idle,
            steps: Vec::new(),
            problem: None,
            naming: false,
            pending: Pending::default(),
            run_task: None,
            events_task: None,
            status_task: None,
            poll: None,
        };

        page.read(cx);
        page
    }

    pub fn configured(&self) -> bool {
        self.status.ready().is_some_and(|status| status.configured)
    }

    pub fn running(&self) -> bool {
        matches!(self.run, Run::Running)
    }

    pub fn removing(&self, id: &str) -> bool {
        self.pending.is(&remove_key(id))
    }

    pub fn busy(&self) -> bool {
        self.running() || self.pending.any()
    }

    pub fn read(&mut self, cx: &mut Context<Self>) {
        self.read_status(false, cx);
        self.read_list(cx);
    }

    pub fn ask_name(&mut self, naming: bool, cx: &mut Context<Self>) {
        self.naming = naming;
        cx.notify();
    }

    /// The steps arrive while the run goes on; the answer closes it, then the state and the list are read again.
    pub fn run_now(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        if self.running() {
            return;
        }

        self.naming = false;
        self.run = Run::Running;
        self.steps.clear();
        cx.notify();

        let client = self.client.clone();
        let server = self.server.clone();
        let (sender, mut events) = futures::channel::mpsc::unbounded::<Event>();
        let params = BackupRunParams {
            databases: None,
            name: name.clone(),
            projects: None,
        };

        let call = async move {
            client
                .call::<BackupRunResult>(
                    &server,
                    "backup.run",
                    params,
                    Call::new().on_event(move |event| {
                        let _ = sender.unbounded_send(event);
                    }),
                )
                .await
        };

        self.events_task = Some(cx.spawn(async move |this, cx| {
            while let Some(event) = events.next().await {
                let _ = this.update(cx, |page, cx| page.note(&event, cx));
            }
        }));

        self.run_task = Some(cx.spawn(async move |this, cx| {
            let answer = call.await;

            let _ = this.update(cx, |page, cx| {
                if let (Ok(result), Some(platform)) = (&answer, &page.platform) {
                    platform.declared(&page.server, result, name.as_deref());
                }

                page.run = match answer {
                    Ok(result) => Run::Done(result),
                    Err(error) => Run::Failed(error),
                };
                page.read(cx);
            });
        }));
    }

    pub fn dismiss_run(&mut self, cx: &mut Context<Self>) {
        self.run = Run::Idle;
        self.steps.clear();
        cx.notify();
    }

    pub fn remove(&mut self, id: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let server = self.server.clone();
        let params = BackupDeleteParams { id: id.clone() };

        self.problem = None;

        let work = async move {
            client
                .call::<BackupDeleteResult>(&server, "backup.delete", params, Call::new())
                .await
        };

        self.gesture(remove_key(&id), cx, work, move |page, answer, cx| {
            match answer {
                Ok(_) => {
                    if let Some(platform) = &page.platform {
                        platform.forgotten(&page.server, &id);
                    }
                }
                Err(error) => page.problem = Some(error),
            }

            page.read_list(cx);
        });
    }

    /// A missed beat keeps what was read rather than flickering to a refusal.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.read_status(true, cx);
    }

    fn read_status(&mut self, quiet: bool, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let server = self.server.clone();
        let was_running = self.status.ready().is_some_and(|status| status.running);

        if !quiet && self.status.refusal().is_some() {
            self.status = Load::Loading;
        }

        self.status_task = Some(cx.spawn(async move |this, cx| {
            let answer = client
                .call::<BackupStatusResult>(&server, "backup.status", (), Call::new().polled())
                .await;

            let _ = this.update(cx, |page, cx| {
                let held = page.status.ready().is_some();

                match answer {
                    Err(_) if quiet && held => return,
                    Ok(status) => {
                        let ended = was_running && !status.running;

                        page.status = Load::Ready(status);

                        if ended {
                            page.read_list(cx);
                        }
                    }
                    Err(error) => page.status = Load::Refused(error),
                }

                page.follow_status(cx);
                cx.notify();
            });
        }));
    }

    fn read_list(&mut self, cx: &mut Context<Self>) {
        let Some(platform) = &self.platform else {
            return;
        };

        self.list = Some(Load::from_answer(platform.backups(&self.server)));
        cx.notify();
    }

    fn follow_status(&mut self, cx: &mut Context<Self>) {
        if !self.configured() {
            self.poll = None;
            return;
        }

        if self.poll.is_some() {
            return;
        }

        self.poll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(STATUS_POLL).await;

                if this.update(cx, |page, cx| page.refresh(cx)).is_err() {
                    break;
                }
            }
        }));
    }

    pub(super) fn note(&mut self, event: &Event, cx: &mut Context<Self>) {
        if event.event != "step" {
            return;
        }

        let (Some(step), Some(status)) = (event.text("step"), event.text("status")) else {
            return;
        };

        let entry = Step {
            step: step.to_owned(),
            status: status.to_owned(),
            message: event.text("message").map(str::to_owned),
        };
        let open = self
            .steps
            .iter()
            .rposition(|held| held.step == entry.step && held.status == "start");

        match open {
            Some(index) if entry.status != "start" => self.steps[index] = entry,
            _ => self.steps.push(entry),
        }

        cx.notify();
    }
}

fn remove_key(id: &str) -> String {
    format!("remove:{id}")
}
