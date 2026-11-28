use super::*;

#[test]
fn a_transcript_line_is_checked_against_the_definition_of_its_command() {
    let commands = BTreeMap::from([(1, "ping".to_string()), (2, "fs.stat".to_string()), (3, "nothing.typed".to_string())]);

    let cases = [
        ("a result that matches", r#"{"id":1,"ok":true,"result":{"ts":"2026-09-25T00:00:00Z"}}"#, ""),
        ("a refusal carries no result", r#"{"id":3,"ok":false,"error":{"code":"bad_request","message":"no"}}"#, ""),
        ("a result that breaks its command", r#"{"id":1,"ok":true,"result":{}}"#, "PingResult"),
        ("a file command is checked too", r#"{"id":2,"ok":true,"result":{}}"#, "FsStatResult"),
        ("a command without a definition", r#"{"id":3,"ok":true,"result":{}}"#, "NothingTypedResult"),
        ("an answer nobody asked for", r#"{"id":4,"ok":true,"result":{}}"#, "no request"),
        ("a typed event", r#"{"id":1,"event":"log","line":"up"}"#, ""),
        ("an event that breaks its type", r#"{"id":1,"event":"log"}"#, "LogEvent"),
        ("an event without a definition", r#"{"id":1,"event":"progress","pct":10}"#, "ProgressEvent"),
    ];

    for (name, line, violation) in cases {
        let verdict = contract_violation(line, &commands);

        if violation.is_empty() {
            assert!(verdict.is_ok(), "{name}: unexpected violation: {verdict:?}");
            continue;
        }

        assert!(
            verdict.as_ref().is_err_and(|error| error.contains(violation)),
            "{name}: violation = {verdict:?}, want one naming {violation}"
        );
    }
}

#[test]
fn a_directive_seeds_the_fake_machine() {
    let fake = FakeSys::new();
    let mut state = fake.lock();

    prepare(&mut state, "test", "file", r"/etc/demo.conf a\tb\nc");
    prepare(&mut state, "test", "answer", "git rev-parse :: abc123");
    prepare(&mut state, "test", "process", "42 1 dev 0.5 2048 60 node server.js --port 3000");
    prepare(&mut state, "test", "unit", "demo active");

    assert_eq!(state.files["/etc/demo.conf"], b"a\tb\nc\n");
    assert_eq!(state.answers["git rev-parse"], "abc123\n");
    assert_eq!((state.procs[&42].args.as_str(), state.procs[&42].comm.as_str()), ("node server.js --port 3000", "node"));
    assert_eq!(state.units["demo"], UnitState::Active);
}
