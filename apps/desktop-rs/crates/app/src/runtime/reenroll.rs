//! Electron's `reenroll-run.ts`: a server the platform no longer licenses is enrolled again once the right is back,
//! with a fresh token traded by the agent itself.

use std::path::PathBuf;
use std::sync::Arc;

use agent_client::{AgentClient, Call, CallError};
use contract::AgentError;
use data::host_keys::{SystemSsh, ed25519_fingerprint};
use data::servers::ServersStore;
use data::ssh_config::app_ssh_paths;
use futures::FutureExt;
use futures::future::LocalBoxFuture;
use gpui::{App, AppContext, BackgroundExecutor, Context, Entity, Global, Task};
use platform::{Account, enroll_input};
use serde_json::json;

use crate::i18n::spoken;
use crate::runtime::Runtime;
use crate::runtime::delivery::{note_grant, refused};
use crate::runtime::folder::SERVERS_FILE;
use crate::stores::account::AccountArea;
use crate::stores::snapshot::Snapshot;
use crate::views::scaffold::account_said;

/// Each step of the repair, so a test stands in for the platform and the agent.
pub trait ReenrollSteps {
    fn guard(&self) -> Result<(), CallError>;
    /// The platform's id of the server, its grant noted.
    fn enroll(&self, arch: String) -> LocalBoxFuture<'_, Result<String, CallError>>;
    fn token(&self, platform_server_id: &str) -> Option<String>;
    fn send(&self, token: String) -> LocalBoxFuture<'_, Result<(), CallError>>;
}

/// The guard first: the platform would refuse anyway, and the account's wording is the clearer one.
pub async fn reenroll(steps: &impl ReenrollSteps, arch: String) -> Result<(), CallError> {
    steps.guard()?;

    let platform_id = steps.enroll(arch).await?;
    let words = &spoken().strings().onboarding;
    let token = steps.token(&platform_id).ok_or_else(|| {
        CallError::Agent(Box::new(
            AgentError::new("internal", words.refusal_enrollment_none)
                .with_fix(words.refusal_enrollment_none_fix),
        ))
    })?;

    steps.send(token).await
}

fn account_refused(error: &platform::AccountError) -> CallError {
    let (message, fix) = account_said(spoken().strings(), error);
    let refusal = AgentError::new(error.code(), message);

    CallError::Agent(Box::new(match fix {
        Some(fix) => refusal.with_fix(fix),
        None => refusal,
    }))
}

struct SystemSteps {
    server: String,
    folder: PathBuf,
    home: PathBuf,
    account: Arc<Account>,
    client: Arc<AgentClient>,
    agent_platform_url: String,
    executor: BackgroundExecutor,
}

impl ReenrollSteps for SystemSteps {
    fn guard(&self) -> Result<(), CallError> {
        self.account
            .guard()
            .map(|_| ())
            .map_err(|error| account_refused(&error))
    }

    fn enroll(&self, arch: String) -> LocalBoxFuture<'_, Result<String, CallError>> {
        let (account, folder, home, server) = (
            self.account.clone(),
            self.folder.clone(),
            self.home.clone(),
            self.server.clone(),
        );

        self.executor
            .spawn(async move {
                let words = &spoken().strings().shell;
                let Some(device) = account.state().view.device else {
                    return Err(CallError::Agent(Box::new(
                        AgentError::new("bad_request", words.restricted_no_device)
                            .with_fix(words.restricted_no_device_fix),
                    )));
                };
                let held = ServersStore::open(folder.join(SERVERS_FILE))
                    .ok()
                    .and_then(|store| store.by_id(&server).cloned())
                    .ok_or_else(|| refused("bad_request", format!("no server {server}")))?;
                let fingerprint = ed25519_fingerprint(
                    &SystemSsh,
                    &held.host,
                    held.port,
                    &app_ssh_paths(&folder, &home),
                );
                let enrolled = account
                    .enroll(&enroll_input(&held, &arch, &device.id, fingerprint))
                    .map_err(|error| account_refused(&error))?;

                note_grant(&folder, &server, &enrolled.server_id);

                Ok(enrolled.server_id)
            })
            .boxed_local()
    }

    fn token(&self, platform_server_id: &str) -> Option<String> {
        self.account.take_enrollment_token(platform_server_id)
    }

    fn send(&self, token: String) -> LocalBoxFuture<'_, Result<(), CallError>> {
        self.client
            .request(
                &self.server,
                "enroll",
                Some(json!({ "platform_url": self.agent_platform_url, "secrets_stdin": true })),
                Call::new().secrets(json!({ "enrollment_token": token })),
            )
            .map(|answer| answer.map(|_| ()))
            .boxed_local()
    }
}

