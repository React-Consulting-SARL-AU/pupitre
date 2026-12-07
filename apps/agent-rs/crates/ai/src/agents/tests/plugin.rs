use gocompat::json;
use modtest::FakeSys;

use super::super::{SKILLS_DIR, configured, deploy, marketplace_dir, plugin_id};
use super::{CLAUDE_CLI, context, mcp_calls, with_plugin};
use crate::testing::{every_step_skipped, laid, text, untouched_by};

const INSTALLED: &str = "/home/dev/.claude/plugins/installed_plugins.json";

fn installed_version(fake: &FakeSys) -> String {
    let document = json::decode(text(fake, INSTALLED).as_bytes()).unwrap();

    document["plugins"][plugin_id()][0]["version"].as_str().unwrap_or_default().to_string()
}

fn manifest_version(fake: &FakeSys) -> String {
    let manifest =
        json::decode(text(fake, &format!("{}/ppt/.claude-plugin/plugin.json", marketplace_dir(&with_plugin()))).as_bytes()).unwrap();

    manifest["version"].as_str().unwrap_or_default().to_string()
}

#[test]
fn claude_code_takes_the_skills_and_the_subagent_as_the_ppt_plugin() {
    let fake = FakeSys::new();
    fake.lock().users.insert("dev".into(), "/home/dev".into());
    let ctx = context(&fake);
    let target = with_plugin();
    let dir = marketplace_dir(&target);

    deploy(&ctx, &target).unwrap();

    let marketplace = text(&fake, &format!("{dir}/.claude-plugin/marketplace.json"));
    assert!(
        marketplace.contains(r#""name":"pupitre""#) && marketplace.contains(r#""source":"./ppt""#),
        "the marketplace lists ppt:\n{marketplace}"
    );

    let ship = text(&fake, &format!("{dir}/ppt/skills/ship/SKILL.md"));
    assert!(ship.contains("---\nname: ship\n"), "the plugin namespaces the skill, its own name stays bare:\n{ship}");
    assert!(ship.contains("`ppt:ship` is this skill") && ship.contains("the ppt:branch skill"), "the skills name each other as ppt:<name>");
    assert!(ship.contains(r#"subagent_type: "ppt:git-shipper""#), "the subagent is called by its plugin name");
    assert!(laid(&fake, &format!("{dir}/ppt/agents/git-shipper.md")), "the subagent comes with the plugin");

    assert!(!laid(&fake, &format!("{SKILLS_DIR}/ppt-ship/SKILL.md")), "Claude Code takes no loose skill folder");
    assert!(!laid(&fake, &format!("{}/skills/ppt-ship/SKILL.md", target.config_dir)), "Claude Code takes no loose skill folder");

    let plugin_calls: Vec<Vec<String>> = mcp_calls(&fake).into_iter().map(|call| call.argv).filter(|argv| argv[1] == "plugin").collect();
    assert_eq!(
        plugin_calls,
        [
            vec![CLAUDE_CLI.to_string(), "plugin".into(), "marketplace".into(), "add".into(), dir.clone()],
            vec![CLAUDE_CLI.to_string(), "plugin".into(), "install".into(), plugin_id(), "--scope".into(), "user".into()],
            vec![CLAUDE_CLI.to_string(), "plugin".into(), "update".into(), plugin_id(), "--scope".into(), "user".into()],
        ],
        "the client's own CLI installs the plugin"
    );
    assert!(mcp_calls(&fake).iter().all(|call| call.user == "dev"), "the plugin is dev's");

    assert_eq!(installed_version(&fake), manifest_version(&fake), "the recorded version is the one laid");
    assert!(configured(&ctx, &target), "an installed plugin reads as configured");
}

#[test]
fn a_second_deploy_leaves_the_plugin_alone() {
    let fake = FakeSys::new();
    fake.lock().users.insert("dev".into(), "/home/dev".into());

    deploy(&context(&fake), &with_plugin()).unwrap();

    let ctx = context(&fake);
    untouched_by(&fake, || deploy(&ctx, &with_plugin()).unwrap());

    every_step_skipped(&ctx);
}

#[test]
fn a_plugin_recorded_at_another_version_is_brought_up_to_date() {
    let fake = FakeSys::new();
    fake.lock().users.insert("dev".into(), "/home/dev".into());

    deploy(&context(&fake), &with_plugin()).unwrap();

    let stale = text(&fake, INSTALLED).replace(&manifest_version(&fake), "1.0.0-000000000000");
    fake.lock().files.insert(INSTALLED.into(), stale.into_bytes());

    let ctx = context(&fake);
    assert!(!configured(&ctx, &with_plugin()), "a plugin at an older version is not configured");

    deploy(&ctx, &with_plugin()).unwrap();

    assert_eq!(installed_version(&fake), manifest_version(&fake), "the update records the version laid");
    assert!(configured(&ctx, &with_plugin()));
}

#[test]
fn the_loose_subagent_an_earlier_agent_laid_is_retired() {
    let fake = FakeSys::new();
    fake.lock().users.insert("dev".into(), "/home/dev".into());
    let target = with_plugin();
    let loose = format!("{}/agents/git-shipper.md", target.config_dir);
    let own = format!("{}/agents/reviewer.md", target.config_dir);

    {
        let mut state = fake.lock();
        state.files.insert(
            loose.clone(),
            b"---\nname: git-shipper\ndescription: Stages, commits and pushes the current work. Writes the commit message.\n---\n".to_vec(),
        );
        state.files.insert(own.clone(), b"---\nname: reviewer\n---\n".to_vec());
    }

    deploy(&context(&fake), &target).unwrap();

    assert!(!laid(&fake, &loose), "the plugin carries the subagent now");
    assert!(laid(&fake, &own), "the client's own subagent stays");
}
