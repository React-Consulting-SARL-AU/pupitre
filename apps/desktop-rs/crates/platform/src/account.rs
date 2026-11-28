use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use contract::FREE_SERVERS;
use contract::instant::{format_millis, parse_millis};
use serde::{Deserialize, Serialize};

use crate::address::BuildKind;
use crate::client::{DeviceFlowPoll, PlatformClient, PlatformError};
use crate::models::{
    AccountLicense, Device, EnrollInput, EnrollRelease, FleetServer, KeyApprovalReceipt,
    KeyApprovalSubmission, LatestAgentRelease, LicenseGrant, Me, MeServers, PendingKeyApproval,
    PlatformBackup,
};

const DAY_MS: i64 = 86_400_000;

/// A week without the platform keeps the app usable: the licence is read from the last answer.
pub const TOLERANCE_MS: i64 = 7 * DAY_MS;

const FRESH_MS: i64 = DAY_MS;

const SLOW_DOWN: Duration = Duration::from_secs(5);

/// How soon a cancelled sign-in stops waiting between two polls.
const CANCEL_SLICE: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountOrganization {
    pub id: String,
    pub name: String,
    pub slug: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountMembership {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub role: String,
}

/// The shape the app keeps on disk, as the Electron app wrote it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountIdentity {
    pub email: String,
    pub name: String,
    pub organization: Option<AccountOrganization>,
    /// The active one included.
    pub organizations: Vec<AccountMembership>,
    pub role: Option<String>,
    pub license: AccountLicense,
    /// Null without an active organization.
    pub servers: Option<MeServers>,
    /// Null while the organization runs on its free servers alone.
    pub license_grant: Option<LicenseGrant>,
}

/// Never its key file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountDevice {
    pub id: String,
    pub name: String,
    pub fingerprint: String,
    pub public_key: String,
}

pub fn identity_of(me: &Me) -> AccountIdentity {
    let role = |role: Option<crate::models::OrgRole>| {
        role.and_then(|role| serde_json::to_value(role).ok())
            .and_then(|value| value.as_str().map(str::to_owned))
    };

    AccountIdentity {
        email: me.user.email.clone(),
        name: me.user.name.clone(),
        organization: me
            .active_organization
            .as_ref()
            .map(|active| AccountOrganization {
                id: active.id.clone(),
                name: active.name.clone(),
                slug: active.slug.clone(),
            }),
        organizations: me
            .organizations
            .iter()
            .map(|membership| AccountMembership {
                id: membership.id.clone(),
                name: membership.name.clone(),
                slug: membership.slug.clone(),
                role: membership.role.clone(),
            })
            .collect(),
        role: role(me.role),
        license: me.license,
        servers: me.servers,
        license_grant: me.license_grant.clone(),
    }
}

