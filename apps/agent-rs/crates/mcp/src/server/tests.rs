use std::sync::Arc;

use contract::ErrorCode;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{PROTOCOL_VERSIONS, Server, Tool, ToolResult, refusal, text};
use crate::INSTRUCTIONS;

#[derive(Debug, Deserialize)]
struct Response {
    #[serde(default)]
    id: Value,
    #[serde(default)]
    result: Option<Value>,
    #[serde(default)]
    error: Option<RpcError>,
}

#[derive(Debug, Deserialize)]
struct RpcError {
    code: i64,
}

fn exchange(server: &Server, lines: &[&str]) -> (Vec<Response>, String) {
    let input = format!("{}\n", lines.join("\n"));
    let mut out = Vec::new();

    server.serve(input.as_bytes(), &mut out).unwrap();

    let written = String::from_utf8(out).unwrap();
    let replies = written
        .trim()
        .split('\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_str(line).unwrap_or_else(|error| panic!("{line:?} is not one JSON message: {error}")))
        .collect();

    (replies, written)
}

fn echo() -> Server {
    Server {
        name: "pupitre".into(),
        version: "2.1.0".into(),
        instructions: INSTRUCTIONS.into(),
        tools: vec![
            Tool {
                name: "echo".into(),
                title: String::new(),
                description: String::new(),
                input_schema: json!({"type": "object"}),
                annotations: Default::default(),
                run: Arc::new(|raw| Ok(text(raw))),
            },
            Tool {
                name: "refuse".into(),
                title: String::new(),
                description: String::new(),
                input_schema: json!({"type": "object"}),
                annotations: Default::default(),
                run: Arc::new(|_| {
                    Err(protocol::Error::new(ErrorCode::Busy, "an installation is running").with_fix("Wait for it to end.").into())
                }),
            },
        ],
    }
}

fn result_of(reply: &Response) -> ToolResult {
    serde_json::from_value(reply.result.clone().unwrap()).unwrap()
}

#[test]
fn initialize_answers_in_the_version_the_client_speaks() {
    let (replies, _) = exchange(
        &echo(),
        &[
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"claude-code","version":"2"}}}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}"#,
        ],
    );

    assert_eq!(replies.len(), 2, "a notification is never answered");

    let known = replies[0].result.clone().unwrap();
    assert!(
        known["protocolVersion"] == "2025-06-18"
            && known["capabilities"]["tools"].is_object()
            && known["serverInfo"]["name"] == "pupitre"
            && known["instructions"].as_str().is_some_and(|instructions| !instructions.is_empty()),
        "initialize = {known}"
    );

    let unknown = replies[1].result.clone().unwrap();
    assert_eq!(unknown["protocolVersion"], PROTOCOL_VERSIONS[0], "an unknown version gets the newest: {unknown}");
}

#[test]
fn tools_are_listed_with_their_schema() {
    let (replies, written) = exchange(&echo(), &[r#"{"jsonrpc":"2.0","id":"list","method":"tools/list"}"#]);

    let tools = replies[0].result.clone().unwrap()["tools"].clone();
    assert!(
        replies[0].id == "list"
            && tools.as_array().map(Vec::len) == Some(2)
            && tools[0]["name"] == "echo"
            && !tools[0]["inputSchema"].is_null(),
        "tools/list = {tools}"
    );

    assert!(
        written.starts_with(r#"{"jsonrpc":"2.0","id":"list","result":{"tools":[{"name":"echo","title":"","description":"","inputSchema""#),
        "{written}"
    );
}

#[test]
fn a_call_runs_the_tool_and_a_refusal_is_its_result() {
    let (replies, _) = exchange(
        &echo(),
        &[
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"echo","arguments":{"say":"hi"}}}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"refuse","arguments":{}}}"#,
        ],
    );

    let said = result_of(&replies[0]);
    assert!(!said.is_error && said.content[0].text == r#"{"say":"hi"}"#, "echo = {said:?}");

    let refused = result_of(&replies[1]);
    assert!(
        replies[1].error.is_none() && refused.is_error && refused.content[0].text == "an installation is running\nWait for it to end.",
        "a refusal reaches the model with its fix: {refused:?}"
    );
}

#[test]
fn what_is_not_a_request_is_a_protocol_error() {
    let (replies, _) = exchange(
        &echo(),
        &[
            "{not json",
            r#"{"jsonrpc":"2.0","id":2,"method":"resources/list"}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"nothing"}}"#,
            r#"{"id":4,"method":"ping"}"#,
            r#"{"jsonrpc":"2.0","id":5,"method":"ping"}"#,
        ],
    );

    for (index, want) in [-32700, -32601, -32602, -32600].into_iter().enumerate() {
        assert_eq!(replies[index].error.as_ref().map(|error| error.code), Some(want), "reply {index}: {:?}", replies[index]);
    }

    assert!(replies[0].id.is_null(), "an unreadable message is answered under a null id, got {}", replies[0].id);
    assert!(replies[4].error.is_none() && replies[4].result == Some(json!({})), "ping = {:?}", replies[4]);
}

#[test]
fn refusal_without_fix_keeps_the_message_alone() {
    let plain: super::Error = "plain".into();

    assert_eq!(refusal(&*plain).content[0].text, "plain");
}

#[test]
fn a_null_id_is_still_a_request_and_html_is_escaped() {
    let (_, written) =
        exchange(&echo(), &[r#"{"jsonrpc":"2.0","id":null,"method":"tools/call","params":{"name":"echo","arguments":"<b>"}}"#]);

    assert_eq!(
        written,
        "{\"jsonrpc\":\"2.0\",\"id\":null,\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"\\\"\\u003cb\\u003e\\\"\"}]}}\n"
    );
}

#[test]
fn a_line_past_the_ceiling_ends_the_session_with_its_error() {
    let long = format!("{}\n{}\n", "x".repeat(4 << 20), r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#);
    let mut out = Vec::new();

    echo().serve(long.as_bytes(), &mut out).unwrap();

    let written = String::from_utf8(out).unwrap();
    assert!(written.starts_with(r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32600"#) && written.matches('\n').count() == 1, "{written}");
}
