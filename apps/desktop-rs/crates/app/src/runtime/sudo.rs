//! Electron's `sudo-run` and `sudo-held`: the sudo password of `dev` per server, given by this computer or
//! typed by its owner, kept in the keychain, and handed to the privileged channel when it opens.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use agent_client::{Call, CallError};
use contract::Event;
use data::sudo::{SudoPasswordState, SudoVault};
use gpui::{App, Global, Task};
use serde_json::json;

use crate::i18n::Strings;
use crate::runtime::Runtime;
use crate::runtime::crypt::{draw_sudo_password, hash_sudo_password};
use crate::runtime::secrets::Secrets;
use crate::views::scaffold::said;

/// What a securing or an entered password ended on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Secured {
    /// False: this computer has no keychain, the password lasts for the run only.
    pub kept: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SudoRefused {
    Call(CallError),
    /// The server still lets `dev` through without a password: any password would pass, so none is tried.
    Open,
    Empty,
}

impl SudoRefused {
    pub fn said(&self, strings: &Strings) -> (String, Option<String>) {
        let words = &strings.sudo;

        match self {
            Self::Call(error) => {
                let (message, fix) = said(strings, error);

                (message.to_string(), fix.map(|fix| fix.to_string()))
            }
            Self::Open => (
                words.refused_open.to_owned(),
                Some(words.refused_open_fix.to_owned()),
            ),
            Self::Empty => (words.refused_empty.to_owned(), None),
        }
    }
}

/// The passwords this computer holds, and the one being tried before it is kept.
#[derive(Clone)]
pub struct SudoPasswords {
    secrets: Secrets,
    offered: Arc<Mutex<HashMap<String, String>>>,
}

impl Global for SudoPasswords {}

impl SudoPasswords {
    pub fn new(secrets: Secrets) -> Self {
        Self {
            secrets,
            offered: Arc::default(),
        }
    }

    pub fn get(cx: &mut App) -> Self {
        if let Some(held) = cx.try_global::<Self>() {
            return held.clone();
        }

        let passwords = Self::new(Secrets::get(cx));

        cx.set_global(passwords.clone());
        passwords
    }

