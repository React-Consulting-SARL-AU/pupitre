use gocompat::json::{self, Map, Value};
use i18n::t;
use modules::{Context, Outcome, Result};

use super::{HOME, Target, USER};

/// Every tool of the server: they only reach the limited session, which already refuses what needs the owner.
pub const ALLOW_RULE: &str = "mcp__pupitre";

/// The settings are the client's: only our rule is added or taken out, every other key is written back as read.
pub(super) fn allow_tools(ctx: &Context, target: &Target, step: &str, rule: &str) -> Result<()> {
    let Some(settings) = settings_of(target) else {
        return Ok(());
    };

    ctx.step(step, || {
        let mut document = read_settings(ctx, settings)?;

        let mut allowed = allow_list(&document);
        if allowed.iter().any(|held| held.as_str() == Some(rule)) {
            return Ok(Outcome::Skipped);
        }

        allowed.push(Value::from(rule));
        write_allow_list(ctx, settings, &mut document, allowed)?;

        Ok(Outcome::Done)
    })
}

pub(super) fn disallow_tools(ctx: &Context, target: &Target, step: &str, rule: &str) -> Result<()> {
    let Some(settings) = settings_of(target) else {
        return Ok(());
    };

    ctx.step(step, || {
        let mut document = read_settings(ctx, settings)?;

        let allowed = allow_list(&document);
        if !allowed.iter().any(|held| held.as_str() == Some(rule)) {
            return Ok(Outcome::Skipped);
        }

        let kept = allowed.into_iter().filter(|held| held.as_str() != Some(rule)).collect();
        write_allow_list(ctx, settings, &mut document, kept)?;

        Ok(Outcome::Done)
    })
}

pub(super) fn tools_allowed(ctx: &Context, target: &Target, rule: &str) -> bool {
    let Some(settings) = settings_of(target) else {
        return true;
    };

    read_settings(ctx, settings).is_ok_and(|document| allow_list(&document).iter().any(|held| held.as_str() == Some(rule)))
}

fn settings_of(target: &Target) -> Option<&'static str> {
    target.mcp.as_ref().map(|client| client.settings).filter(|settings| !settings.is_empty())
}

/// A file that does not parse is refused rather than replaced: it holds the client's own permissions.
fn read_settings(ctx: &Context, settings: &str) -> Result<Map<String, Value>> {
    let raw = match ctx.sys().read_file_in(HOME, settings) {
        Ok(raw) => raw,
        Err(error) if error.is_not_exist() => return Ok(Map::new()),
        Err(error) => return Err(error.into()),
    };

    let unreadable = |cause: String| t!("module.ai.settings.unreadable", format!("~/{settings}"), cause);

    match json::decode(&raw).map(json::as_any) {
        Ok(Value::Object(document)) => Ok(document),
        Ok(Value::Null) => Ok(Map::new()),
        Ok(other) => {
            Err(unreadable(format!("json: cannot unmarshal {} into Go value of type map[string]interface {{}}", kind(&other))).into())
        }
        Err(error) => Err(unreadable(error.to_string()).into()),
    }
}

/// The JSON kind as Go's UnmarshalTypeError names it.
fn kind(value: &Value) -> &'static str {
    match value {
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) | Value::Null => "object",
    }
}

fn allow_list(document: &Map<String, Value>) -> Vec<Value> {
    match document.get("permissions").and_then(|permissions| permissions.get("allow")) {
        Some(Value::Array(rules)) => rules.clone(),
        _ => Vec::new(),
    }
}

fn write_allow_list(ctx: &Context, settings: &str, document: &mut Map<String, Value>, allowed: Vec<Value>) -> Result<()> {
    let mut permissions = match document.remove("permissions") {
        Some(Value::Object(permissions)) => permissions,
        _ => Map::new(),
    };

    permissions.insert("allow".into(), Value::Array(allowed));
    document.insert("permissions".into(), Value::Object(permissions));

    let mut raw = json::marshal_indent(document, "", "  ");
    raw.push(b'\n');

    ctx.sys().write_file_in(HOME, settings, USER, &raw)?;

    Ok(())
}
