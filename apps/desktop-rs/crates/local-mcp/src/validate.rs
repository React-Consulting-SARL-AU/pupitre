use regex::Regex;
use serde_json::Value;

/// Checks `value` against the subset of JSON Schema the tool schemas use; the first problem found, with its path.
pub fn validate(schema: &Value, value: &Value) -> Result<(), String> {
    check(schema, value, "")
}

fn at(path: &str, problem: impl std::fmt::Display) -> String {
    if path.is_empty() {
        problem.to_string()
    } else {
        format!("{path}: {problem}")
    }
}

fn child(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

fn type_holds(expected: &str, value: &Value) -> bool {
    match expected {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
        "number" => value.is_number(),
        "null" => value.is_null(),
        _ => true,
    }
}

fn check(schema: &Value, value: &Value, path: &str) -> Result<(), String> {
    let Value::Object(schema) = schema else {
        return Ok(());
    };

    if let Some(options) = schema.get("anyOf").and_then(Value::as_array) {
        let problems: Vec<String> = options
            .iter()
            .filter_map(|option| check(option, value, path).err())
            .collect();

        if problems.len() == options.len() {
            return Err(problems
                .into_iter()
                .next()
                .unwrap_or_else(|| at(path, "matches no allowed form")));
        }
    }

    if let Some(expected) = schema.get("type").and_then(Value::as_str)
        && !type_holds(expected, value)
    {
        return Err(at(path, format!("expected {expected}")));
    }

    if let Some(constant) = schema.get("const")
        && constant != value
    {
        return Err(at(path, format!("must be {constant}")));
    }

    if let Some(allowed) = schema.get("enum").and_then(Value::as_array)
        && !allowed.contains(value)
    {
        return Err(at(
            path,
            format!("must be one of {}", Value::Array(allowed.clone())),
        ));
    }

    match value {
        Value::String(text) => string_rules(schema, text, path),
        Value::Number(number) => number_rules(schema, number, path),
        Value::Array(items) => array_rules(schema, items, path),
        Value::Object(object) => object_rules(schema, object, path),
        _ => Ok(()),
    }
}

fn string_rules(
    schema: &serde_json::Map<String, Value>,
    text: &str,
    path: &str,
) -> Result<(), String> {
    let length = text.chars().count() as u64;

    if let Some(min) = schema.get("minLength").and_then(Value::as_u64)
        && length < min
    {
        return Err(at(path, format!("must be at least {min} characters")));
    }

    if let Some(max) = schema.get("maxLength").and_then(Value::as_u64)
        && length > max
    {
        return Err(at(path, format!("must be at most {max} characters")));
    }

    if let Some(pattern) = schema.get("pattern").and_then(Value::as_str) {
        let matches = Regex::new(pattern)
            .map(|regex| regex.is_match(text))
            .unwrap_or(false);

        if !matches {
            return Err(at(path, format!("must match {pattern}")));
        }
    }

    Ok(())
}

fn number_rules(
    schema: &serde_json::Map<String, Value>,
    number: &serde_json::Number,
    path: &str,
) -> Result<(), String> {
    let value = number.as_f64().unwrap_or(f64::NAN);

    if let Some(min) = schema.get("minimum").and_then(Value::as_f64)
        && value < min
    {
        return Err(at(path, format!("must be at least {min}")));
    }

    if let Some(max) = schema.get("maximum").and_then(Value::as_f64)
        && value > max
    {
        return Err(at(path, format!("must be at most {max}")));
    }

    Ok(())
}

fn array_rules(
    schema: &serde_json::Map<String, Value>,
    items: &[Value],
    path: &str,
) -> Result<(), String> {
    if let Some(min) = schema.get("minItems").and_then(Value::as_u64)
        && (items.len() as u64) < min
    {
        return Err(at(path, format!("must hold at least {min} items")));
    }

    if let Some(item_schema) = schema.get("items") {
        for (index, item) in items.iter().enumerate() {
            check(item_schema, item, &format!("{path}[{index}]"))?;
        }
    }

    Ok(())
}

fn object_rules(
    schema: &serde_json::Map<String, Value>,
    object: &serde_json::Map<String, Value>,
    path: &str,
) -> Result<(), String> {
    let properties = schema.get("properties").and_then(Value::as_object);

    for required in schema
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(name) = required.as_str()
            && !object.contains_key(name)
        {
            return Err(at(&child(path, name), "is required"));
        }
    }

    for (key, value) in object {
        if let Some(names) = schema.get("propertyNames") {
            check(names, &Value::String(key.clone()), &child(path, key))?;
        }

        match properties.and_then(|properties| properties.get(key)) {
            Some(property) => check(property, value, &child(path, key))?,
            None => match schema.get("additionalProperties") {
                Some(Value::Bool(false)) => return Err(at(&child(path, key), "is not expected")),
                Some(extra) => check(extra, value, &child(path, key))?,
                None => {}
            },
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::schemas::tool_schema;

    fn tool(name: &str, value: Value) -> Result<(), String> {
        validate(&tool_schema(name).unwrap_or_default(), &value)
    }

    fn process() -> Value {
        json!({ "id": "web", "pkgmgr": "bun", "host": "127.0.0.1", "port": 3000, "cmd": "bun dev", "routes": [] })
    }

    #[test]
    fn a_well_formed_project_passes() {
        assert_eq!(
            tool(
                "project_add",
                json!({ "server": "srv_1", "project": { "name": "shop", "dir": "shop", "processes": [process()] } })
            ),
            Ok(())
        );
    }

    #[test]
    fn each_rule_names_where_it_failed() {
        assert_eq!(
            tool("catalog", json!({})),
            Err("server: is required".into())
        );
        assert_eq!(
            tool("catalog", json!({ "server": "" })),
            Err("server: must be at least 1 characters".into())
        );
        assert_eq!(
            tool("catalog", json!({ "server": "a", "x": 1 })),
            Err("x: is not expected".into())
        );
        assert_eq!(
            tool("forward_open", json!({ "server": "a", "port": 70000 })),
            Err("port: must be at most 65535".into())
        );
        assert_eq!(
            tool("forward_open", json!({ "server": "a", "port": 1.5 })),
            Err("port: expected integer".into())
        );
        assert_eq!(
            tool("project_remove", json!({ "server": "a", "name": "Shop" })),
            Err("name: must match ^[a-z0-9][a-z0-9._-]*$".into())
        );
        assert_eq!(
            tool("module_uninstall", json!({ "server": "a", "modules": [] })),
            Err("modules: must hold at least 1 items".into())
        );
    }

    #[test]
    fn nested_contract_rules_hold() {
        let mut bad = process();
        bad["pkgmgr"] = json!("cargo");
        let mut far = process();
        far["host"] = json!("example.com");

        let refused = |process: Value| {
            tool(
                "project_add",
                json!({ "server": "a", "project": { "name": "shop", "dir": "shop", "processes": [process] } }),
            )
        };

        assert!(
            refused(bad).is_err_and(|problem| problem.starts_with("project.processes[0].pkgmgr"))
        );
        assert!(
            refused(far).is_err_and(|problem| problem.starts_with("project.processes[0].host"))
        );
        assert_eq!(
            refused(json!({ "id": "web" })).map_err(|p| p.contains("is required")),
            Err(true)
        );
    }

    #[test]
    fn module_config_is_a_map_of_maps() {
        assert_eq!(
            tool(
                "module_install",
                json!({ "server": "a", "modules": ["db.postgres"], "config": { "db.postgres": { "version": 17 } } })
            ),
            Ok(())
        );
        assert!(
            tool(
                "module_install",
                json!({ "server": "a", "modules": ["x"], "config": { "x": 1 } })
            )
            .is_err()
        );
    }
}