#[derive(Clone, Debug, Default)]
pub enum Repair {
    #[default]
    Idle,
    Running(String),
    Done(String),
    Failed(String, CallError),
}

/// The repair in progress or its outcome, for the server it was asked on.
#[derive(Default)]
pub struct Reenroll {
    pub repair: Repair,
    running: Option<Task<()>>,
}

struct Held(Entity<Reenroll>);

impl Global for Held {}

impl Reenroll {
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let reenroll = cx.new(|_| Self::default());

        cx.set_global(Held(reenroll.clone()));
        reenroll
    }

    /// What the repair of `server` came to; another server's says nothing here.
    pub fn of(&self, server: &str) -> Repair {
        match &self.repair {
            Repair::Running(held) | Repair::Done(held) | Repair::Failed(held, _)
                if held == server =>
            {
                self.repair.clone()
            }
            _ => Repair::Idle,
        }
    }

    /// `arch`: the machine's, from its snapshot.
    pub fn repair(&mut self, server: &str, arch: String, cx: &mut Context<Self>) {
        let Some(folder) = Runtime::data_folder(cx) else {
            return;
        };
        let account = AccountArea::get(cx).read(cx).platform();
        let runtime = Runtime::get(cx);
        let steps = SystemSteps {
            server: server.to_owned(),
            folder,
            home: runtime.home.clone(),
            account,
            client: runtime.client.clone(),
            agent_platform_url: runtime.platform.agent_platform_url(),
            executor: cx.background_executor().clone(),
        };
        let server = server.to_owned();

        self.repair = Repair::Running(server.clone());
        cx.notify();

        self.running = Some(cx.spawn(async move |this, cx| {
            let answer = reenroll(&steps, arch).await;

            let _ = this.update(cx, |reenroll, cx| {
                reenroll.repair = match answer {
                    Ok(()) => Repair::Done(server),
                    Err(error) => Repair::Failed(server, error),
                };
                reenroll.running = None;
                Snapshot::get(cx).update(cx, |snapshot, cx| snapshot.reread(cx));
                cx.notify();
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use futures::executor::block_on;
    use futures::future::ready;

    use super::*;

    #[derive(Default)]
    struct Fake {
        refuse: bool,
        no_token: bool,
        seen: RefCell<Vec<String>>,
    }

    impl ReenrollSteps for Fake {
        fn guard(&self) -> Result<(), CallError> {
            self.seen.borrow_mut().push("guard".to_owned());

            if self.refuse {
                Err(refused("license_required", "no licence"))
            } else {
                Ok(())
            }
        }

        fn enroll(&self, arch: String) -> LocalBoxFuture<'_, Result<String, CallError>> {
            self.seen.borrow_mut().push(format!("enroll {arch}"));
            ready(Ok("srv_42".to_owned())).boxed_local()
        }

        fn token(&self, platform_server_id: &str) -> Option<String> {
            self.seen
                .borrow_mut()
                .push(format!("token {platform_server_id}"));
            (!self.no_token).then(|| "token-secret".to_owned())
        }

        fn send(&self, token: String) -> LocalBoxFuture<'_, Result<(), CallError>> {
            self.seen.borrow_mut().push(format!("send {}", token.len()));
            ready(Ok(())).boxed_local()
        }
    }

    #[test]
    fn a_granted_account_enrols_again_and_the_agent_trades_the_fresh_token() {
        let fake = Fake::default();

        assert!(block_on(reenroll(&fake, "amd64".to_owned())).is_ok());
        assert_eq!(
            *fake.seen.borrow(),
            ["guard", "enroll amd64", "token srv_42", "send 12"]
        );
    }

    #[test]
    fn without_the_right_nothing_reaches_the_platform_nor_the_server() {
        let fake = Fake {
            refuse: true,
            ..Fake::default()
        };

        assert!(block_on(reenroll(&fake, "amd64".to_owned())).is_err());
        assert_eq!(*fake.seen.borrow(), ["guard"]);
    }

    #[test]
    fn a_console_that_hands_no_token_is_named_and_nothing_is_sent() {
        let fake = Fake {
            no_token: true,
            ..Fake::default()
        };
        let answer = block_on(reenroll(&fake, "amd64".to_owned()));

        assert!(matches!(answer, Err(CallError::Agent(said)) if said.code == "internal"));
        assert!(
            !fake
                .seen
                .borrow()
                .iter()
                .any(|step| step.starts_with("send"))
        );
    }
}
