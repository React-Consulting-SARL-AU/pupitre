use serde_json::Value;

use super::{Answer, Demo};

pub fn answer(_: &Demo, _: &str, _: &Value) -> Option<Answer> {
    None
}
