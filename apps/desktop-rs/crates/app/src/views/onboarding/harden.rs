use std::future::Future;
use std::time::Duration;

use agent_client::CallError;
use contract::Event;
use contract::schema::HardenResult;

use crate::runtime::sudo::{Secured, SudoRefused};

/// The account the hardening creates and the app moves to.
pub const HARDEN_USER: &str = "dev";

/// The hardening restarts sshd: the seconds it takes to come back are not an answer.
pub const PROBE_ATTEMPTS: usize = 6;
pub const PROBE_DELAY: Duration = Duration::from_secs(5);

/// `Switching` is the app's own: the session that would report it is the one being replaced.
#[derive(Clone, Debug, PartialEq)]
pub enum HardenUpdate {
    Event(Event),
    /// Sent, but waiting behind a longer command on the same channel.
    Queued,
    Switching(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum AfterHarden {
    /// Why reconnecting on the new account failed.
    Call(CallError),
    /// The app could not write the new account into its own configuration.
    Account { user: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct HardenOutcome {
    pub harden: HardenResult,
    /// `None` when the account did not change: a refused hardening leaves root open.
    pub user: Option<String>,
    pub reconnected: bool,
    pub error: Option<AfterHarden>,
    /// Asked only once the app speaks as `dev` again.
    pub sudo: Option<Result<Secured, SudoRefused>>,
}

/// What the hardening needs from the app: the agent, and the server's account in this computer's list.
pub trait HardenDeps {
    fn harden(
        &self,
        server: &str,
        on_update: impl FnMut(Event) + Send + 'static,
        on_queued: impl FnOnce() + Send + 'static,
    ) -> impl Future<Output = Result<HardenResult, CallError>>;
    /// `harden.sudo`: a password drawn on this computer, its hash written by the agent, the password kept here.
    fn sudo(
        &self,
        server: &str,
        on_event: impl FnMut(Event) + Send + 'static,
    ) -> impl Future<Output = Result<Secured, SudoRefused>>;
    fn ping(&self, server: &str) -> impl Future<Output = Result<(), CallError>>;
    /// `None` when the app does not own this server's SSH configuration.
    fn switch_user(&self, server: &str, user: &str) -> Option<String>;
    /// A session opened as root survives the account change and would hide what the ping must prove.
    fn close(&self, server: &str);
    fn user(&self, server: &str) -> Option<String>;
    fn sleep(&self, pause: Duration) -> impl Future<Output = ()>;
}

async fn answers_as(server: &str, user: &str, deps: &impl HardenDeps) -> bool {
    if deps.switch_user(server, user).is_none() {
        return false;
    }

    deps.close(server);
    deps.ping(server).await.is_ok()
}

/// The agent keeps no report of a hardening: who answers after the cut is the only record of it.
async fn after_cut(
    server: &str,
    cut: CallError,
    update: &mut impl FnMut(HardenUpdate),
    deps: &impl HardenDeps,
) -> Result<HardenOutcome, CallError> {
    let Some(before) = deps.user(server) else {
        return Err(cut);
    };

    let mut announced = false;

    for attempt in 0..PROBE_ATTEMPTS {
        if attempt > 0 {
            deps.sleep(PROBE_DELAY).await;
        }

        if answers_as(server, &before, deps).await {
            return Err(cut);
        }

        if !announced {
            announced = true;
            update(HardenUpdate::Switching(HARDEN_USER.to_owned()));
        }

        if answers_as(server, HARDEN_USER, deps).await {
            return Ok(HardenOutcome {
                harden: HardenResult {
                    next_user: HARDEN_USER.to_owned(),
                    reason: None,
                    root_closed: true,
                    root_kept: false,
                },
                user: Some(HARDEN_USER.to_owned()),
                reconnected: true,
                error: None,
                sudo: None,
            });
        }
    }

    deps.switch_user(server, &before);
    deps.close(server);

    Err(cut)
}

/// The sudo password is set only once the app speaks as `dev` and SSH no longer takes passwords.
pub async fn run_securing(
    server: &str,
    update: impl FnMut(HardenUpdate) + Clone + Send + 'static,
    deps: &impl HardenDeps,
) -> Result<HardenOutcome, CallError> {
    let mut hardened = run_harden(server, update.clone(), deps).await?;

    if !hardened.reconnected {
        return Ok(hardened);
    }

    let mut events = update;

    hardened.sudo = Some(
        deps.sudo(server, move |event| events(HardenUpdate::Event(event)))
            .await,
    );

    Ok(hardened)
}

pub async fn run_harden(
    server: &str,
    mut update: impl FnMut(HardenUpdate) + Clone + Send + 'static,
    deps: &impl HardenDeps,
) -> Result<HardenOutcome, CallError> {
    let mut events = update.clone();
    let mut queued = update.clone();
    let answer = deps
        .harden(
            server,
            move |event| events(HardenUpdate::Event(event)),
            move || queued(HardenUpdate::Queued),
        )
        .await;

    let harden = match answer {
        Ok(harden) => harden,
        Err(cut) if cut.is_disconnected() => {
            return after_cut(server, cut, &mut update, deps).await;
        }
        Err(refused) => return Err(refused),
    };

    // Root kept on purpose is not a refusal: the machine was hardened and the app moves to `dev` all the same.
    if !(harden.root_closed || harden.root_kept) {
        return Ok(HardenOutcome {
            harden,
            user: None,
            reconnected: false,
            error: None,
            sudo: None,
        });
    }

    update(HardenUpdate::Switching(harden.next_user.clone()));

    let Some(user) = deps.switch_user(server, &harden.next_user) else {
        return Ok(HardenOutcome {
            error: Some(AfterHarden::Account {
                user: harden.next_user.clone(),
            }),
            harden,
            user: None,
            reconnected: false,
            sudo: None,
        });
    };

    deps.close(server);

    let back = deps.ping(server).await;

    Ok(HardenOutcome {
        harden,
        user: Some(user),
        reconnected: back.is_ok(),
        error: back.err().map(AfterHarden::Call),
        sudo: None,
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::sync::{Arc, Mutex};

    use agent_client::Refusal;
    use futures::executor::block_on;

    use super::*;

    /// A machine whose account answers as the script says; it remembers every switch and close.
    struct Machine {
        harden: RefCell<Option<Result<HardenResult, CallError>>>,
        user: RefCell<String>,
        answers_as: Vec<&'static str>,
        owned: bool,
        queued: bool,
        log: RefCell<Vec<String>>,
    }

    impl Machine {
        fn new(harden: Result<HardenResult, CallError>, answers_as: Vec<&'static str>) -> Self {
            Self {
                harden: RefCell::new(Some(harden)),
                user: RefCell::new("root".into()),
                answers_as,
                owned: true,
                queued: false,
                log: RefCell::new(Vec::new()),
            }
        }
    }

    impl HardenDeps for Machine {
        async fn harden(
            &self,
            _: &str,
            mut on_update: impl FnMut(Event) + Send + 'static,
            on_queued: impl FnOnce() + Send + 'static,
        ) -> Result<HardenResult, CallError> {
            if self.queued {
                on_queued();
            }

            on_update(Event {
                id: 1,
                event: "step".into(),
                fields: serde_json::Map::new(),
            });

            self.harden
                .borrow_mut()
                .take()
                .unwrap_or(Err(CallError::Refused(Refusal::Closed)))
        }

        async fn sudo(
            &self,
            _: &str,
            _: impl FnMut(Event) + Send + 'static,
        ) -> Result<Secured, SudoRefused> {
            self.log.borrow_mut().push("sudo".into());

            Ok(Secured { kept: true })
        }

        async fn ping(&self, _: &str) -> Result<(), CallError> {
            if self.answers_as.contains(&self.user.borrow().as_str()) {
                Ok(())
            } else {
                Err(CallError::Refused(Refusal::Unopened))
            }
        }

        fn switch_user(&self, _: &str, user: &str) -> Option<String> {
            self.log.borrow_mut().push(format!("switch {user}"));

            if !self.owned {
                return None;
            }

            *self.user.borrow_mut() = user.to_owned();
            Some(user.to_owned())
        }

        fn close(&self, _: &str) {
            self.log.borrow_mut().push("close".into());
        }

        fn user(&self, _: &str) -> Option<String> {
            Some(self.user.borrow().clone())
        }

        async fn sleep(&self, _: Duration) {}
    }

    fn result(closed: bool, kept: bool) -> HardenResult {
        HardenResult {
            next_user: "dev".into(),
            reason: (!closed && !kept).then(|| "no key for dev".into()),
            root_closed: closed,
            root_kept: kept,
        }
    }

    fn heard() -> (
        Arc<Mutex<Vec<HardenUpdate>>>,
        impl FnMut(HardenUpdate) + Clone + Send + 'static,
    ) {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let kept = heard.clone();

        (heard, move |update| {
            if let Ok(mut heard) = kept.lock() {
                heard.push(update);
            }
        })
    }

    #[test]
    fn a_closed_root_moves_the_app_to_dev_and_proves_it_with_a_ping() {
        let machine = Machine::new(Ok(result(true, false)), vec!["dev"]);
        let (heard, update) = heard();

        let outcome = block_on(run_harden("srv-1", update, &machine));

        assert_eq!(
            outcome.map(|outcome| (outcome.user, outcome.reconnected)),
            Ok((Some("dev".into()), true))
        );
        assert_eq!(machine.log.borrow().as_slice(), ["switch dev", "close"]);
        assert!(
            heard
                .lock()
                .map(|heard| heard.contains(&HardenUpdate::Switching("dev".into())))
                .unwrap_or_default()
        );
    }

    #[test]
    fn a_refused_hardening_leaves_root_and_changes_no_account() {
        let machine = Machine::new(Ok(result(false, false)), vec!["root"]);
        let (_, update) = heard();

        let outcome = block_on(run_harden("srv-1", update, &machine));

        assert_eq!(
            outcome.map(|outcome| (outcome.user, outcome.reconnected)),
            Ok((None, false))
        );
        assert!(machine.log.borrow().is_empty());
    }

    #[test]
    fn root_kept_on_purpose_still_moves_to_dev() {
        let machine = Machine::new(Ok(result(false, true)), vec!["dev"]);
        let (_, update) = heard();

        let outcome = block_on(run_harden("srv-1", update, &machine));

        assert_eq!(outcome.map(|outcome| outcome.user), Ok(Some("dev".into())));
    }

    #[test]
    fn an_account_the_app_cannot_write_is_said() {
        let mut machine = Machine::new(Ok(result(true, false)), vec!["dev"]);

        machine.owned = false;

        let (_, update) = heard();
        let outcome = block_on(run_harden("srv-1", update, &machine));

        assert_eq!(
            outcome.map(|outcome| outcome.error),
            Ok(Some(AfterHarden::Account { user: "dev".into() }))
        );
    }

    #[test]
    fn a_cut_followed_by_dev_answering_reads_as_a_closed_root() {
        let cut = CallError::Refused(Refusal::Dropped {
            detail: "Connection closed".into(),
        });
        let machine = Machine::new(Err(cut), vec!["dev"]);
        let (_, update) = heard();

        let outcome = block_on(run_harden("srv-1", update, &machine));

        assert_eq!(
            outcome.map(|outcome| (outcome.harden.root_closed, outcome.user)),
            Ok((true, Some("dev".into())))
        );
    }

    #[test]
    fn a_cut_after_which_root_still_answers_is_the_cut() {
        let cut = CallError::Refused(Refusal::Dropped {
            detail: "Connection closed".into(),
        });
        let machine = Machine::new(Err(cut.clone()), vec!["root"]);
        let (_, update) = heard();

        assert_eq!(block_on(run_harden("srv-1", update, &machine)), Err(cut));
    }

    #[test]
    fn a_cut_nobody_answers_after_puts_the_old_account_back() {
        let cut = CallError::Refused(Refusal::Dropped {
            detail: "Connection closed".into(),
        });
        let machine = Machine::new(Err(cut.clone()), Vec::new());
        let (_, update) = heard();

        assert_eq!(block_on(run_harden("srv-1", update, &machine)), Err(cut));
        assert_eq!(machine.user.borrow().as_str(), "root");
    }

    #[test]
    fn securing_sets_the_sudo_password_once_dev_answers() {
        let machine = Machine::new(Ok(result(true, false)), vec!["dev"]);
        let (_, update) = heard();

        let outcome = block_on(run_securing("srv-1", update, &machine));

        assert_eq!(
            outcome.map(|outcome| outcome.sudo),
            Ok(Some(Ok(Secured { kept: true })))
        );
        assert_eq!(
            machine.log.borrow().last().map(String::as_str),
            Some("sudo")
        );
    }

    #[test]
    fn securing_asks_no_password_of_a_machine_that_did_not_come_back() {
        let machine = Machine::new(Ok(result(true, false)), Vec::new());
        let (_, update) = heard();

        let outcome = block_on(run_securing("srv-1", update, &machine));

        assert_eq!(outcome.map(|outcome| outcome.sudo), Ok(None));
        assert!(!machine.log.borrow().iter().any(|line| line == "sudo"));
    }

    #[test]
    fn a_hardening_waiting_behind_another_command_says_so() {
        let mut machine = Machine::new(Ok(result(true, false)), vec!["dev"]);

        machine.queued = true;

        let (heard, update) = heard();
        let _ = block_on(run_harden("srv-1", update, &machine));

        assert!(
            heard
                .lock()
                .map(|heard| heard.first() == Some(&HardenUpdate::Queued))
                .unwrap_or_default()
        );
    }

    #[test]
    fn a_refusal_that_is_not_a_cut_is_returned_as_is() {
        let refused = CallError::Refused(Refusal::Timeout {
            cmd: "harden".into(),
            after: Duration::from_secs(600),
        });
        let machine = Machine::new(Err(refused.clone()), vec!["root"]);
        let (_, update) = heard();

        assert_eq!(
            block_on(run_harden("srv-1", update, &machine)),
            Err(refused)
        );
    }
}
