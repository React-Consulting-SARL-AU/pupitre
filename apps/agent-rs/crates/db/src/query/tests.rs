use std::time::Duration;

use contract::{DB_QUERY, FIELD_BOOLEAN};
use gocompat::json::Value;
use sys::fake::{FakeSys, SysContext};

use super::{ACCESS_KEY, Client, access_field, run, timeout};

#[test]
fn the_client_runs_as_dev_with_the_statement_on_stdin() {
    let fake = FakeSys::new();
    fake.lock().answer("psql", " count \n-------\n     3\n(1 row)\n");

    let result = run(
        &SysContext::new(&fake),
        Client {
            argv: vec!["psql".to_string(), "--dbname=shop".to_string()],
            stdin: "SELECT count(*) FROM orders".to_string(),
            env: vec!["PGPASSWORD=hunter2".to_string()],
        },
    );

    assert!(!result.failed && !result.truncated && result.output.contains("(1 row)"), "result: {result:?}");

    let state = fake.lock();
    let call = state.calls.last().expect("psql ran");
    assert_eq!((call.user.as_str(), call.dir.as_str()), ("dev", "/home/dev"));
    assert_eq!(call.stdin, b"SELECT count(*) FROM orders");
    assert!(
        call.env.iter().any(|entry| entry == "PGPASSWORD=hunter2") && call.env.iter().any(|entry| entry == "HOME=/home/dev"),
        "env: {:?}",
        call.env
    );

    let limit = call.timeout.expect("the client is bounded");
    assert!(
        limit > timeout() && limit < Duration::from_secs(60),
        "the client outlives the engine's timeout and stays under an MCP client's minute: {limit:?}"
    );
}

#[test]
fn a_refused_statement_comes_back_with_the_engine_sentence() {
    let fake = FakeSys::new();
    fake.lock().fail_program("psql", r#"ERROR:  relation "ordres" does not exist"#);

    let result = run(
        &SysContext::new(&fake),
        Client { argv: vec!["psql".to_string()], stdin: "SELECT * FROM ordres".to_string(), ..Client::default() },
    );

    assert!(result.failed && result.output.contains(r#"relation "ordres" does not exist"#), "result: {result:?}");
}

#[test]
fn an_output_past_the_cap_is_cut_and_said_so() {
    let cap = DB_QUERY.output_max_bytes as usize;
    let fake = FakeSys::new();
    fake.lock().answer("mongosh", &"é".repeat(cap));

    let result = run(&SysContext::new(&fake), Client { argv: vec!["mongosh".to_string()], ..Client::default() });

    assert!(result.truncated && result.output.len() <= cap, "truncated {}, {} bytes", result.truncated, result.output.len());
    assert!(result.output.starts_with('é') && !result.output.contains('\u{FFFD}'), "the cut must not split a character");
}

#[test]
fn access_is_on_until_the_owner_turns_it_off() {
    let field = access_field();

    assert_eq!((field.key.as_str(), field.kind.as_str(), field.default), (ACCESS_KEY, FIELD_BOOLEAN, Some(Value::from(true))));
}
