use std::io::{self, BufRead, Read, Write};
use std::sync::Arc;

use gocompat::json::{self, RawValue, Value, is_zero, nullable};
use i18n::t;
use serde::{Deserialize, Deserializer, Serialize};

/// Newest first: a client asking for one of these gets it back, any other gets the newest.
pub const PROTOCOL_VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const JSON_RPC: &str = "2.0";

/// The agent protocol's own ceiling: no request a client sends here comes near it.
const MAX_LINE: usize = 4 << 20;

const CODE_PARSE: i64 = -32700;
const CODE_INVALID_REQUEST: i64 = -32600;
const CODE_METHOD_NOT_FOUND: i64 = -32601;
const CODE_INVALID_PARAMS: i64 = -32602;

/// Go's `error`: a refusal from the agent is a protocol::Error, read back with `downcast_ref`.
pub type Error = Box<dyn std::error::Error + Send + Sync>;

/// A tool reads its arguments as the client wrote them, empty when it sent none.
pub type Run = Arc<dyn Fn(&str) -> Result<ToolResult, Error> + Send + Sync>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Content {
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub text: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub data: String,
    #[serde(rename = "mimeType", default, skip_serializing_if = "is_zero")]
    pub mime_type: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ToolResult {
    #[serde(default, deserialize_with = "nullable")]
    pub content: Vec<Content>,
    #[serde(rename = "isError", default, skip_serializing_if = "is_zero")]
    pub is_error: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Annotations {
    #[serde(rename = "readOnlyHint")]
    pub read_only: bool,
    #[serde(rename = "destructiveHint")]
    pub destructive: bool,
    #[serde(rename = "idempotentHint")]
    pub idempotent: bool,
    #[serde(rename = "openWorldHint")]
    pub open_world: bool,
}

#[derive(Clone, Serialize)]
pub struct Tool {
    pub name: String,
    pub title: String,
    pub description: String,
    #[serde(rename = "inputSchema")]
    pub input_schema: Value,
    pub annotations: Annotations,
    #[serde(skip)]
    pub run: Run,
}

pub struct Server {
    pub name: String,
    pub version: String,
    pub instructions: String,
    pub tools: Vec<Tool>,
}

/// Absent and null stay apart: a request whose id is null is still a request.
#[derive(Default, Deserialize)]
struct Message {
    #[serde(default, deserialize_with = "nullable")]
    jsonrpc: String,
    #[serde(default, deserialize_with = "present")]
    id: Option<Box<RawValue>>,
    #[serde(default, deserialize_with = "nullable")]
    method: String,
    #[serde(default, deserialize_with = "present")]
    params: Option<Box<RawValue>>,
}

fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Box<RawValue>>, D::Error> {
    Box::<RawValue>::deserialize(deserializer).map(Some)
}

#[derive(Serialize)]
struct Reply<'a, T: Serialize> {
    jsonrpc: &'static str,
    id: &'a Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<RpcError>,
}

#[derive(Serialize)]
struct RpcError {
    code: i64,
    message: String,
}

#[derive(Serialize)]
struct Listed<'a> {
    tools: &'a [Tool],
}

#[derive(Serialize)]
struct Empty {}

impl Server {
    /// One message per line, answered in order: a tool call is short, and the client waits on it anyway.
    pub fn serve(&self, mut input: impl BufRead, output: &mut impl Write) -> io::Result<()> {
        let mut line = Vec::new();

        loop {
            line.clear();

            if Read::take(&mut input, MAX_LINE as u64).read_until(b'\n', &mut line)? == 0 {
                return Ok(());
            }

            if line.last() != Some(&b'\n') && line.len() == MAX_LINE {
                return send(output, &failure(&Value::Null, CODE_INVALID_REQUEST, t!("mcp.line.tooLong", MAX_LINE as i64)));
            }

            let content = line.strip_suffix(b"\n").unwrap_or(&line);
            let content = content.strip_suffix(b"\r").unwrap_or(content);
            if content.is_empty() {
                continue;
            }

            if let Some(answer) = self.handle(content) {
                send(output, &answer)?;
            }
        }
    }

    /// The encoded answer, or None for a notification.
    fn handle(&self, line: &[u8]) -> Option<Vec<u8>> {
        let request = match parse(line) {
            Ok(request) => request,
            Err(cause) => return Some(failure(&Value::Null, CODE_PARSE, t!("mcp.parse", cause))),
        };

        let id = raw_value(request.id.as_deref()?);

        if request.jsonrpc != JSON_RPC || request.method.is_empty() {
            return Some(failure(&id, CODE_INVALID_REQUEST, t!("mcp.request.invalid")));
        }

        let params = request.params.as_deref().map(RawValue::get).unwrap_or_default();

        Some(match request.method.as_str() {
            "initialize" => success(&id, self.initialize(params)),
            "ping" => success(&id, Empty {}),
            "tools/list" => success(&id, Listed { tools: &self.tools }),
            "tools/call" => self.call(&id, params),
            method => failure(&id, CODE_METHOD_NOT_FOUND, t!("mcp.method.unknown", method)),
        })
    }

