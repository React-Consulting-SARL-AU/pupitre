use modtest::{FakeSys, Options, new_context};
use modules::{Context, Module as _};
use runtime::mise;

use super::manifest::manifest;
use super::module::{CLI, CONFIG_DIR};
use super::{ID, Module};
use crate::agents::{PROJECTS_DIR, SKILLS_DIR};
use crate::testing::{every_step_skipped, laid, no_step_failed, present, step_error, text, untouched_by};

fn context(fake: &FakeSys) -> Context {
    new_context(fake, Options { manifest: manifest(), ..Options::default() })
}

fn install(fake: &FakeSys) -> Context {
    let ctx = context(fake);

    Module.install(&ctx).unwrap();
    Module.configure(&ctx).unwrap();
    no_step_failed(&ctx);

    ctx
}

#[test]
fn first_install_lays_down_the_cli_the_context_and_the_skills() {
    let fake = FakeSys::new();

    install(&fake);

    let tools = fake.lock().tools.clone();
    assert!(tools.get(CLI.tool).is_some_and(|version| !version.is_empty()), "the CLI must be installed by mise: {tools:?}");

    let written = text(&fake, &format!("{CONFIG_DIR}/copilot-instructions.md"));
    assert!(written.contains(PROJECTS_DIR) && written.contains(SKILLS_DIR), "the machine context must name the folders:\n{written}");

    for path in [format!("{SKILLS_DIR}/ppt-project-env/SKILL.md"), format!("{CONFIG_DIR}/skills/ppt-ship/SKILL.md")] {
        assert!(laid(&fake, &path), "{path} was not laid down");
    }

    let status = Module.status(&context(&fake)).unwrap();
    assert!(status.installed && status.configured, "status = {status:?}");
}

#[test]
fn replay_mutates_nothing() {
    let fake = FakeSys::new();
    install(&fake);

    let ctx = untouched_by(&fake, || install(&fake));

    every_step_skipped(&ctx);
}

#[test]
fn uninstall_keeps_what_the_client_holds() {
    let fake = FakeSys::new();
    install(&fake);

    let config = format!("{CONFIG_DIR}/config.json");
    fake.lock().files.insert(config.clone(), b"{}".to_vec());

    Module.uninstall(&context(&fake)).unwrap();

    assert!(fake.lock().tools.get(CLI.tool).is_none_or(String::is_empty), "the CLI must go");
    assert!(!present(&fake, &format!("{CONFIG_DIR}/copilot-instructions.md")), "the context this module wrote must go");
    assert!(present(&fake, &config), "{config} is the client's");
}

#[test]
fn failed_install_carries_its_replay_command() {
    let fake = FakeSys::new();
    fake.lock().files.insert(mise::PATH.into(), b"mise".to_vec());
    fake.lock().fail_program("mise", "mise: npm backend unavailable");

    let refused = Module.install(&context(&fake)).unwrap_err();
    assert_eq!(step_error(&refused).replay, format!("sudo pupitred install --only={ID}"));
}

#[test]
fn the_module_reports_no_account() {
    assert!(Module.account().is_none(), "the module must not claim an account check it cannot make");
}
