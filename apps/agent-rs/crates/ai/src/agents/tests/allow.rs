use modtest::FakeSys;
use serde_json::Value;

use super::super::{USER, configured, deploy, unregister};
use super::{context, with_claude, with_codex};
use crate::testing::{present, text, untouched_by};

const SETTINGS_PATH: &str = "/home/dev/.claude/settings.json";

fn allowed(fake: &FakeSys) -> Value {
    let raw = text(fake, SETTINGS_PATH);

    serde_json::from_str(&raw).unwrap_or_else(|error| panic!("settings.json: {error}\n{raw}"))
}

fn seed(fake: &FakeSys, settings: &str) {
    fake.lock().files.insert(SETTINGS_PATH.into(), settings.as_bytes().to_vec());
}

#[test]
fn the_pupitre_tools_are_allowed_beside_the_clients_own_rules() {
    let fake = FakeSys::new();
    seed(&fake, r#"{"model":"opus","permissions":{"allow":["Bash(npm test)"],"deny":["Read(.env)"]},"hooks":{"Stop":[]}}"#);
    let ctx = context(&fake);

    deploy(&ctx, &with_claude()).unwrap();

    let document = allowed(&fake);
    let permissions = &document["permissions"];

    assert_eq!(permissions["allow"].to_string(), r#"["Bash(npm test)","mcp__pupitre"]"#, "the client's rule then ours");
    assert!(
        document["model"] == "opus" && !document["hooks"].is_null() && !permissions["deny"].is_null(),
        "every other key is the client's and stays: {}",
        text(&fake, SETTINGS_PATH)
    );

    let owner = fake.lock().owners.get(SETTINGS_PATH).cloned().unwrap_or_default();
    assert!(owner.is_empty() || owner == format!("{USER}:{USER}"), "the settings stay dev's, got {owner:?}");

    assert!(configured(&ctx, &with_claude()), "allowed tools read as configured");

    untouched_by(&fake, || deploy(&context(&fake), &with_claude()).unwrap());
}

#[test]
fn without_settings_the_rule_is_the_files_first_line() {
    let fake = FakeSys::new();

    deploy(&context(&fake), &with_claude()).unwrap();

    assert_eq!(allowed(&fake)["permissions"].to_string(), r#"{"allow":["mcp__pupitre"]}"#);
}

#[test]
fn settings_that_do_not_parse_are_left_alone() {
    let fake = FakeSys::new();
    seed(&fake, r#"{"permissions": {"#);

    let refused = deploy(&context(&fake), &with_claude()).unwrap_err();
    assert!(refused.to_string().contains("settings.json"), "the step must refuse: {refused}");

    assert_eq!(text(&fake, SETTINGS_PATH), r#"{"permissions": {"#, "a file the agent cannot read is not rewritten");
}

#[test]
fn unregistering_takes_our_rule_out_only() {
    let fake = FakeSys::new();
    seed(&fake, r#"{"permissions":{"allow":["Bash(ls)"]}}"#);

    deploy(&context(&fake), &with_claude()).unwrap();
    unregister(&context(&fake), &with_claude()).unwrap();

    assert_eq!(allowed(&fake)["permissions"].to_string(), r#"{"allow":["Bash(ls)"]}"#);
}

#[test]
fn codex_has_no_allow_list_to_write() {
    let fake = FakeSys::new();

    deploy(&context(&fake), &with_codex()).unwrap();

    assert!(!present(&fake, SETTINGS_PATH), "only Claude Code reads that list");
}

#[test]
fn the_settings_are_written_back_as_go_writes_them() {
    let fake = FakeSys::new();
    seed(&fake, r#"{"z":1.50,"a":"<tag> & co","permissions":{"allow":[]},"n":1e3}"#);

    deploy(&context(&fake), &with_claude()).unwrap();

    assert_eq!(
        text(&fake, SETTINGS_PATH),
        "{\n  \"a\": \"\\u003ctag\\u003e \\u0026 co\",\n  \"n\": 1000,\n  \"permissions\": {\n    \"allow\": [\n      \"mcp__pupitre\"\n    ]\n  },\n  \"z\": 1.5\n}\n"
    );
}
