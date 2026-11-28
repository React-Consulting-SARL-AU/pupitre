use std::io::{self, BufRead, BufReader, Read, Write};

use serde_json::{Map, Value, json};

/// Newest first, as `pupitred mcp` declares them: a client asking for one gets it back, any other the newest.
pub const PROTOCOL_VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// The agent protocol's own ceiling, as on the server.
pub const MAX_LINE: u64 = 4 * 1024 * 1024;

const JSON_RPC: &str = "2.0";
const CODE_PARSE: i64 = -32_700;
const CODE_INVALID_REQUEST: i64 = -32_600;
const CODE_METHOD_NOT_FOUND: i64 = -32_601;
const CODE_INVALID_PARAMS: i64 = -32_602;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hints {
    pub read_only: bool,
    pub destructive: bool,
    pub idempotent: bool,
    pub open_world: bool,
}

pub struct ToolInfo {
    pub name: String,
    pub title: String,
    pub description: String,
    pub input_schema: Value,
    pub hints: Hints,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ToolResult {
    pub text: String,
    pub is_error: bool,
}

impl ToolResult {
    pub fn text(value: impl Into<String>) -> Self {
        Self {
            text: value.into(),
            is_error: false,
        }
    }

    pub fn refusal(value: impl Into<String>) -> Self {
        Self {
            text: value.into(),
            is_error: true,
        }
    }

    fn to_json(&self) -> Value {
        let mut result = json!({ "content": [{ "type": "text", "text": self.text }] });

        if self.is_error {
            result["isError"] = Value::Bool(true);
        }

        result
    }
}

pub trait McpServer {
    fn name(&self) -> &str;

    fn version(&self) -> &str;

    fn instructions(&self) -> &str;

    fn tools(&self) -> Vec<ToolInfo>;

