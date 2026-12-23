use std::sync::LazyLock;

use serde_json::{Map, Value, json};

/// The agent protocol's own schemas, the source `pupitre_contract` is generated from.
static CONTRACT: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../agent-rs/contract/schema.json"))
        .unwrap_or_default()
});

fn contract_def(name: &str) -> Value {
    CONTRACT["$defs"][name].clone()
}

/// The JSON Schema `contractJsonSchema` emits for `APP_MCP_TOOLS[tool]`.
pub fn tool_schema(tool: &str) -> Option<Value> {
    let fields = match tool {
        "servers" | "forward_list" => vec![],
        "catalog" | "project_list" | "port_list" | "server_reboot" => {
            vec![("server", server(), true)]
        }
        "project_detect" => vec![
            ("server", server(), true),
            ("repo", non_empty(), false),
            ("branch", branch(), false),
            ("dir", non_empty(), false),
        ],
        "module_install" => vec![
            ("server", server(), true),
            ("modules", modules(), true),
            ("config", module_config(), false),
        ],
        "module_uninstall" => vec![("server", server(), true), ("modules", modules(), true)],
        "project_add" => vec![
            ("server", server(), true),
            ("project", contract_def("ProjectAddParams"), true),
        ],
        "project_update" => return Some(on_a_server("ProjectUpdateParams")),
        "db_list" => return Some(on_a_server("DbListParams")),
        "db_export" | "db_drop" => return Some(on_a_server("DbDropParams")),
        "project_remove" => vec![("server", server(), true), ("name", project_name(), true)],
        "forward_open" => vec![
            ("server", server(), true),
            (
                "port",
                port("The port on the server, as project_list or status gives it"),
                true,
            ),
            (
                "local_port",
                port(
                    "The port on this computer. Default: the server's own number when it is free here, another one otherwise",
                ),
                false,
            ),
            (
                "keep",
                json!({
                    "type": "boolean",
                    "description": "Open it again each time the app starts and after the connection drops, until closed",
                }),
                false,
            ),
        ],
        "forward_close" => vec![
            ("server", server(), true),
            ("port", port("The port on the server"), true),
        ],
        _ => return None,
    };

    Some(strict_object(fields))
}

/// The command's own schema with `.extend({ server })`: its fields first, `server` last.
fn on_a_server(params: &str) -> Value {
    let mut schema = contract_def(params);

    schema["properties"]["server"] = server();

    if let Some(required) = schema["required"].as_array_mut() {
        required.push(Value::String("server".to_owned()));
    }

    schema
}

fn strict_object(fields: Vec<(&str, Value, bool)>) -> Value {
    let mut properties = Map::new();
    let mut required = Vec::new();

    for (name, schema, needed) in fields {
        if needed {
            required.push(Value::String(name.to_owned()));
        }

        properties.insert(name.to_owned(), schema);
    }

    let mut object = json!({ "type": "object", "properties": properties });

    if !required.is_empty() {
        object["required"] = Value::Array(required);
    }

    object["additionalProperties"] = Value::Bool(false);

    object
}

fn server() -> Value {
    json!({ "type": "string", "minLength": 1, "description": "The server's id, as `servers` lists it" })
}

fn non_empty() -> Value {
    json!({ "type": "string", "minLength": 1 })
}

fn branch() -> Value {
    json!({ "type": "string", "minLength": 1, "maxLength": 200, "pattern": "^[A-Za-z0-9][A-Za-z0-9._/-]*$" })
}

fn project_name() -> Value {
    json!({ "type": "string", "minLength": 1, "pattern": "^[a-z0-9][a-z0-9._-]*$" })
}

fn modules() -> Value {
    json!({ "type": "array", "items": { "type": "string", "minLength": 1 }, "minItems": 1 })
}

/// `ModuleConfigSchema`: module id → field key → any value.
fn module_config() -> Value {
    json!({
        "type": "object",
        "propertyNames": { "type": "string" },
        "additionalProperties": {
            "type": "object",
            "propertyNames": { "type": "string" },
            "additionalProperties": {},
        },
    })
}

fn port(description: &str) -> Value {
    json!({ "type": "integer", "minimum": 1, "maximum": 65_535, "description": description })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::APP_MCP_TOOLS;

    #[test]
    fn every_tool_has_a_closed_object_schema() {
        for (tool, _) in APP_MCP_TOOLS {
            let schema = tool_schema(tool).unwrap_or_default();

            assert_eq!(schema["type"], "object", "{tool}");
            assert_eq!(schema["additionalProperties"], false, "{tool}");
        }
    }

    #[test]
    fn required_fields_follow_the_contract() {
        assert_eq!(
            tool_schema("servers").map(|s| s.get("required").is_none()),
            Some(true)
        );
        assert_eq!(
            tool_schema("forward_open").map(|s| s["required"].clone()),
            Some(json!(["server", "port"]))
        );
        assert_eq!(
            tool_schema("project_detect").map(|s| s["properties"]["branch"]["maxLength"].clone()),
            Some(json!(200))
        );
        assert_eq!(
            tool_schema("project_update").map(|s| s["required"].clone()),
            Some(json!(["name", "patch", "server"]))
        );
        assert_eq!(
            tool_schema("db_drop").map(|s| s["required"].clone()),
            Some(json!(["engine", "name", "server"]))
        );
        assert_eq!(
            tool_schema("db_list").map(|s| s["properties"]["engine"]["enum"].clone()),
            Some(json!(["mysql", "postgres", "mongodb"]))
        );
    }

    #[test]
    fn project_tools_carry_the_agent_contract() {
        let add = tool_schema("project_add").unwrap_or_default();

        assert_eq!(
            add["properties"]["project"]["required"],
            json!(["name", "dir", "processes"])
        );
        assert!(
            add["properties"]["project"]["properties"]["processes"]
                .get("minItems")
                .is_none(),
            "a project may start nothing"
        );
        assert!(CONTRACT["$defs"].get("ProjectAddParams").is_some());
    }

    #[test]
    fn an_unknown_tool_has_no_schema() {
        assert_eq!(tool_schema("db_query"), None);
    }
}
