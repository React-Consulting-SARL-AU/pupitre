use gocompat::json::Value;
use modules::Context;

/// The value the last install kept, trimmed as Go's strings.TrimSpace(fmt.Sprint(held)) reads it; None when nothing was kept.
pub(crate) fn held(ctx: &Context, key: &str) -> Option<String> {
    let value = ctx.held(key);

    let printed = match &value {
        Value::Null => return None,
        Value::String(text) => text.clone(),
        Value::Number(number) => {
            number.as_f64().map(|float| gocompat::json::format_float(float, false)).unwrap_or_else(|| number.to_string())
        }
        other => other.to_string(),
    };

    Some(printed.trim().to_string())
}
