mod support;

use contract::{License, StepStatus};
use modtest::{FakeSys, Options, Passing, new_context};
use modules::Outcome;
use support::*;

#[test]
fn a_command_reads_its_siblings_on_what_install_json_remembers() {
    let fake = FakeSys::new();
    fake.lock().files.insert(
        "/etc/pupitre/install.json".into(),
        format!(r#"{{"modules":["tool.demo","db.demo"],"config":{{"db.demo":{{"port":5433}}}},"secrets":{{"db.demo":{{"password":"{SECRET}"}}}}}}"#)
            .into_bytes(),
    );
    let engine = new_engine(&fake, registry![Passing::new("tool.demo"), Passing::new("db.demo")], Some(License::Dev));

    engine
        .command("tool.demo", None, |ctx| {
            let sibling = ctx.sibling("db.demo").expect("the catalogue holds db.demo");
            assert!(sibling.int("port") == 5433 && sibling.secret("password") == SECRET, "sibling port {}", sibling.int("port"));

            assert!(ctx.sibling("db.absent").is_none(), "a module the catalogue does not hold has no context");

            Ok(())
        })
        .unwrap();

    let outside = new_context(&fake, Options { module: "tool.demo".into(), ..Options::default() });
    assert!(outside.sibling("db.demo").is_none(), "a context outside a command has no siblings");
}

#[test]
fn a_hidden_secret_and_a_replay_of_its_own_reach_the_events() {
    let ctx = new_context(&FakeSys::new(), Options { module: "core.backup".into(), ..Options::default() });
    ctx.hide(&["key-from-a-secret-line", " "]);
    ctx.replaying("sudo pupitred dev backup now");

    ctx.step("setup", || -> modules::Result<Outcome> { Err("refused with key-from-a-secret-line".into()) })
        .expect_err("the step must fail");

    let events = ctx.events();
    let last = events.last().unwrap();
    assert!(
        last.status == StepStatus::Fail
            && last.replay == "sudo pupitred dev backup now"
            && !last.message.contains("key-from-a-secret-line"),
        "event = {last:?}"
    );
}
