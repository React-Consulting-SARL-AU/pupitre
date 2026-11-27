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
