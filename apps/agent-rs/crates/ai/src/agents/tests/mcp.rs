use contract::StepStatus;
use modtest::FakeSys;

use super::super::mcp::{claude_registered, codex_registered, pupitre_server};
use super::super::{SKILLS_DIR, USER, configured, deploy, unregister};
use super::{CLAUDE_CLI, context, demo, mcp_calls, with_claude};
use crate::testing::{laid, text};

const CLAUDE_JSON: &str = "/home/dev/.claude.json";

fn registered() -> String {
    format!(r#"{{"numStartups":12,"mcpServers":{{"pupitre":{{"type":"stdio","command":"{}","args":["mcp"],"env":{{}}}}}}}}"#, sudo::BINARY)
}

#[test]
fn claude_code_is_given_the_pupitre_server_by_its_own_cli() {
    let fake = FakeSys::new();
    fake.lock().files.insert(
        CLAUDE_JSON.into(),
        br#"{"numStartups":12,"mcpServers":{"pupitre":{"command":"/opt/old/pupitred","args":["mcp"]}}}"#.to_vec(),
    );
    let ctx = context(&fake);

    assert!(!configured(&ctx, &with_claude()), "nothing is registered yet");

    deploy(&ctx, &with_claude()).unwrap();

    let calls = mcp_calls(&fake);
    assert_eq!(calls.len(), 2, "calls = {:?}", fake.lock().commands());

    let add = calls[1].argv.join(" ");
    assert!(
        add == format!("{CLAUDE_CLI} mcp add --scope user pupitre -- {} mcp", sudo::BINARY) && calls[1].user == USER,
        "the server is added for dev, at user scope: {add:?} as {:?}",
        calls[1].user
    );

    assert!(calls[0].argv.iter().any(|word| word == "remove"), "a stale entry under our name goes first: {:?}", calls[0].argv);

    assert!(
        configured(&ctx, &with_claude()) && text(&fake, CLAUDE_JSON).contains(r#""numStartups":12"#),
        "a registered server reads as configured, the rest of the file kept: {}",
        text(&fake, CLAUDE_JSON)
    );

    fake.lock().calls.clear();
    let again = context(&fake);

    deploy(&again, &with_claude()).unwrap();

    assert!(mcp_calls(&fake).is_empty(), "a registered server is not asked again: {:?}", fake.lock().commands());

    for event in again.events().into_iter().filter(|event| event.step == "register-mcp") {
        assert_eq!(event.status, StepStatus::Skip, "register-mcp");
    }
}

#[test]
fn an_add_that_registers_nothing_fails_the_step() {
    let fake = FakeSys::new();
    fake.lock().answer("mcp add", "");

    let refused = deploy(&context(&fake), &with_claude()).unwrap_err();
    assert!(refused.to_string().contains(".claude.json"), "the step must say the server is still missing: {refused}");
}

#[test]
fn unregister_removes_only_our_server() {
    let fake = FakeSys::new();
    fake.lock().files.insert(CLAUDE_JSON.into(), registered().into_bytes());

    unregister(&context(&fake), &with_claude()).unwrap();

    let calls = mcp_calls(&fake);
    assert!(calls.len() == 1 && calls[0].argv[1..].join(" ") == "mcp remove --scope user pupitre", "calls = {:?}", fake.lock().commands());

    fake.lock().calls.clear();
    fake.lock().files.insert(CLAUDE_JSON.into(), br#"{"mcpServers":{}}"#.to_vec());

    unregister(&context(&fake), &with_claude()).unwrap();
    assert!(mcp_calls(&fake).is_empty(), "nothing registered, nothing asked: {:?}", fake.lock().commands());
}

#[test]
fn claude_reads_our_server_only() {
    let binary = sudo::BINARY;

    for (config, want) in [
        (registered(), true),
        (r#"{"mcpServers":{"pupitre":{"command":"/usr/bin/other","args":["mcp"]}}}"#.into(), false),
        (format!(r#"{{"mcpServers":{{"pupitre":{{"command":"{binary}","args":["mcp","--debug"]}}}}}}"#), false),
        (r#"{"mcpServers":{"playwright":{"command":"npx"}}}"#.into(), false),
        ("not json".into(), false),
    ] {
        assert_eq!(claude_registered(config.as_bytes(), &pupitre_server()), want, "{config}");
    }
}

#[test]
fn codex_reads_our_table_only() {
    let binary = sudo::BINARY;
    let ours = format!(
        "model = \"gpt-5\"\n\n[mcp_servers.pupitre]\ncommand = \"{binary}\"\nargs = [ \"mcp\" ]\n\n[mcp_servers.other]\ncommand = \"npx\"\nargs = [\"x\"]\n"
    );
    let theirs = format!("[mcp_servers.other]\ncommand = \"{binary}\"\nargs = [\"mcp\"]\n");
    let stale = "[mcp_servers.pupitre]\ncommand = \"/opt/old/pupitred\"\nargs = [\"mcp\"]\n".to_string();

    for (config, want) in [(ours, true), (theirs, false), (stale, false), (String::new(), false)] {
        assert_eq!(codex_registered(config.as_bytes(), &pupitre_server()), want, "{config:?}");
    }
}

#[test]
fn the_retired_capture_skill_goes_and_a_clients_own_stays() {
    let fake = FakeSys::new();
    let ours = "---\nname: capture\ndescription: Show an image or a web page from this server — capture a page with shot\n---\n";
    let config = demo().config_dir;

    {
        let mut state = fake.lock();
        state.files.insert(format!("{SKILLS_DIR}/capture/SKILL.md"), ours.as_bytes().to_vec());
        state.files.insert(format!("{config}/skills/capture/SKILL.md"), ours.as_bytes().to_vec());
        state.files.insert(format!("{config}/skills/capture/notes.md"), b"ours too".to_vec());
    }

    let ctx = context(&fake);
    deploy(&ctx, &demo()).unwrap();

    let left: Vec<String> = fake.lock().files.keys().filter(|path| path.contains("/capture/")).cloned().collect();
    assert!(left.is_empty(), "{left:?} must go with the retired skill");

    assert!(configured(&ctx, &demo()), "once retired, the target is configured");

    let theirs = FakeSys::new();
    theirs
        .lock()
        .files
        .insert(format!("{SKILLS_DIR}/capture/SKILL.md"), b"---\nname: capture\ndescription: My own screen recorder\n---\n".to_vec());

    deploy(&context(&theirs), &demo()).unwrap();

    assert!(laid(&theirs, &format!("{SKILLS_DIR}/capture/SKILL.md")), "a client's skill under the same name is theirs");
}