pub fn device_of(device: &Device) -> AccountDevice {
    AccountDevice {
        id: device.id.clone(),
        name: device.name.clone(),
        fingerprint: device.fingerprint.clone(),
        public_key: device.public_key.clone(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RightSource {
    Platform,
    Cache,
    Development,
}

/// The platform says "suspended" also of an organization past its free servers: the server count tells them apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum UsageRight {
    Granted {
        source: RightSource,
        license: AccountLicense,
        valid_until: Option<String>,
    },
    Stale {
        since: String,
        console_url: String,
    },
    Suspended {
        console_url: String,
    },
    Unlicensed {
        servers: MeServers,
        console_url: String,
    },
    Absent {
        console_url: String,
    },
}

/// What the account file holds: the token itself lives in the keychain.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountView {
    pub identity: Option<AccountIdentity>,
    pub device: Option<AccountDevice>,
    pub checked_at: Option<String>,
}

pub fn console_url_of(base_url: &str) -> String {
    format!("{}/dashboard", base_url.trim_end_matches('/'))
}

pub fn usage_right_of(
    view: &AccountView,
    build: BuildKind,
    console_url: &str,
    now_ms: i64,
) -> UsageRight {
    let console_url = console_url.to_owned();
    let license = view
        .identity
        .as_ref()
        .map_or(AccountLicense::None, |identity| identity.license);

    if build == BuildKind::Development && license != AccountLicense::Suspended {
        return UsageRight::Granted {
            source: RightSource::Development,
            license,
            valid_until: None,
        };
    }

    if license == AccountLicense::Suspended {
        let servers = view.identity.as_ref().and_then(|identity| identity.servers);

        return match servers {
            Some(servers) if servers.used > servers.limit => UsageRight::Unlicensed {
                servers,
                console_url,
            },
            _ => UsageRight::Suspended { console_url },
        };
    }

    let checked = view.checked_at.as_deref().and_then(parse_millis);
    let (Some(checked), false) = (checked, license == AccountLicense::None) else {
        return UsageRight::Absent { console_url };
    };

    let age = now_ms - checked;

    if age > TOLERANCE_MS {
        return UsageRight::Stale {
            since: view.checked_at.clone().unwrap_or_default(),
            console_url,
        };
    }

    UsageRight::Granted {
        source: if age > FRESH_MS {
            RightSource::Cache
        } else {
            RightSource::Platform
        },
        license,
        valid_until: Some(format_millis(checked + TOLERANCE_MS)),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AccountError {
    #[error("this computer is signed out")]
    SignedOut,
    #[error("the organization is suspended; write to {support}")]
    Suspended { support: String },
    #[error("{used} servers run past the {free} free ones; write to {support}")]
    Unlicensed {
        used: u32,
        free: u32,
        support: String,
    },
    #[error("the licence was last read too long ago; open {console}")]
    Stale { console: String },
    #[error("a licence is required; open {console}")]
    Required { console: String },
    #[error("the sign-in was cancelled")]
    Cancelled,
    #[error("the sign-in was refused in the browser")]
    Denied,
    #[error("the sign-in code expired")]
    Expired,
    #[error("no account on this computer; open {console}")]
    NoSession { console: String },
    #[error("the platform asks to sign in again before adding this computer")]
    Reauthenticate,
    #[error("this computer's own device is removed by signing out")]
    OwnDevice,
    #[error("this computer's key could not be read: {0}")]
    DeviceKey(String),
    #[error(transparent)]
    Platform(#[from] PlatformError),
}

impl AccountError {
    pub fn code(&self) -> &str {
        match self {
            Self::SignedOut => "signed_out",
            Self::Suspended { .. } => "server_suspended",
            Self::Unlicensed { .. } | Self::Stale { .. } | Self::Required { .. } => {
                "license_required"
            }
            Self::Cancelled => "cancelled",
            Self::Denied => "denied",
            Self::Expired => "expired",
            Self::NoSession { .. } => "unauthenticated",
            Self::Reauthenticate => "reauthentication_required",
            Self::OwnDevice => "bad_request",
            Self::DeviceKey(_) => "internal",
            Self::Platform(error) => error.code(),
        }
    }
}

pub fn refusal_for(right: &UsageRight, support: &str) -> Result<(), AccountError> {
    match right {
        UsageRight::Granted { .. } => Ok(()),
        UsageRight::Suspended { .. } => Err(AccountError::Suspended {
            support: support.to_owned(),
        }),
        UsageRight::Unlicensed { servers, .. } => Err(AccountError::Unlicensed {
            used: servers.used,
            free: FREE_SERVERS,
            support: support.to_owned(),
        }),
        UsageRight::Stale { console_url, .. } => Err(AccountError::Stale {
            console: console_url.clone(),
        }),
        UsageRight::Absent { console_url } => Err(AccountError::Required {
            console: console_url.clone(),
        }),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountState {
    pub build: BuildKind,
    pub console_url: String,
    pub view: AccountView,
    pub usage: UsageRight,
    /// In the words the guard uses on every channel; `None` while the right is granted.
    pub refusal: Option<AccountError>,
    /// False: the keychain refused the token, which lives for this run only.
    pub sealed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInProgress {
    Starting,
    Code {
        user_code: String,
        verification_uri: String,
        verification_uri_complete: String,
    },
    Waiting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enrollment {
    pub server_id: String,
    pub release: EnrollRelease,
}

/// Persisting the token and the record is the data lot's: a keychain item and the account file.
pub trait AccountVault: Send + Sync {
    fn token(&self) -> Option<String>;
    fn keep(&self, token: &str);
    fn view(&self) -> AccountView;
    fn remember(&self, view: AccountView);
    fn clear(&self);
    fn sealed(&self) -> bool;
}

impl<T: AccountVault + ?Sized> AccountVault for std::sync::Arc<T> {
    fn token(&self) -> Option<String> {
        (**self).token()
    }

    fn keep(&self, token: &str) {
        (**self).keep(token);
    }

    fn view(&self) -> AccountView {
        (**self).view()
    }

    fn remember(&self, view: AccountView) {
        (**self).remember(view);
    }

    fn clear(&self) {
        (**self).clear();
    }

    fn sealed(&self) -> bool {
        (**self).sealed()
    }
}

pub trait Clock: Send + Sync {
    fn now_ms(&self) -> i64;
    fn wait(&self, duration: Duration);
}

pub struct AccountDeps {
    pub platform: PlatformClient,
    pub vault: Box<dyn AccountVault>,
    /// This computer's public key line, as `ssh-keygen` wrote it.
    pub device_key: Box<dyn Fn() -> Result<String, String> + Send + Sync>,
    pub device_name: String,
    pub build: BuildKind,
    /// The support address the refusals name, `address::SUPPORT_CONTACT` in the app.
    pub support: String,
    pub clock: Box<dyn Clock>,
    pub open_url: Box<dyn Fn(&str) + Send + Sync>,
}

fn key_body(line: &str) -> String {
    line.split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

struct Held {
    token: String,
    enrollment: Enrollment,
}

/// Every call blocks on the network: run it off the interface thread.
pub struct Account {
    deps: AccountDeps,
    console_url: String,
    attempt: AtomicU64,
    enrollments: Mutex<HashMap<String, Held>>,
}

impl Account {
    pub fn new(deps: AccountDeps) -> Self {
        Self {
            console_url: console_url_of(deps.platform.base_url()),
            deps,
            attempt: AtomicU64::new(0),
            enrollments: Mutex::new(HashMap::new()),
        }
    }

    fn enrollments(&self) -> std::sync::MutexGuard<'_, HashMap<String, Held>> {
        self.enrollments
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn state(&self) -> AccountState {
        let view = self.deps.vault.view();
        let usage = usage_right_of(
            &view,
            self.deps.build,
            &self.console_url,
            self.deps.clock.now_ms(),
        );
        let refusal = refusal_for(&usage, &self.deps.support).err();

        AccountState {
            build: self.deps.build,
            console_url: self.console_url.clone(),
            view,
            usage,
            refusal,
            sealed: self.deps.vault.sealed(),
        }
    }

    pub fn guard(&self) -> Result<UsageRight, AccountError> {
        let usage = self.state().usage;

        refusal_for(&usage, &self.deps.support).map(|()| usage)
    }

    /// A development build's granted right must not pass for a session when there is no token.
    fn token(&self) -> Result<String, AccountError> {
        if let Some(token) = self.deps.vault.token() {
            return Ok(token);
        }

        refusal_for(&self.state().usage, &self.deps.support)?;

        Err(AccountError::SignedOut)
    }

    fn checked_now(&self) -> Option<String> {
        Some(format_millis(self.deps.clock.now_ms()))
    }

    fn known_device(&self, token: &str, public_key: &str) -> Option<Device> {
        let wanted = key_body(public_key);

        self.deps
            .platform
            .devices(token)
            .ok()?
            .into_iter()
            .find(|device| key_body(&device.public_key) == wanted)
    }

    fn ensure_device(&self, token: &str) -> Result<Device, AccountError> {
        let public_key = (self.deps.device_key)().map_err(AccountError::DeviceKey)?;

        if let Some(existing) = self.known_device(token, &public_key) {
            return Ok(existing);
        }

        match self
            .deps
            .platform
            .add_device(token, &self.deps.device_name, &public_key)
        {
            Ok(created) => Ok(created),
            Err(error) if error.code() == "reauthentication_required" => {
                Err(AccountError::Reauthenticate)
            }
            Err(error) if error.code() == "device_exists" => self
                .known_device(token, &public_key)
                .ok_or(AccountError::Platform(error)),
            Err(error) => Err(error.into()),
        }
    }

    fn adopt(&self, token: &str) -> Result<AccountState, AccountError> {
        let me = self.deps.platform.me(token)?;
        let device = self.ensure_device(token)?;

        self.deps.vault.keep(token);
        self.deps.vault.remember(AccountView {
            identity: Some(identity_of(&me)),
            device: Some(device_of(&device)),
            checked_at: self.checked_now(),
        });

        Ok(self.state())
    }

    fn wait_unless(&self, duration: Duration, stop: &dyn Fn() -> bool) {
        let mut left = duration;

        while !left.is_zero() && !stop() {
            let step = left.min(CANCEL_SLICE);

            self.deps.clock.wait(step);
            left -= step;
        }
    }

    fn await_approval(
        &self,
        device_code: &str,
        interval_seconds: u64,
        expires_in_seconds: u64,
    ) -> Result<String, AccountError> {
        let own = self.attempt.load(Ordering::SeqCst);
        let cancelled = || self.attempt.load(Ordering::SeqCst) != own;
        let mut interval = Duration::from_secs(interval_seconds.max(1));
        let deadline =
            self.deps.clock.now_ms() + i64::try_from(expires_in_seconds * 1000).unwrap_or(i64::MAX);

        while self.deps.clock.now_ms() < deadline {
            self.wait_unless(interval, &cancelled);

            if cancelled() {
                return Err(AccountError::Cancelled);
            }

            let poll = self.deps.platform.device_token(device_code, &cancelled);

            if cancelled() {
                return Err(AccountError::Cancelled);
            }

            match poll? {
                DeviceFlowPoll::Authorized { token, .. } => return Ok(token),
                DeviceFlowPoll::SlowDown => interval += SLOW_DOWN,
                DeviceFlowPoll::Denied => return Err(AccountError::Denied),
                DeviceFlowPoll::Expired => break,
                DeviceFlowPoll::Pending => {}
            }
        }

        Err(AccountError::Expired)
    }

    pub fn sign_in(
        &self,
        report: &mut dyn FnMut(SignInProgress),
    ) -> Result<AccountState, AccountError> {
        report(SignInProgress::Starting);

        let started = self.deps.platform.device_code()?;

        report(SignInProgress::Code {
            user_code: started.user_code.clone(),
            verification_uri: started.verification_uri.clone(),
            verification_uri_complete: started.verification_uri_complete.clone(),
        });
        (self.deps.open_url)(&started.verification_uri_complete);
        report(SignInProgress::Waiting);

        let token =
            self.await_approval(&started.device_code, started.interval, started.expires_in)?;

        self.adopt(&token)
    }

    pub fn cancel_sign_in(&self) {
        self.attempt.fetch_add(1, Ordering::SeqCst);
    }

    pub fn sign_out(&self) -> AccountState {
        self.deps.vault.clear();
        self.enrollments().clear();

        self.state()
    }

    pub fn refresh(&self) -> AccountState {
        let Some(token) = self.deps.vault.token() else {
            return self.state();
        };

        match self.deps.platform.me(&token) {
            Ok(me) => self.deps.vault.remember(AccountView {
                identity: Some(identity_of(&me)),
                checked_at: self.checked_now(),
                ..self.deps.vault.view()
            }),
            // A revoked session voids the cached grace period too.
            Err(error) if error.code() == "unauthenticated" => self.deps.vault.clear(),
            Err(_) => {}
        }

        self.state()
    }

    pub fn switch_organization(&self, organization_id: &str) -> AccountState {
        let Some(token) = self.deps.vault.token() else {
            return self.state();
        };

        if let Ok(me) = self
            .deps
            .platform
            .switch_organization(&token, organization_id)
        {
            self.deps.vault.remember(AccountView {
                identity: Some(identity_of(&me)),
                checked_at: self.checked_now(),
                ..self.deps.vault.view()
            });
        }

        self.state()
    }

    /// No usage-right guard: an invited member sees granted servers before their organization holds a licence.
    pub fn fleet(&self) -> Result<Vec<FleetServer>, AccountError> {
        let token = self
            .deps
            .vault
            .token()
            .ok_or_else(|| AccountError::NoSession {
                console: self.console_url.clone(),
            })?;

        Ok(self.deps.platform.servers(&token)?)
    }

    pub fn enroll(&self, input: &EnrollInput) -> Result<Enrollment, AccountError> {
        let token = self.token()?;
        let enrolled = self.deps.platform.enroll(&token, input)?;
        let enrollment = Enrollment {
            server_id: enrolled.server_id.clone(),
            release: enrolled.release,
        };

        self.enrollments().insert(
            enrolled.server_id,
            Held {
                token: enrolled.enrollment_token,
                enrollment: enrollment.clone(),
            },
        );

        Ok(enrollment)
    }

    pub fn take_enrollment_token(&self, server_id: &str) -> Option<String> {
        self.enrollments().remove(server_id).map(|held| held.token)
    }

    /// A failed push keeps the seat bought and the token whole: the next attempt reuses it.
    pub fn held_enrollment(&self, server_id: &str) -> Option<Enrollment> {
        self.enrollments()
            .get(server_id)
            .map(|held| held.enrollment.clone())
    }

    pub fn release_bytes(&self, version: &str, arch: &str) -> Result<Vec<u8>, AccountError> {
        let token = self.token()?;

        Ok(self
            .deps
            .platform
            .download_release(&token, version, arch)?
            .bytes)
    }

    pub fn latest_agent_release(&self, arch: &str) -> Result<LatestAgentRelease, AccountError> {
        let token = self.token()?;

        Ok(self
            .deps
            .platform
            .latest_agent_release(&token, arch, None)?)
    }

    /// Calls the two-stage delete twice (revoke, then erase); `not_found` is the result sought.
    pub fn forget_server(&self, platform_server_id: &str) -> Result<(), AccountError> {
        let token = self.token()?;

        for _ in 0..2 {
            match self.deps.platform.delete_server(&token, platform_server_id) {
                Ok(()) => {}
                Err(error) if error.code() == "not_found" => return Ok(()),
                Err(error) => return Err(error.into()),
            }
        }

        Ok(())
    }

    pub fn devices(&self) -> Result<Vec<AccountDevice>, AccountError> {
        let token = self.token()?;

        Ok(self
            .deps
            .platform
            .devices(&token)?
            .iter()
            .map(device_of)
            .collect())
    }

    /// This computer's own device is refused: signing out is the gesture for that, and it says what it costs.
    pub fn revoke_device(&self, device_id: &str) -> Result<(), AccountError> {
        let own = self.deps.vault.view().device.map(|device| device.id);

        if own.as_deref() == Some(device_id) {
            return Err(AccountError::OwnDevice);
        }

        let token = self.token()?;

        Ok(self.deps.platform.remove_device(&token, device_id)?)
    }

    pub fn key_approvals(&self) -> Result<Vec<PendingKeyApproval>, AccountError> {
        let token = self.token()?;

        Ok(self.deps.platform.key_approvals(&token)?)
    }

    pub fn approve_key(
        &self,
        approval: &KeyApprovalSubmission,
    ) -> Result<KeyApprovalReceipt, AccountError> {
        let token = self.token()?;

        Ok(self.deps.platform.approve_key(&token, approval)?)
    }

    pub fn backups(
        &self,
        platform_server_id: Option<&str>,
    ) -> Result<Vec<PlatformBackup>, AccountError> {
        let token = self.token()?;

        Ok(self.deps.platform.backups(&token, platform_server_id)?)
    }

    pub fn backup_restored(
        &self,
        backup_id: &str,
        platform_server_id: &str,
    ) -> Result<(), AccountError> {
        let token = self.token()?;

        Ok(self
            .deps
            .platform
            .backup_restored(&token, backup_id, platform_server_id)?)
    }
}
