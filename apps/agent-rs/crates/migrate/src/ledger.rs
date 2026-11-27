use gocompat::json::{is_zero, marshal_indent, nullable};
use serde::{Deserialize, Serialize};
use sys::Sys;

use crate::context::Context;
use crate::errors::{Error, unreadable_ledger};
use crate::json;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ledger {
    #[serde(deserialize_with = "nullable")]
    pub revision: i64,
    #[serde(skip_serializing_if = "is_zero", deserialize_with = "nullable")]
    pub agent_version: String,
    #[serde(deserialize_with = "nullable")]
    pub applied: Vec<Applied>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Applied {
    #[serde(deserialize_with = "nullable")]
    pub id: i64,
    #[serde(deserialize_with = "nullable")]
    pub slug: String,
    #[serde(deserialize_with = "nullable")]
    pub at: String,
    #[serde(skip_serializing_if = "is_zero", deserialize_with = "nullable")]
    pub agent_version: String,
    #[serde(deserialize_with = "nullable")]
    pub ms: i64,
}

/// Missing reads as revision 0 (migrations are idempotent); unreadable is refused, as it may be a newer agent's.
pub(crate) fn read_ledger(machine: &dyn Sys, path: &str) -> Result<Ledger, Error> {
    let raw = match machine.read_file(path) {
        Ok(raw) => raw,
        Err(error) if error.is_not_exist() => return Ok(Ledger::default()),
        Err(error) => return Err(unreadable_ledger(path, &error.to_string())),
    };

    json::unmarshal(&raw).map_err(|cause| unreadable_ledger(path, &cause))
}

pub(crate) fn write_ledger(ctx: &Context, path: &str, ledger: &Ledger) -> Result<(), Error> {
    let mut encoded = marshal_indent(ledger, "", "  ");
    encoded.push(b'\n');

    Ok(ctx.write_path(path, &encoded)?)
}
