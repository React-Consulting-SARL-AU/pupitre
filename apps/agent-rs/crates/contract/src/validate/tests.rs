use super::*;

fn decoded(text: &str) -> Value {
    decode(text.as_bytes()).unwrap_or_else(|error| panic!("decode {text}: {error}"))
}

fn validate_against(raw: &str, value: &Value) -> Result<(), Error> {
    let compiled: Schema = json::unmarshal(raw.as_bytes()).unwrap_or_else(|error| panic!("schema {raw}: {error}"));

    validate_schema(&compiled, value, "")
}

fn assert_validation(name: &str, result: Result<(), Error>, want: &str) {
    match result {
        Ok(()) if want.is_empty() => {}
        Ok(()) => panic!("{name}: expected an error mentioning {want:?}"),
        Err(error) if want.is_empty() => panic!("{name}: unexpected error: {error}"),
        Err(error) => assert!(error.to_string().contains(want), "{name}: error {:?} does not mention {want:?}", error.to_string()),
    }
}

#[test]
fn validate_against_definitions() {
    let probe = |disk: &str, arch: &str, agent: &str, verdict: &str| {
        format!(
            r#"{{"os":"ubuntu","version":"24.04","arch":"{arch}","ram_mb":4096,"disk_free_gb":{disk},"sudo":true,"ports":[],"docker":false,"panel":null,"agent_version":{agent},"installed_modules":[],"verdict":{verdict}}}"#
        )
    };
    let ready = r#"{"level":"ready","kind":"bare","reasons":[],"fixes":[]}"#;

    let cases: Vec<(&str, &str, String, &str)> = vec![
        ("hello ok", "HelloParams", r#"{"app_version":"0.2.0","protocol":3}"#.into(), ""),
        ("hello missing field", "HelloParams", r#"{"protocol":3}"#.into(), "/app_version"),
        ("hello unknown field", "HelloParams", r#"{"app_version":"0.2.0","protocol":3,"extra":true}"#.into(), "/extra"),
        ("hello wrong type", "HelloParams", r#"{"app_version":"0.2.0","protocol":"1"}"#.into(), "/protocol"),
        ("hello float protocol", "HelloParams", r#"{"app_version":"0.2.0","protocol":1.5}"#.into(), "/protocol"),
        ("hello protocol zero", "HelloParams", r#"{"app_version":"0.2.0","protocol":0}"#.into(), "/protocol"),
        ("hello empty version", "HelloParams", r#"{"app_version":"","protocol":3}"#.into(), "/app_version"),
        ("hello not an object", "HelloParams", "[1]".into(), "object"),
        ("ping ok", "PingParams", "{}".into(), ""),
        ("ping extra", "PingParams", r#"{"x":1}"#.into(), "/x"),
        ("enum ok", "DbDumpParams", r#"{"engine":"postgres"}"#.into(), ""),
        ("enum unknown", "DbDumpParams", r#"{"engine":"sqlite"}"#.into(), "/engine"),
        ("pattern ok", "ServiceSecretParams", r#"{"id":"tool.github","key":"API_KEY"}"#.into(), ""),
        ("pattern rejected", "ServiceSecretParams", r#"{"id":"tool.github","key":"api_key"}"#.into(), "/key"),
        (
            "const rejected",
            "EnrollParams",
            r#"{"platform_url":"https://app.pupitre.studio","secrets_stdin":false}"#.into(),
            "/secrets_stdin",
        ),
        ("anyOf name", "ProjectUpParams", r#"{"name":"flyleaf-api"}"#.into(), ""),
        ("anyOf all", "ProjectUpParams", r#"{"name":"all"}"#.into(), ""),
        ("anyOf none", "ProjectUpParams", r#"{"name":"Flyleaf"}"#.into(), "/name"),
        (
            "items ok",
            "InstallParams",
            r#"{"modules":["core.system"],"config":{"core.system":{"tz":"UTC"}},"secrets_stdin":false}"#.into(),
            "",
        ),
        ("items empty", "InstallParams", r#"{"modules":[],"config":{},"secrets_stdin":false}"#.into(), "/modules"),
        ("items wrong type", "InstallParams", r#"{"modules":[1],"config":{},"secrets_stdin":false}"#.into(), "/modules/0"),
        ("nested additional", "InstallParams", r#"{"modules":["a"],"config":{"a":"x"},"secrets_stdin":false}"#.into(), "/config/a"),
        ("integer max", "ProcessKillParams", r#"{"pid":9007199254740992}"#.into(), "/pid"),
        ("integer as float", "ProcessKillParams", r#"{"pid":12.0}"#.into(), ""),
        ("optional absent", "UpgradeParams", "{}".into(), ""),
        ("oneOf success", "Response", r#"{"id":1,"ok":true,"result":{}}"#.into(), ""),
        ("oneOf failure with ref", "Response", r#"{"id":1,"ok":false,"error":{"code":"busy","message":"x"}}"#.into(), ""),
        ("oneOf ref rejects code", "Response", r#"{"id":1,"ok":false,"error":{"code":"nope","message":"x"}}"#.into(), "/error/code"),
        ("nullable", "ProbeResult", probe("10.5", "amd64", "null", ready), ""),
        ("number rejects string", "ProbeResult", probe("\"10\"", "amd64", "null", ready), "/disk_free_gb"),
        (
            "arch describes an unsupported machine",
            "ProbeResult",
            probe(
                "10.5",
                "i686",
                "null",
                r#"{"level":"blocked","kind":"incompatible","reasons":["i686"],"fixes":["choisis amd64 ou arm64"]}"#,
            ),
            "",
        ),
        (
            "managed carries up_to_date",
            "ProbeResult",
            probe("10.5", "amd64", "\"0.2.0\"", r#"{"level":"ready","kind":"managed","up_to_date":true,"reasons":[],"fixes":[]}"#),
            "",
        ),
    ];

    i18n::isolated(|| {
        for (name, definition, value, want) in cases {
            assert_validation(name, validate(definition, &decoded(&value)), want);
        }
    });
}

#[test]
fn field_definition_knows_boolean_and_list() {
    let cases = [
        (r#"{"key":"tunnel","kind":"boolean","label":"Tunnel","required":false,"default":true}"#, true),
        (r#"{"key":"tunnel","kind":"boolean","label":"Tunnel","required":false,"default":"yes"}"#, false),
        (r#"{"key":"tunnel","kind":"boolean","label":"Tunnel","required":true,"default":true}"#, false),
        (r#"{"key":"providers","kind":"list","label":"Providers","required":true,"items":"secret","min":1,"max":8}"#, true),
        (r#"{"key":"extensions","kind":"list","label":"Extensions","required":false,"items":"text"}"#, true),
        (r#"{"key":"providers","kind":"list","label":"Providers","required":true}"#, false),
        (r#"{"key":"providers","kind":"list","label":"Providers","required":true,"items":"number"}"#, false),
        (r#"{"key":"providers","kind":"list","label":"Providers","required":true,"items":"text","min":-1}"#, false),
    ];

    for (value, valid) in cases {
        assert_eq!(validate("Field", &decoded(value)).is_ok(), valid, "{value}");
    }
}

#[test]
fn field_one_of_messages_are_exact_and_stable() {
    let cases = [
        (r#"{"key":"tunnel","kind":"boolean","label":"Tunnel","required":false,"default":"yes"}"#, "/default: must be a boolean"),
        (r#"{"key":"php","kind":"version","label":"PHP","options":["8.3"]}"#, "/default: required field"),
        (r#"{"key":"providers","kind":"list","label":"Providers","required":true}"#, "/items: required field"),
        (r#"{"key":"token","kind":"secret","label":"Token","required":true,"default":"x"}"#, "/default: unknown field"),
    ];

    i18n::isolated(|| {
        for (value, want) in cases {
            let error = validate("Field", &decoded(value)).expect_err(value);

            assert_eq!(error.to_string(), want);
        }
    });
}

#[test]
fn response_one_of_message_is_exact() {
    let error = i18n::isolated(|| {
        validate("Response", &decoded(r#"{"id":1,"ok":false,"error":{"code":"nope","message":"x"}}"#)).unwrap_err().to_string()
    });

    assert_eq!(
        error,
        "/error/code: must be one of hello_required, protocol_mismatch, bad_request, invalid_config, unknown_command, license_required, project_not_found, module_not_found, no_report, service_not_found, bad_signature, downgrade_refused, migration_required, busy, storage_refused, backup_missing, backup_unsupported, backup_corrupt, privilege_required, access_refused, internal"
    );
}

#[test]
fn validate_rejects_non_object_and_bad_refs() {
    assert!(validate("HelloParams", &decoded("[1]")).is_err());
    assert!(validate("Response", &decoded(r#"{"id":1,"ok":false,"error":{"code":"nope","message":"x"}}"#)).is_err());
    assert!(validate("Nope", &decoded("{}")).is_err());
}

#[test]
fn schema_keywords() {
    let cases = [
        ("type list accepts null", r#"{"type":["string","null"]}"#, "null", ""),
        ("type list rejects number", r#"{"type":["string","null"]}"#, "1", "string"),
        (
            "prefixItems ok",
            r#"{"type":"array","prefixItems":[{"type":"number"},{"type":"number"}],"items":false,"minItems":2,"maxItems":2}"#,
            "[0.1,0.2]",
            "",
        ),
        ("prefixItems too many", r#"{"type":"array","prefixItems":[{"type":"number"}],"items":false,"maxItems":1}"#, "[0.1,0.2]", "1"),
        ("prefixItems wrong type", r#"{"type":"array","prefixItems":[{"type":"number"},{"type":"number"}]}"#, r#"[0.1,"x"]"#, "/1"),
        ("minimum", r#"{"type":"integer","minimum":1}"#, "0", "1"),
        ("exclusiveMinimum", r#"{"type":"integer","exclusiveMinimum":0}"#, "0", "0"),
        ("maximum", r#"{"type":"integer","maximum":65535}"#, "70000", "65535"),
        ("minLength", r#"{"type":"string","minLength":1}"#, r#""""#, "1"),
        ("const string", r#"{"const":"all"}"#, r#""none""#, "all"),
        (
            "propertyNames",
            r#"{"type":"object","propertyNames":{"type":"string","pattern":"^[a-z]+$"},"additionalProperties":{}}"#,
            r#"{"Ab":1}"#,
            "Ab",
        ),
        ("additionalProperties schema", r#"{"type":"object","additionalProperties":{"type":"integer"}}"#, r#"{"a":"x"}"#, "/a"),
        ("boolean", r#"{"type":"boolean"}"#, r#""true""#, "boolean"),
        ("ref", r##"{"$ref":"#/$defs/ErrorCode"}"##, r#""busy""#, ""),
        ("ref rejects", r##"{"$ref":"#/$defs/ErrorCode"}"##, r#""nope""#, "busy"),
        ("empty schema accepts anything", "{}", r#"{"a":[1,2,{"b":null}]}"#, ""),
        ("oneOf exactly one", r#"{"oneOf":[{"type":"string"},{"type":"string","minLength":1}]}"#, r#""x""#, "oneOf"),
        ("anyOf reports the best failure", r#"{"anyOf":[{"type":"string"},{"type":"integer","minimum":5}]}"#, "1", "5"),
    ];

    i18n::isolated(|| {
        for (name, schema, value, want) in cases {
            assert_validation(name, validate_against(schema, &decoded(value)), want);
        }
    });
}

#[test]
fn decode_keeps_integers_exact() {
    let value = decoded(r#"{"id":9007199254740991}"#);

    assert_eq!(value["id"].to_string(), "9007199254740991");
    assert!(value["id"].is_number());
}
