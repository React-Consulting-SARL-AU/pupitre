use platform::{
    AccountIdentity, AccountLicense, AccountState, AccountView, BuildKind, MeServers, RightSource,
    TOLERANCE_MS, UsageRight, usage_right_of,
};

use super::{Gate, gate_of, skippable_of};

const CONSOLE: &str = "https://platform.invalid/dashboard";
const NOW: i64 = 1_800_000_000_000;

fn identity(license: AccountLicense, used: u32, limit: u32) -> AccountIdentity {
    AccountIdentity {
        email: "owner@example.test".to_owned(),
        name: "Owner".to_owned(),
        organization: None,
        organizations: Vec::new(),
        role: Some("owner".to_owned()),
        license,
        servers: Some(MeServers { used, limit }),
        license_grant: None,
    }
}

fn stamp(millis: i64) -> String {
    chrono::DateTime::from_timestamp_millis(millis)
        .map(|moment| moment.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_default()
}

/// The state the account answers, its right worked out by the platform crate as the app reads it.
fn state(
    build: BuildKind,
    identity: Option<AccountIdentity>,
    checked_ms: Option<i64>,
) -> AccountState {
    let view = AccountView {
        identity,
        device: None,
        checked_at: checked_ms.map(stamp),
    };
    let usage = usage_right_of(&view, build, CONSOLE, NOW);

    AccountState {
        build,
        console_url: CONSOLE.to_owned(),
        view,
        usage,
        refusal: None,
        sealed: true,
    }
}

#[test]
fn a_signed_out_production_build_is_held_at_the_gate() {
    let signed_out = state(BuildKind::Production, None, None);

    assert!(matches!(signed_out.usage, UsageRight::Absent { .. }));
    assert_eq!(gate_of(Some(&signed_out), false, false), Gate::Closed);
    assert!(!skippable_of(&signed_out));
}

#[test]
fn nothing_is_guessed_before_the_keychain_answers() {
    assert_eq!(gate_of(None, false, false), Gate::Reading);
}

#[test]
fn a_suspended_organization_is_told_apart_from_one_past_its_free_servers() {
    let suspended = state(
        BuildKind::Production,
        Some(identity(AccountLicense::Suspended, 2, 3)),
        Some(NOW),
    );
    let past_free = state(
        BuildKind::Production,
        Some(identity(AccountLicense::Suspended, 5, 3)),
        Some(NOW),
    );

    assert!(matches!(suspended.usage, UsageRight::Suspended { .. }));
    assert!(matches!(past_free.usage, UsageRight::Unlicensed { .. }));
    assert_eq!(gate_of(Some(&suspended), false, false), Gate::Closed);
    assert_eq!(gate_of(Some(&past_free), false, false), Gate::Closed);
}

#[test]
fn the_licence_holds_seven_days_offline_and_not_a_moment_more() {
    let valid = || Some(identity(AccountLicense::Valid, 1, 3));
    let at_the_edge = state(BuildKind::Production, valid(), Some(NOW - TOLERANCE_MS));
    let past_it = state(BuildKind::Production, valid(), Some(NOW - TOLERANCE_MS - 1));

    assert!(matches!(
        at_the_edge.usage,
        UsageRight::Granted {
            source: RightSource::Cache,
            ..
        }
    ));
    assert_eq!(gate_of(Some(&at_the_edge), false, false), Gate::Open);
    assert!(matches!(past_it.usage, UsageRight::Stale { .. }));
    assert_eq!(gate_of(Some(&past_it), false, false), Gate::Closed);
}

struct HeldVault(std::sync::Mutex<AccountView>);

impl platform::AccountVault for HeldVault {
    fn token(&self) -> Option<String> {
        None
    }

    fn keep(&self, _: &str) {}

    fn view(&self) -> AccountView {
        self.0
            .lock()
            .map(|view| view.clone())
            .unwrap_or_else(|error| panic!("{error}"))
    }

    fn remember(&self, view: AccountView) {
        if let Ok(mut held) = self.0.lock() {
            *held = view;
        }
    }

    fn clear(&self) {}

    fn sealed(&self) -> bool {
        true
    }
}

struct FakeClock(std::sync::Arc<std::sync::atomic::AtomicI64>);

impl platform::Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn wait(&self, _: std::time::Duration) {}
}

/// A licence checked at `NOW`, read again every hour on a clock the test moves: the gate closes in the session
/// itself once the seven days run out, with no restart.
#[gpui::test]
fn a_session_left_open_closes_its_gate_once_the_offline_tolerance_runs_out(
    cx: &mut gpui::TestAppContext,
) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, Ordering};

    use crate::i18n::Locale;
    use crate::stores::account::{AccountArea, RECHECK};
    use crate::testing;

    let now = Arc::new(AtomicI64::new(NOW));
    let view = AccountView {
        identity: Some(identity(AccountLicense::Valid, 1, 3)),
        device: None,
        checked_at: Some(stamp(NOW)),
    };
    let deps = platform::AccountDeps {
        platform: platform::PlatformClient::new("https://platform.invalid".to_owned()),
        vault: Box::new(HeldVault(std::sync::Mutex::new(view))),
        device_key: Box::new(|| Err("no key in a test".to_owned())),
        device_name: "test".to_owned(),
        build: BuildKind::Production,
        support: "support@example.test".to_owned(),
        clock: Box::new(FakeClock(now.clone())),
        open_url: Box::new(|_| {}),
    };

    cx.update(|cx| testing::app(Locale::En, cx));
    testing::settle(&cx.executor());

    let area = cx.update(AccountArea::get);
    let gate = |cx: &mut gpui::TestAppContext| area.read_with(cx, |area, _| area.gate());

    area.update(cx, |area, cx| {
        area.hold_account(platform::Account::new(deps), cx)
    });
    testing::settle(&cx.executor());
    assert_eq!(gate(cx), Gate::Open);

    now.store(NOW + TOLERANCE_MS - 1, Ordering::SeqCst);
    cx.executor().advance_clock(RECHECK);
    testing::settle(&cx.executor());
    assert_eq!(
        gate(cx),
        Gate::Open,
        "offline within the seven days, still open"
    );

    now.store(NOW + TOLERANCE_MS + 1, Ordering::SeqCst);
    cx.executor().advance_clock(RECHECK);
    testing::settle(&cx.executor());
    assert_eq!(
        gate(cx),
        Gate::Closed,
        "past the seven days, closed in the session"
    );
}

#[test]
fn only_a_development_build_whose_right_is_granted_may_skip_the_account() {
    let development = state(BuildKind::Development, None, None);
    let suspended_development = state(
        BuildKind::Development,
        Some(identity(AccountLicense::Suspended, 2, 3)),
        Some(NOW),
    );
    let production = state(BuildKind::Production, None, None);

    assert!(skippable_of(&development));
    assert_eq!(gate_of(Some(&development), false, false), Gate::Closed);
    assert_eq!(gate_of(Some(&development), true, false), Gate::Open);
    assert!(!skippable_of(&suspended_development));
    assert_eq!(
        gate_of(Some(&suspended_development), true, false),
        Gate::Closed
    );
    assert!(!skippable_of(&production));
    assert_eq!(gate_of(Some(&production), true, false), Gate::Closed);
}

#[test]
fn the_demo_never_shows_the_gate() {
    let signed_out = state(BuildKind::Production, None, None);

    assert_eq!(gate_of(None, false, true), Gate::Open);
    assert_eq!(gate_of(Some(&signed_out), false, true), Gate::Open);
}
