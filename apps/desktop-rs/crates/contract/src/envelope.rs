use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    pub cmd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

impl Request {
    pub fn new(id: u64, cmd: &str, params: Option<Value>) -> Self {
        let params = params.filter(|value| !matches!(value, Value::Object(map) if map.is_empty()));

        Self {
            id,
            cmd: cmd.to_owned(),
            params,
        }
    }
}

/// Codes the protocol names, plus the ones the client gives itself: `disconnected`, `timeout`, `cancelled`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentError {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remedy: Option<Value>,
}

impl AgentError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            message: message.into(),
            fix: None,
            remedy: None,
        }
    }

    pub fn with_fix(mut self, fix: impl Into<String>) -> Self {
        self.fix = Some(fix.into());
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub id: u64,
    pub event: String,
    pub fields: Map<String, Value>,
}

impl Event {
    pub fn text(&self, field: &str) -> Option<&str> {
        self.fields.get(field).and_then(Value::as_str)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Incoming {
    Event(Event),
    Answer { id: u64, result: Value },
    Refusal { id: u64, error: AgentError },
}

impl Incoming {
    /// A login banner or a motd shares the stream: anything that is not an envelope is no line at all.
    pub fn parse(line: &str) -> Option<Self> {
        let trimmed = line.trim();

        if !trimmed.starts_with('{') {
            return None;
        }

        let Value::Object(mut object) = serde_json::from_str::<Value>(trimmed).ok()? else {
            return None;
        };

        let id = object.get("id")?.as_u64()?;

        if let Some(Value::String(event)) = object.remove("event") {
            object.remove("id");

            return Some(Self::Event(Event {
                id,
                event,
                fields: object,
            }));
        }

        match object.get("ok")?.as_bool()? {
            true => Some(Self::Answer {
                id,
                result: object.remove("result")?,
            }),
            false => {
                let error = serde_json::from_value(object.remove("error")?).ok()?;

                Some(Self::Refusal { id, error })
            }
        }
    }

    pub fn id(&self) -> u64 {
        match self {
            Self::Event(event) => event.id,
            Self::Answer { id, .. } | Self::Refusal { id, .. } => *id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_empty_params_object_is_left_out_of_the_request() {
        let request = Request::new(2, "snapshot", Some(json!({})));

        assert_eq!(
            serde_json::to_string(&request).ok().as_deref(),
            Some(r#"{"id":2,"cmd":"snapshot"}"#)
        );
    }

    #[test]
    fn a_banner_line_is_not_an_envelope() {
        assert_eq!(Incoming::parse("Welcome to Ubuntu 24.04"), None);
        assert_eq!(Incoming::parse("{not json"), None);
        assert_eq!(Incoming::parse(r#"{"no":"id"}"#), None);
    }

    #[test]
    fn an_event_keeps_its_own_fields() {
        let Some(Incoming::Event(event)) =
            Incoming::parse(r#"{"id":4,"event":"log","line":"ready"}"#)
        else {
            panic!("expected an event");
        };

        assert_eq!(event.id, 4);
        assert_eq!(event.event, "log");
        assert_eq!(event.text("line"), Some("ready"));
    }

    #[test]
    fn a_refusal_carries_the_agent_words() {
        let parsed = Incoming::parse(
            r#"{"id":7,"ok":false,"error":{"code":"bad_request","message":"no","fix":"do this"}}"#,
        );

        assert_eq!(
            parsed,
            Some(Incoming::Refusal {
                id: 7,
                error: AgentError::new("bad_request", "no").with_fix("do this"),
            })
        );
    }
}