    /// A tool's refusal is its result, read by the model; only a call naming no tool is a protocol error.
    fn call(&self, tool: &str, arguments: &Value) -> ToolResult;
}

fn success(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": JSON_RPC, "id": id, "result": result })
}

fn failure(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": JSON_RPC, "id": id, "error": { "code": code, "message": message } })
}

fn listed(tool: ToolInfo) -> Value {
    json!({
        "name": tool.name,
        "title": tool.title,
        "description": tool.description,
        "inputSchema": tool.input_schema,
        "annotations": {
            "readOnlyHint": tool.hints.read_only,
            "destructiveHint": tool.hints.destructive,
            "idempotentHint": tool.hints.idempotent,
            "openWorldHint": tool.hints.open_world,
        },
    })
}

fn initialize(server: &dyn McpServer, params: Option<&Value>) -> Value {
    let asked = params
        .and_then(|params| params.get("protocolVersion"))
        .and_then(Value::as_str);
    let version = PROTOCOL_VERSIONS
        .into_iter()
        .find(|known| Some(*known) == asked)
        .unwrap_or(PROTOCOL_VERSIONS[0]);

    json!({
        "capabilities": { "tools": { "listChanged": false } },
        "instructions": server.instructions(),
        "protocolVersion": version,
        "serverInfo": { "name": server.name(), "version": server.version() },
    })
}

fn call(server: &dyn McpServer, id: &Value, params: Option<&Value>) -> Value {
    let Some(name) = params
        .and_then(|params| params.get("name"))
        .and_then(Value::as_str)
    else {
        return failure(id, CODE_INVALID_PARAMS, "tools/call needs a tool name");
    };

    if !server.tools().iter().any(|tool| tool.name == name) {
        return failure(id, CODE_INVALID_PARAMS, &format!("unknown tool: {name}"));
    }

    let empty = Value::Object(Map::new());
    let arguments = params
        .and_then(|params| params.get("arguments"))
        .unwrap_or(&empty);

    success(id, server.call(name, arguments).to_json())
}

/// `None` for a notification, which is read and never answered.
pub fn answer(server: &dyn McpServer, line: &str) -> Option<Value> {
    let request: Value = match serde_json::from_str(line) {
        Ok(request) => request,
        Err(error) => return Some(failure(&Value::Null, CODE_PARSE, &error.to_string())),
    };

    let Value::Object(request) = request else {
        return Some(failure(
            &Value::Null,
            CODE_INVALID_REQUEST,
            "not a JSON-RPC request",
        ));
    };

    let notification = !request.contains_key("id");
    let id = match request.get("id") {
        Some(id @ (Value::String(_) | Value::Number(_))) => id.clone(),
        _ => Value::Null,
    };
    let method = request.get("method").and_then(Value::as_str);

    let (Some(method), Some(JSON_RPC)) = (method, request.get("jsonrpc").and_then(Value::as_str))
    else {
        return (!notification)
            .then(|| failure(&id, CODE_INVALID_REQUEST, "not a JSON-RPC request"));
    };

    if notification {
        return None;
    }

    let params = request.get("params");

    Some(match method {
        "initialize" => success(&id, initialize(server, params)),
        "ping" => success(&id, json!({})),
        "tools/list" => success(
            &id,
            json!({ "tools": server.tools().into_iter().map(listed).collect::<Vec<_>>() }),
        ),
        "tools/call" => call(server, &id, params),
        other => failure(
            &id,
            CODE_METHOD_NOT_FOUND,
            &format!("unknown method: {other}"),
        ),
    })
}

/// One message per line, answered in the order it came; a line past `MAX_LINE` ends the session.
pub fn serve_lines(
    server: &dyn McpServer,
    input: impl Read,
    mut output: impl Write,
) -> io::Result<()> {
    let mut reader = BufReader::new(input);
    let mut line = String::new();

    loop {
        line.clear();

        let read = (&mut reader).take(MAX_LINE + 1).read_line(&mut line)?;

        if read == 0 {
            return Ok(());
        }

        if read as u64 > MAX_LINE {
            return Err(io::Error::other("line past the protocol's ceiling"));
        }

        if line.trim().is_empty() {
            continue;
        }

        if let Some(reply) = answer(server, line.trim_end()) {
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Echo;

    impl McpServer for Echo {
        fn name(&self) -> &str {
            "pupitre"
        }

        fn version(&self) -> &str {
            "3.0.0"
        }

        fn instructions(&self) -> &str {
            "Call servers first."
        }

        fn tools(&self) -> Vec<ToolInfo> {
            vec![ToolInfo {
                name: "servers".into(),
                title: "Servers".into(),
                description: "Lists the servers.".into(),
                input_schema: json!({ "type": "object" }),
                hints: Hints {
                    read_only: true,
                    destructive: false,
                    idempotent: true,
                    open_world: false,
                },
            }]
        }

        fn call(&self, _: &str, arguments: &Value) -> ToolResult {
            if arguments.get("fail").is_some() {
                ToolResult::refusal("refused")
            } else {
                ToolResult::text("srv_1")
            }
        }
    }

    fn reply(line: &str) -> Option<Value> {
        answer(&Echo, line)
    }

    #[test]
    fn initialize_echoes_a_known_version_or_offers_the_newest() {
        let known = reply(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
        );
        let unknown = reply(
            r#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"1999"}}"#,
        );

        assert_eq!(
            known.map(|r| r["result"]["protocolVersion"].clone()),
            Some(json!("2025-03-26"))
        );
        assert_eq!(
            unknown.map(|r| r["result"]["protocolVersion"].clone()),
            Some(json!("2025-11-25"))
        );
    }

    #[test]
    fn tools_are_listed_with_their_hints() {
        let listed =
            reply(r#"{"jsonrpc":"2.0","id":"a","method":"tools/list"}"#).unwrap_or_default();

        assert_eq!(listed["id"], "a");
        assert_eq!(
            listed["result"]["tools"][0]["annotations"]["readOnlyHint"],
            true
        );
        assert_eq!(
            listed["result"]["tools"][0]["inputSchema"]["type"],
            "object"
        );
    }

    #[test]
    fn a_refusal_is_a_result_and_an_unknown_tool_an_error() {
        let refused = reply(r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"servers","arguments":{"fail":1}}}"#)
            .unwrap_or_default();
        let unknown =
            reply(r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"nope"}}"#)
                .unwrap_or_default();
        let nameless = reply(r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{}}"#)
            .unwrap_or_default();

        assert_eq!(refused["result"]["isError"], true);
        assert_eq!(refused["result"]["content"][0]["text"], "refused");
        assert_eq!(unknown["error"]["code"], CODE_INVALID_PARAMS);
        assert_eq!(nameless["error"]["message"], "tools/call needs a tool name");
    }

    #[test]
    fn notifications_and_garbage_are_handled_like_the_app() {
        assert_eq!(
            reply(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#),
            None
        );
        assert_eq!(reply(r#"{"method":"x"}"#), None);
        assert_eq!(
            reply("{").map(|r| r["error"]["code"].clone()),
            Some(json!(CODE_PARSE))
        );
        assert_eq!(
            reply("[1]").map(|r| r["error"]["code"].clone()),
            Some(json!(CODE_INVALID_REQUEST))
        );
        assert_eq!(
            reply(r#"{"jsonrpc":"2.0","id":3,"method":"resources/list"}"#)
                .map(|r| r["error"]["code"].clone()),
            Some(json!(CODE_METHOD_NOT_FOUND))
        );
    }

    #[test]
    fn a_session_answers_each_line_in_order() {
        let input = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n\n{\"jsonrpc\":\"2.0\",\"method\":\"n\"}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n";
        let mut output = Vec::new();

        serve_lines(&Echo, input.as_bytes(), &mut output).expect("serve");

        let lines: Vec<Value> = String::from_utf8_lossy(&output)
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();

        assert_eq!(
            lines
                .iter()
                .map(|line| line["id"].clone())
                .collect::<Vec<_>>(),
            [json!(1), json!(2)]
        );
    }
}
