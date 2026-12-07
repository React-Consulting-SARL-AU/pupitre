use std::time::Duration;

use pupitre_contract::commands::{
    DEFAULT_TIMEOUT, FOLLOW_LIMIT, call_timeout, checked_params, follow_ran_its_course,
    needs_privilege, requires_privilege, timeout_of,
};
use pupitre_contract::compat::{
    Compatibility, Side, agent_floor_for, compatibility, generation_of, generations,
};
use serde_json::json;

#[test]
fn params_are_read_through_the_schema_definition_the_command_names() {
    assert!(matches!(
        checked_params("service.start", json!({ "id": "db.postgres" })),
        Some(Ok(_))
    ));
    assert!(matches!(
        checked_params("service.start", json!({})),
        Some(Err(_))
    ));
    assert!(matches!(
        checked_params("project.git_status", json!({ "name": "shop" })),
        Some(Ok(_))
    ));
    assert!(checked_params("no.such", json!({})).is_none());
}

#[test]
fn timeouts_follow_the_shared_table() {
    assert_eq!(DEFAULT_TIMEOUT, Duration::from_secs(60));
    assert_eq!(timeout_of("ping"), Duration::from_secs(10));
    assert_eq!(timeout_of("install"), Duration::from_secs(1800));
    assert_eq!(timeout_of("enroll"), Duration::from_secs(60));
    assert_eq!(timeout_of("service.start"), Duration::from_secs(240));
    assert_eq!(timeout_of("fs.read"), DEFAULT_TIMEOUT);
}

#[test]
fn a_followed_journal_is_given_the_agents_quarter_hour_and_a_minute() {
    let follow = json!({ "name": "shop", "process": "web", "follow": true });
    let tail = json!({ "name": "shop", "process": "web", "lines": 50 });

    assert_eq!(
        call_timeout("project.logs", Some(&follow)),
        Duration::from_secs(16 * 60)
    );
    assert_eq!(
        call_timeout(
            "service.logs",
            Some(&json!({ "id": "db.postgres", "follow": true }))
        ),
        Duration::from_secs(16 * 60)
    );
    assert_eq!(call_timeout("project.logs", Some(&tail)), DEFAULT_TIMEOUT);
    assert_eq!(
        call_timeout("install", Some(&follow)),
        timeout_of("install")
    );
    assert_eq!(call_timeout("ping", None), timeout_of("ping"));
}

#[test]
fn only_a_follow_the_agent_ended_at_its_limit_is_reopened() {
    assert_eq!(FOLLOW_LIMIT, Duration::from_secs(15 * 60));
    assert!(follow_ran_its_course(
        FOLLOW_LIMIT + Duration::from_millis(40)
    ));
    assert!(!follow_ran_its_course(Duration::from_millis(5)));
}

#[test]
fn a_command_stays_privileged_until_listed_as_limited() {
    assert!(!needs_privilege("snapshot"));
    assert!(!needs_privilege("project.up"));
    assert!(needs_privilege("install"));
    assert!(needs_privilege("harden"));
}

#[test]
fn a_limited_command_turns_privileged_when_it_unprotects_or_downgrades() {
    let open = json!({ "name": "shop", "protected": false });
    let process_open =
        json!({ "name": "shop", "processes": [{ "name": "web", "protected": false }] });
    let patch_open = json!({ "name": "shop", "patch": { "protected": false } });

    assert!(!requires_privilege(
        "project.add",
        Some(&json!({ "name": "shop" }))
    ));
    assert!(requires_privilege("project.add", Some(&open)));
    assert!(requires_privilege("project.add", Some(&process_open)));
    assert!(requires_privilege("project.update", Some(&patch_open)));
    assert!(!requires_privilege("project.update", Some(&open)));
    assert!(requires_privilege(
        "agent.upgrade",
        Some(&json!({ "allow_downgrade": true }))
    ));
    assert!(!requires_privilege("agent.upgrade", None));
    assert!(requires_privilege("install", None));
}

#[test]
fn the_sheet_ends_on_the_protocol_of_the_contract() {
    assert_eq!(
        generations().last().map(|g| g.protocol),
        Some(pupitre_contract::PROTOCOL_VERSION)
    );
}

#[test]
fn files_a_version_under_the_latest_generation_it_reaches() {
    assert_eq!(
        generation_of(Side::App, "0.1.9").map(|g| g.protocol),
        Some(1)
    );
    assert_eq!(
        generation_of(Side::App, "1.9.9").map(|g| g.protocol),
        Some(2)
    );
    assert_eq!(
        generation_of(Side::App, "9.9.9").map(|g| g.protocol),
        Some(3)
    );
    assert_eq!(
        generation_of(Side::Agent, "0.4.2").map(|g| g.protocol),
        Some(2)
    );
    assert_eq!(
        generation_of(Side::App, "0.9.1").map(|g| g.app),
        Some("0.2.0")
    );
    assert_eq!(generation_of(Side::App, "0.0.9"), None);
    assert_eq!(generation_of(Side::Agent, "v0.1.0-3-gabc1234"), None);
    assert_eq!(
        generation_of(Side::App, "0.1.0-beta.1").map(|g| g.protocol),
        Some(1)
    );
}

#[test]
fn names_the_agent_an_app_drives() {
    assert_eq!(agent_floor_for("0.9.1"), Some("0.2.0"));
    assert_eq!(agent_floor_for("1.3.0"), Some("1.0.0"));
    assert_eq!(agent_floor_for("2.0.0"), Some("2.0.0"));
    assert_eq!(agent_floor_for("0.0.1"), None);
    assert_eq!(agent_floor_for("dev"), None);
}

#[test]
fn judges_compatibility_like_the_shared_sheet() {
    let cases = [
        ("0.1.0", "0.1.0", Compatibility::Ok),
        ("0.9.1", "0.2.0", Compatibility::Ok),
        ("1.4.0", "1.0.0", Compatibility::Ok),
        ("0.9.1", "1.0.0", Compatibility::AppTooOld),
        ("1.0.0", "0.9.1", Compatibility::AgentTooOld),
        ("1.0.0-rc.1", "1.0.0", Compatibility::Ok),
        ("2.0.0", "2.1.0", Compatibility::Ok),
        ("1.4.0", "2.0.0", Compatibility::AppTooOld),
        ("2.0.0", "1.2.1", Compatibility::AgentTooOld),
        ("0.1.0-beta.1", "0.1.0", Compatibility::Ok),
        ("0.1.0", "v0.1.0-3-gabc1234", Compatibility::Unknown),
        ("dev", "0.1.0", Compatibility::Unknown),
        ("0.0.1", "0.1.0", Compatibility::AppTooOld),
        ("0.1.0", "0.0.1", Compatibility::AgentTooOld),
        ("0.1.2", "0.2.0", Compatibility::AppTooOld),
        ("0.2.0", "0.1.2", Compatibility::AgentTooOld),
    ];

    for (app, agent, expected) in cases {
        assert_eq!(compatibility(app, agent), expected, "{app} / {agent}");
    }
}