    fn initialize(&self, params: &str) -> Value {
        #[derive(Default, Deserialize)]
        struct Params {
            #[serde(rename = "protocolVersion", default, deserialize_with = "nullable")]
            protocol_version: String,
        }

        let asked = json::unmarshal::<Option<Params>>(params.as_bytes()).ok().flatten().unwrap_or_default().protocol_version;
        let version = PROTOCOL_VERSIONS.into_iter().find(|known| *known == asked).unwrap_or(PROTOCOL_VERSIONS[0]);

        serde_json::json!({
            "protocolVersion": version,
            "capabilities": {"tools": {"listChanged": false}},
            "serverInfo": {"name": self.name, "version": self.version},
            "instructions": self.instructions,
        })
    }

    /// A refusal from the tool is its result, read by the model; only a call that names no tool is a protocol error.
    fn call(&self, id: &Value, params: &str) -> Vec<u8> {
        #[derive(Default, Deserialize)]
        struct Params {
            #[serde(default, deserialize_with = "nullable")]
            name: String,
            #[serde(default, deserialize_with = "present")]
            arguments: Option<Box<RawValue>>,
        }

        let asked = match json::unmarshal::<Option<Params>>(params.as_bytes()) {
            Ok(asked) => asked.unwrap_or_default(),
            Err(cause) => return failure(id, CODE_INVALID_PARAMS, t!("mcp.params.invalid", cause.to_string())),
        };

        let Some(tool) = self.tools.iter().find(|tool| tool.name == asked.name) else {
            return failure(id, CODE_INVALID_PARAMS, t!("mcp.tool.unknown", asked.name));
        };

        let arguments = asked.arguments.as_deref().map(RawValue::get).unwrap_or_default();

        success(id, (tool.run)(arguments).unwrap_or_else(|error| refusal(&*error)))
    }
}

/// What Go's json.Unmarshal into the message keeps: an object, or null for an empty message.
fn parse(line: &[u8]) -> Result<Message, String> {
    let text = gocompat::utf8::lossy(line);

    match json::decode(text.as_bytes()) {
        Ok(Value::Object(_)) => serde_json::from_str::<Message>(&text).map_err(|error| error.to_string()),
        Ok(Value::Null) => Ok(Message::default()),
        Ok(other) => Err(format!("json: cannot unmarshal {} into Go value of type mcp.message", kind(&other))),
        Err(error) => Err(error.to_string()),
    }
}

/// The JSON kind as Go's UnmarshalTypeError names it, for what is neither an object nor null.
fn kind(value: &Value) -> &'static str {
    match value {
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        _ => "array",
    }
}

fn raw_value(raw: &RawValue) -> Value {
    json::decode(raw.get().as_bytes()).unwrap_or(Value::Null)
}

pub fn text(text: impl Into<String>) -> ToolResult {
    ToolResult { content: vec![Content { kind: "text".into(), text: text.into(), ..Content::default() }], is_error: false }
}

pub fn refusal(error: &(dyn std::error::Error + 'static)) -> ToolResult {
    ToolResult { is_error: true, ..text(describe(error)) }
}

pub(crate) fn describe(error: &(dyn std::error::Error + 'static)) -> String {
    match error.downcast_ref::<protocol::Error>() {
        Some(refused) if !refused.fix.is_empty() => format!("{}\n{}", refused.message, refused.fix),
        Some(refused) => refused.message.clone(),
        None => error.to_string(),
    }
}

/// json.NewEncoder's Encode: HTML-escaped, one line.
fn success<T: Serialize>(id: &Value, result: T) -> Vec<u8> {
    line(&Reply { jsonrpc: JSON_RPC, id, result: Some(result), error: None })
}

fn failure(id: &Value, code: i64, message: String) -> Vec<u8> {
    line(&Reply::<Empty> { jsonrpc: JSON_RPC, id, result: None, error: Some(RpcError { code, message }) })
}

fn line<T: Serialize>(reply: &Reply<T>) -> Vec<u8> {
    let mut encoded = json::marshal(reply);
    encoded.push(b'\n');

    encoded
}

fn send(output: &mut impl Write, line: &[u8]) -> io::Result<()> {
    output.write_all(line)?;
    output.flush()
}

#[cfg(test)]
mod tests;
