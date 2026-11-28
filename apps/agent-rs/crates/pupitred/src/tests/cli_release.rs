use super::{Setup, decode_response, error_code};

#[test]
fn install_refuses_on_a_server_without_a_token() {
    let setup = Setup::new();
    setup.unenrol();

    let ran = setup.run(&["install", "--only=tool.demo"]);
    assert!(ran.code == 1 && ran.stderr.contains("license_required"), "code = {}, stderr:\n{}", ran.code, ran.stderr);

    let state = setup.fake.lock();

    // The ledger stamp of a machine never configured is the one write every start makes, serve included.
    for mutation in &state.mutations {
        assert!(
            mutation.contains("migrations.json") || mutation == "mkdir /etc/pupitre",
            "the machine was touched without license: {:?}",
            state.mutations
        );
    }

    assert!(state.calls.is_empty(), "the machine was touched without license: {:?}", state.commands());
}

#[test]
fn a_copied_binary_answers_hello_ping_and_diag_alone() {
    let setup = Setup::new();
    setup.unenrol();

    let commands = ["ping", "diag", "snapshot", "status", "agent.upgrade", "probe", "catalog", "keys.list", "keys.sync", "project.list"];

    let mut requests = vec![r#"{"id":1,"cmd":"hello","params":{"app_version":"0.2.0","protocol":3}}"#.to_string()];
    requests.extend(commands.iter().enumerate().map(|(i, cmd)| format!(r#"{{"id":{},"cmd":"{cmd}","params":{{}}}}"#, i + 2)));

    let lines = setup.serve_on(&requests.iter().map(String::as_str).collect::<Vec<_>>());

    let hello = decode_response(&lines[0]);
    assert!(hello["ok"] == true && hello["result"]["license"] == "restricted", "hello = {}", lines[0]);

    for (i, cmd) in commands.iter().enumerate() {
        let line = &lines[i + 1];
        let answered = decode_response(line)["ok"] == true;

        if ["ping", "diag"].contains(cmd) {
            assert!(answered, "{cmd} should answer: {line}");
        } else {
            assert!(!answered, "{cmd} answered without a token");
            assert_eq!(error_code(line), "license_required", "{cmd} refused otherwise");
        }
    }
}
