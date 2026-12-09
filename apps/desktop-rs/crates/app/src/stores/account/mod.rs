//! Electron's `useAccount`: the platform account of this computer, its sign-in and its devices.

pub mod approvals;
pub mod console;
#[cfg(test)]
mod tests;
mod vault;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use data::account::AccountStore;
use data::keys::{generate_key, read_public_key};
use futures::StreamExt;
use futures::channel::mpsc::unbounded;
use gpui::{App, AppContext, Context, Entity, Global, Task};
use platform::{
    Account, AccountDeps, AccountDevice, AccountError, AccountState, BuildKind, Clock,
    PlatformClient, SUPPORT_CONTACT, SignInProgress, UsageRight,
};

use crate::runtime::secrets::Secrets;
use crate::runtime::{Runtime, Source};
use crate::stores::account::vault::AppVault;

const ACCOUNT_FILE: &str = "account.json";
/// How often a running app reads its account again; the wake from sleep reads it at once too.
pub const RECHECK: Duration = Duration::from_secs(60 * 60);
const KEYS_DIR: &str = "keys";
/// The device key's name among the keys, as Electron named it.
const DEVICE_KEY: &str = "device";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignIn {
    Idle,
    Starting,
    Code {
        user_code: String,
        verification_uri: String,
    },
    Waiting {
        user_code: String,
        verification_uri: String,
    },
    Failed(AccountError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    Reading,
    Closed,
    Open,
}

fn gate_of(state: Option<&AccountState>, bypassed: bool, demo: bool) -> Gate {
    if demo {
        return Gate::Open;
    }

    match state {
        None => Gate::Reading,
        Some(state) if granted(state) && (bypassed || state.view.identity.is_some()) => Gate::Open,
        Some(_) => Gate::Closed,
    }
}

/// Not offered once the platform refused: skipping would change nothing.
fn skippable_of(state: &AccountState) -> bool {
    state.build == BuildKind::Development && granted(state)
}

fn granted(state: &AccountState) -> bool {
    matches!(state.usage, UsageRight::Granted { .. })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Devices {
    Idle,
    Reading,
    Read(Vec<AccountDevice>),
    Failed(AccountError),
}

struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        chrono::Utc::now().timestamp_millis()
    }

    fn wait(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// Made once and never leaving this computer: only its public half goes up to the platform.
fn device_key(keys: Option<&Path>) -> Result<String, String> {
    let keys = keys.ok_or_else(|| "this run keeps no keys".to_owned())?;

    if let Some(existing) = read_public_key(keys, DEVICE_KEY) {
        return Ok(existing);
    }

    generate_key(keys, DEVICE_KEY)
        .map(|pair| pair.public_key)
        .map_err(|error| error.to_string())
}

/// The computer's name as the platform lists it among the owner's devices.
pub(crate) fn device_name() -> String {
    std::process::Command::new("hostname")
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Pupitre".to_owned())
}

pub struct AccountArea {
    account: Arc<Account>,
    /// None until the first read, which touches the keychain off the interface thread.
    pub state: Option<AccountState>,
    pub sign_in: SignIn,
    pub devices: Devices,
    pub revoking: Option<String>,
    pub device_problem: Option<AccountError>,
    /// A development build told, this run, to work without an account; never kept, so the gate comes back at launch.
    pub bypassed: bool,
    /// The demo never shows the gate: its servers are recordings, nothing is installed for real.
    demo: bool,
    /// Bumped on every start and cancel, so a stale sign-in answer lands nowhere.
    attempt: u64,
    reading: Option<Task<()>>,
    signing: Option<Task<()>>,
    listing: Option<Task<()>>,
    _urls: Task<()>,
    /// The hourly read, so the offline tolerance runs out in a session left open, not only at the next start.
    _recheck: Task<()>,
}

struct Held(Entity<AccountArea>);

impl Global for Held {}

impl AccountArea {
    /// Whether the account lets the app past its gate; nothing reads a server or opens a channel until it does.
    pub fn open(cx: &mut App) -> bool {
        cx.has_global::<Runtime>() && Self::get(cx).read(cx).gate() == Gate::Open
    }

    /// Runs `then` once the gate is open: at once when it already is, else the first time it opens.
    pub fn once_open(cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
        if Self::open(cx) {
            return then(cx);
        }

        let area = Self::get(cx);
        let mut then = Some(then);

        cx.observe(&area, move |_, cx| {
            if Self::open(cx)
                && let Some(then) = then.take()
            {
                then(cx);
            }
        })
        .detach();
    }

    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(held) = cx.try_global::<Held>() {
            return held.0.clone();
        }

        let address = Runtime::get(cx).platform.clone();
        let demo = Runtime::get(cx).source == Source::Demo;
        let store = Runtime::own_folder(cx).map(|own| AccountStore::open(own.join(ACCOUNT_FILE)));
        let keys: Option<PathBuf> = Runtime::data_folder(cx).map(|folder| folder.join(KEYS_DIR));
        let secrets = Secrets::get(cx);
        let (urls, mut opened) = unbounded::<String>();
        let deps = AccountDeps {
            platform: PlatformClient::new(address.platform_url()),
            vault: Box::new(AppVault::new(secrets, store)),
            device_key: Box::new(move || device_key(keys.as_deref())),
            device_name: device_name(),
            build: address.build_kind(),
            support: SUPPORT_CONTACT.to_owned(),
            clock: Box::new(SystemClock),
            open_url: Box::new(move |url| {
                let _ = urls.unbounded_send(url.to_owned());
            }),
        };

        let area = cx.new(|cx| {
            let opening = cx.spawn(async move |_, cx| {
                while let Some(url) = opened.next().await {
                    cx.update(|cx| cx.open_url(&url));
                }
            });
            let mut area = Self {
                account: Arc::new(Account::new(deps)),
                state: None,
                sign_in: SignIn::Idle,
                devices: Devices::Idle,
                revoking: None,
                device_problem: None,
                bypassed: false,
                demo,
                attempt: 0,
                reading: None,
                signing: None,
                listing: None,
                _urls: opening,
                _recheck: cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(RECHECK).await;

                        if this
                            .update(cx, |area: &mut Self, cx| area.refresh(cx))
                            .is_err()
                        {
                            return;
                        }
                    }
                }),
            };

            area.read(cx);
            area
        });

        cx.set_global(Held(area.clone()));
        area
    }

    /// Electron's `shellScreen`: without a granted right, or signed out and not bypassed, the app opens on the gate.
    /// Before the keychain answers nothing is guessed: the shell waits.
    pub fn gate(&self) -> Gate {
        gate_of(self.state.as_ref(), self.bypassed, self.demo)
    }

    /// An account on a test's vault and clock in place of the run's, read at once.
    #[cfg(test)]
    pub fn hold_account(&mut self, account: Account, cx: &mut Context<Self>) {
        self.account = Arc::new(account);
        self.demo = false;
        self.read(cx);
    }

    /// A production build signed out (closed), or the demo's open account, as the keychain would answer.
    #[cfg(test)]
    pub fn hold_gate(&mut self, open: bool, cx: &mut Context<Self>) {
        let view = platform::AccountView {
            identity: None,
            device: None,
            checked_at: None,
        };
        let console = "https://platform.invalid/dashboard";

        self.demo = open;
        self.state = Some(AccountState {
            build: BuildKind::Production,
            console_url: console.to_owned(),
            usage: platform::usage_right_of(&view, BuildKind::Production, console, 0),
            view,
            refusal: None,
            sealed: true,
        });
        cx.notify();
    }

    pub fn skippable(&self) -> bool {
        self.state.as_ref().is_some_and(skippable_of)
    }

    /// A screen test sees the gate a real run would: the demo's own pass is set aside.
    #[cfg(test)]
    pub fn hold_at_gate(&mut self, state: AccountState, cx: &mut Context<Self>) {
        self.demo = false;
        self.reading = None;
        self.state = Some(state);
        cx.notify();
    }

    pub fn bypass(&mut self, cx: &mut Context<Self>) {
        self.bypassed = true;
        cx.notify();
    }

    /// For a service that calls the platform itself (enrolment, fleet, backups); every call blocks: run it off the interface thread.
    pub fn platform(&self) -> Arc<Account> {
        self.account.clone()
    }

    /// Off the interface thread: every call reads the keychain, and most reach the platform.
    fn settle(
        &mut self,
        work: impl FnOnce(&Account) -> AccountState + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let account = self.account.clone();

        self.reading = Some(cx.spawn(async move |this, cx| {
            let state = cx
                .background_executor()
                .spawn(async move { work(&account) })
                .await;

            let _ = this.update(cx, |area, cx| {
                area.state = Some(state);
                cx.notify();
            });
        }));
    }

    pub fn read(&mut self, cx: &mut Context<Self>) {
        self.settle(Account::state, cx);
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.settle(Account::refresh, cx);
    }

    /// The fleet's and the onboarding's organization switch: the account answers for the chosen one from then on.
    pub fn switch_organization(&mut self, organization_id: &str, cx: &mut Context<Self>) {
        let id = organization_id.to_owned();

        self.settle(move |account| account.switch_organization(&id), cx);
    }

    pub fn sign_out(&mut self, cx: &mut Context<Self>) {
        self.sign_in = SignIn::Idle;
        self.devices = Devices::Idle;
        self.device_problem = None;
        self.settle(Account::sign_out, cx);
    }

    pub fn sign_in(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.sign_in, SignIn::Idle | SignIn::Failed(_)) {
            return;
        }

        self.attempt += 1;
        self.sign_in = SignIn::Starting;
        cx.notify();

        let own = self.attempt;
        let account = self.account.clone();
        let (reports, mut progress) = unbounded::<SignInProgress>();

        self.signing = Some(cx.spawn(async move |this, cx| {
            let answer = cx.background_executor().spawn(async move {
                account.sign_in(&mut |step| {
                    let _ = reports.unbounded_send(step);
                })
            });

            while let Some(step) = progress.next().await {
                let current = this.update(cx, |area, cx| {
                    if area.attempt == own {
                        area.progress(step, cx);
                    }
                });

                if current.is_err() {
                    return;
                }
            }

            let answer = answer.await;

            let _ = this.update(cx, |area, cx| {
                if area.attempt != own {
                    return;
                }

                match answer {
                    Ok(state) => {
                        area.state = Some(state);
                        area.sign_in = SignIn::Idle;
                    }
                    Err(error) => area.sign_in = SignIn::Failed(error),
                }

                cx.notify();
            });
        }));
    }

    fn progress(&mut self, step: SignInProgress, cx: &mut Context<Self>) {
        self.sign_in = match (step, &self.sign_in) {
            (
                SignInProgress::Code {
                    user_code,
                    verification_uri_complete,
                    ..
                },
                _,
            ) => SignIn::Code {
                user_code,
                verification_uri: verification_uri_complete,
            },
            (
                SignInProgress::Waiting,
                SignIn::Code {
                    user_code,
                    verification_uri,
                },
            ) => SignIn::Waiting {
                user_code: user_code.clone(),
                verification_uri: verification_uri.clone(),
            },
            _ => return,
        };

        cx.notify();
    }

    pub fn cancel_sign_in(&mut self, cx: &mut Context<Self>) {
        self.attempt += 1;
        self.account.cancel_sign_in();
        self.sign_in = SignIn::Idle;
        cx.notify();
    }

    pub fn read_devices(&mut self, cx: &mut Context<Self>) {
        if self.devices == Devices::Idle {
            self.devices = Devices::Reading;
            cx.notify();
        }

        let account = self.account.clone();

        self.listing = Some(cx.spawn(async move |this, cx| {
            let answer = cx
                .background_executor()
                .spawn(async move { account.devices() })
                .await;

            let _ = this.update(cx, |area, cx| {
                area.devices = match answer {
                    Ok(devices) => Devices::Read(devices),
                    Err(error) => Devices::Failed(error),
                };
                cx.notify();
            });
        }));
    }

    pub fn revoke_device(&mut self, device_id: &str, cx: &mut Context<Self>) {
        self.device_problem = None;
        self.revoking = Some(device_id.to_owned());
        cx.notify();

        let account = self.account.clone();
        let id = device_id.to_owned();

        self.listing = Some(cx.spawn(async move |this, cx| {
            let answer = cx
                .background_executor()
                .spawn(async move { account.revoke_device(&id) })
                .await;

            let _ = this.update(cx, |area, cx| {
                area.revoking = None;

                match answer {
                    Ok(()) => area.read_devices(cx),
                    Err(error) => area.device_problem = Some(error),
                }

                cx.notify();
            });
        }));
    }
}