    fn offered(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        self.offered.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the privileged channel writes on its first line: the password being tried, else the kept one.
    pub fn password_for(&self, server: &str) -> Option<String> {
        if let Some(offered) = self.offered().get(server) {
            return Some(offered.clone());
        }

        let mut vault = self.secrets.vault();

        SudoVault { vault: &mut vault }
            .password(server)
            .unwrap_or_else(|error| {
                log::warn!("sudo password of {server}: {error}");
                None
            })
    }

    pub fn state(&self, server: &str) -> SudoPasswordState {
        let mut vault = self.secrets.vault();

        SudoVault { vault: &mut vault }
            .state(server)
            .unwrap_or(SudoPasswordState {
                held: false,
                kept: false,
            })
    }

    /// For one reveal or one copy: never kept in a store or drawn twice.
    pub fn reveal(&self, server: &str) -> Option<String> {
        let mut vault = self.secrets.vault();

        SudoVault { vault: &mut vault }
            .password(server)
            .ok()
            .flatten()
    }

    /// The privileged channel closes with it, so the next one asks again.
    pub fn forget(&self, server: &str, cx: &App) {
        let mut vault = self.secrets.vault();

        if let Err(error) = (SudoVault { vault: &mut vault }).forget(server) {
            log::warn!("sudo password of {server}: {error}");
        }

        Runtime::client(cx).close(server);
    }

    fn keep(&self, server: &str, password: &str) -> Secured {
        let mut vault = self.secrets.vault();
        let mut sudo = SudoVault { vault: &mut vault };

        if let Err(error) = sudo.keep(server, password) {
            log::warn!("sudo password of {server}: {error}");
        }

        Secured {
            kept: sudo.state(server).is_ok_and(|state| state.kept),
        }
    }

    fn offer(&self, server: &str, password: Option<&str>) {
        match password {
            Some(password) => {
                self.offered()
                    .insert(server.to_owned(), password.to_owned());
            }
            None => {
                self.offered().remove(server);
            }
        }
    }
}

fn wrote_password(event: &Event) -> bool {
    event.event == "step"
        && event.text("step") == Some("set-password")
        && event.text("status") != Some("fail")
}

/// `harden.sudo`: a password drawn here, only its hash sent; kept once the agent wrote it, even if a later step fails.
pub fn secure(
    server: &str,
    mut on_event: impl FnMut(Event) + Send + 'static,
    cx: &mut App,
) -> Task<Result<Secured, SudoRefused>> {
    let passwords = SudoPasswords::get(cx);
    let client = Runtime::client(cx);
    let server = server.to_owned();
    let written = Arc::new(AtomicBool::new(false));

    cx.spawn(async move |cx| {
        let (password, hash) = cx
            .background_executor()
            .spawn(async {
                let password = draw_sudo_password();
                let hash = hash_sudo_password(&password);

                (password, hash)
            })
            .await;
        let seen = written.clone();
        let answer = client
            .request(
                &server,
                "harden.sudo",
                Some(json!({ "secrets_stdin": true, "user": "dev" })),
                Call::new()
                    .secrets(json!({ "password_hash": hash }))
                    .on_event(move |event| {
                        if wrote_password(&event) {
                            seen.store(true, Ordering::SeqCst);
                        }

                        on_event(event);
                    }),
            )
            .await;

        if answer.is_ok() || written.load(Ordering::SeqCst) {
            let secured = passwords.keep(&server, &password);

            return answer.map(|_| secured).map_err(SudoRefused::Call);
        }

        answer
            .map(|_| Secured { kept: false })
            .map_err(SudoRefused::Call)
    })
}

/// A password typed by the owner, proven on a fresh privileged channel before it is kept.
pub fn enter(server: &str, password: String, cx: &mut App) -> Task<Result<Secured, SudoRefused>> {
    let passwords = SudoPasswords::get(cx);
    let client = Runtime::client(cx);
    let server = server.to_owned();

    cx.spawn(async move |_| {
        if password.is_empty() {
            return Err(SudoRefused::Empty);
        }

        let snapshot = client
            .request(&server, "snapshot", None, Call::new())
            .await
            .map_err(SudoRefused::Call)?;

        if snapshot["machine"]["sudo"] != "password" {
            return Err(SudoRefused::Open);
        }

        passwords.offer(&server, Some(&password));
        client.close(&server);

        let proof = client
            .request(&server, "ping", None, Call::new().privileged())
            .await;

        passwords.offer(&server, None);

        if let Err(refused) = proof {
            client.close(&server);

            return Err(SudoRefused::Call(refused));
        }

        Ok(passwords.keep(&server, &password))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_offered_password_goes_before_the_kept_one_and_leaves_with_its_try() {
        let passwords = SudoPasswords::new(Secrets::for_tests());
        let server = "srv-1";

        assert_eq!(passwords.password_for(server), None);

        let secured = passwords.keep(server, "kept-one");

        assert!(secured.kept);
        assert_eq!(passwords.password_for(server).as_deref(), Some("kept-one"));

        passwords.offer(server, Some("typed-one"));
        assert_eq!(passwords.password_for(server).as_deref(), Some("typed-one"));

        passwords.offer(server, None);
        assert_eq!(passwords.password_for(server).as_deref(), Some("kept-one"));
        assert!(passwords.state(server).held);
    }

    #[test]
    fn only_a_written_password_step_counts() {
        let step = |status: &str| Event {
            id: 1,
            event: "step".to_owned(),
            fields: serde_json::from_value(json!({ "step": "set-password", "status": status }))
                .unwrap_or_default(),
        };

        assert!(wrote_password(&step("ok")));
        assert!(!wrote_password(&step("fail")));
    }
}
