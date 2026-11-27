use modtest::FakeSys;

use super::super::{MCP_NAME, PLAYWRIGHT_NAME, PROJECTS_DIR, SKILLS_DIR, Target, USER, configured, deploy, forget};
use super::{context, demo};
use crate::testing::{every_step_skipped, laid, text, untouched_by};

#[test]
fn the_skills_and_the_subagent_are_laid_down() {
    let fake = FakeSys::new();

    deploy(&context(&fake), &demo()).unwrap();

    for skill in ["branch", "pr", "project-env", "server-dev", "ship"] {
        let body = text(&fake, &format!("{SKILLS_DIR}/{skill}/SKILL.md"));

        assert!(!body.is_empty(), "the skill {skill} is missing");
        assert!(body.contains("---"), "the skill {skill} lost its front matter");
        assert_eq!(
            text(&fake, &format!("{}/skills/{skill}/SKILL.md", demo().config_dir)),
            body,
            "the skill {skill} must be the same on both sides"
        );
    }

    assert!(laid(&fake, &format!("{}/agents/git-shipper.md", demo().config_dir)), "the subagent is missing");

    let owners = fake.lock().owners.clone();
    let dev = format!("{USER}:{USER}");

    assert_eq!(owners.get(&format!("{SKILLS_DIR}/ship/SKILL.md")), Some(&dev), "the skills belong to {USER}");

    // A root-owned folder made on the way locks dev out of everything under it.
    let config = demo().config_dir;
    for dir in ["/home/dev/.agents".to_string(), SKILLS_DIR.into(), config.clone(), format!("{config}/skills"), format!("{config}/agents")]
    {
        assert_eq!(owners.get(&dir), Some(&dev), "{dir} belongs to {:?}", owners.get(&dir));
    }
}

#[test]
fn the_context_names_what_the_agent_needs_to_know() {
    let fake = FakeSys::new();
    let ctx = context(&fake);

    deploy(&ctx, &demo()).unwrap();

    let written = text(&fake, &format!("{}/DEMO.md", demo().config_dir));

    for want in [
        PROJECTS_DIR.to_string(),
        SKILLS_DIR.into(),
        "`dev`".into(),
        format!("`{MCP_NAME}`"),
        format!("`{PLAYWRIGHT_NAME}`"),
        "PUPITRE_LOCAL_URL".into(),
        "serveur Linux".into(),
    ] {
        assert!(written.contains(&want), "the context lacks {want:?}:\n{written}");
    }

    assert!(configured(&ctx, &demo()), "a written context reads as configured");
}

#[test]
fn a_target_without_context_file_reads_as_configured_on_its_skills() {
    let fake = FakeSys::new();
    let ctx = context(&fake);
    let skills_only = Target { config_dir: "/home/dev/.demo".into(), skills: true, ..Target::default() };

    assert!(!configured(&ctx, &skills_only), "nothing is down yet");

    deploy(&ctx, &skills_only).unwrap();

    assert!(ctx.events().iter().all(|event| event.step != "write-context"), "a target without a context file writes none");
    assert!(laid(&fake, &format!("{}/skills/ship/SKILL.md", skills_only.config_dir)), "the skills must be laid down all the same");
    assert!(configured(&ctx, &skills_only), "skills down reads as configured");

    forget(&ctx, &skills_only).unwrap();
}

#[test]
fn a_second_deploy_changes_nothing() {
    let fake = FakeSys::new();

    deploy(&context(&fake), &demo()).unwrap();

    let ctx = context(&fake);
    untouched_by(&fake, || deploy(&ctx, &demo()).unwrap());

    every_step_skipped(&ctx);
}

#[test]
fn an_edited_skill_is_put_back() {
    let fake = FakeSys::new();

    deploy(&context(&fake), &demo()).unwrap();

    let ship = format!("{SKILLS_DIR}/ship/SKILL.md");
    let own = format!("{SKILLS_DIR}/perso/SKILL.md");
    let original = text(&fake, &ship);

    fake.lock().files.insert(ship.clone(), b"edited".to_vec());
    fake.lock().files.insert(own.clone(), b"the client's own skill".to_vec());

    deploy(&context(&fake), &demo()).unwrap();

    assert_eq!(text(&fake, &ship), original, "the shipped skill must be restored");
    assert_eq!(text(&fake, &own), "the client's own skill", "a skill the client added is none of our business");
}
