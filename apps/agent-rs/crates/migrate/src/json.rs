use gocompat::json::{Map, Value, as_any, decode};
use serde::de::DeserializeOwned;

/// json.Unmarshal into a struct: syntax refused in encoding/json's words, null leaving the zero value.
pub(crate) fn unmarshal<T: DeserializeOwned + Default>(raw: &[u8]) -> Result<T, String> {
    match parse(raw)? {
        Value::Null => Ok(T::default()),
        value => serde_json::from_value(value).map_err(|error| error.to_string()),
    }
}

/// json.Unmarshal into map[string]any: every number becomes a float64, every key is sorted on the way out.
pub(crate) fn object(raw: &[u8]) -> Result<Map<String, Value>, String> {
    match as_any(parse(raw)?) {
        Value::Object(document) => Ok(document),
        Value::Null => Ok(Map::new()),
        other => Err(format!("json: cannot unmarshal {} into Go value of type map[string]interface {{}}", kind(&other))),
    }
}

fn parse(raw: &[u8]) -> Result<Value, String> {
    if let Some(syntax) = registry::syntax_error(raw) {
        return Err(syntax);
    }

    decode(raw).map_err(|error| error.to_string())
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Array(_) => "array",
        Value::String(_) => "string",
        Value::Number(_) => "number",
        Value::Bool(_) => "bool",
        Value::Object(_) => "object",
        Value::Null => "null",
    }
}
