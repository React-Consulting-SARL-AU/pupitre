use contract::{FIELD_NUMBER, FIELD_TEXT, FORMAT_DOMAIN, FORMAT_EMAIL, FORMAT_PORT, Field, Manifest, Resources};
use gocompat::json::Value;
use i18n::t;

use crate::routes::naming_fields;

pub const ID: &str = "exposure.caddy";

pub const DEFAULT_HTTP_PORT: i64 = 80;
pub const DEFAULT_HTTPS_PORT: i64 = 443;

pub(super) fn manifest() -> Manifest {
    let text = |key: &str, format: &str| Field {
        key: key.into(),
        kind: FIELD_TEXT.into(),
        label: t!(&format!("module.exposure.caddy.{key}.label")),
        help: t!(&format!("module.exposure.caddy.{key}.help")),
        hint_text: t!(&format!("module.exposure.caddy.{key}.hint")),
        format: format.into(),
        required: true,
        ..Field::default()
    };

    let port = |key: &str, default: i64| Field {
        key: key.into(),
        kind: FIELD_NUMBER.into(),
        label: t!(&format!("module.exposure.caddy.{key}.label")),
        help: t!(&format!("module.exposure.caddy.{key}.help")),
        format: FORMAT_PORT.into(),
        required: true,
        default: Some(Value::from(default)),
        min: 1,
        max: 65535,
        ..Field::default()
    };

    let [prefix, suffix] = naming_fields();

    Manifest {
        id: ID.into(),
        category: "exposure".into(),
        name: "Caddy".into(),
        summary: t!("module.exposure.caddy.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec!["exposure.cloudflare".into()],
        resources: Resources { ram_mb: 128, disk_mb: 128 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            text("domain", FORMAT_DOMAIN),
            prefix,
            suffix,
            text("email", FORMAT_EMAIL),
            port("http_port", DEFAULT_HTTP_PORT),
            port("https_port", DEFAULT_HTTPS_PORT),
        ],
        runs: true,
        mandatory: false,
        since: "0.3.0".into(),
        ..Manifest::default()
    }
}
