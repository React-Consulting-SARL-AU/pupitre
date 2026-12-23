use contract::{CONNECTION_CLOUDFLARE, FIELD_SECRET, FIELD_TEXT, FORMAT_DOMAIN, Field, Manifest, Resources};
use i18n::t;

use crate::routes::naming_fields;

pub const ID: &str = "exposure.cloudflare";

/// Written into cloudflared's YAML verbatim, so nothing but hex digits and a UUID may pass.
const ACCOUNT_TAG_PATTERN: &str = "^[0-9a-fA-F]{32}$";
const TUNNEL_ID_PATTERN: &str = "^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$";

pub(super) fn manifest() -> Manifest {
    let managed = |key: &str, kind: &str, label: &str, pattern: &str| Field {
        key: key.into(),
        kind: kind.into(),
        label: t!(label),
        pattern: pattern.into(),
        required: true,
        managed: true,
        ..Field::default()
    };

    let [prefix, suffix] = naming_fields();

    Manifest {
        id: ID.into(),
        category: "exposure".into(),
        name: "Cloudflare Tunnel".into(),
        summary: t!("module.exposure.cloudflare.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec!["exposure.caddy".into()],
        resources: Resources { ram_mb: 128, disk_mb: 128 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            Field {
                key: "domain".into(),
                kind: FIELD_TEXT.into(),
                label: t!("module.exposure.cloudflare.domain.label"),
                help: t!("module.exposure.cloudflare.domain.help"),
                hint_text: t!("module.exposure.cloudflare.domain.hint"),
                hint_url: "https://dash.cloudflare.com/?to=/:account/:zone/dns".into(),
                format: FORMAT_DOMAIN.into(),
                required: true,
                ..Field::default()
            },
            prefix,
            suffix,
            managed("account_tag", FIELD_TEXT, "module.exposure.cloudflare.account_tag.label", ACCOUNT_TAG_PATTERN),
            managed("tunnel_id", FIELD_TEXT, "module.exposure.cloudflare.tunnel_id.label", TUNNEL_ID_PATTERN),
            managed("tunnel_secret", FIELD_SECRET, "module.exposure.cloudflare.tunnel_secret.label", ""),
        ],
        connection: CONNECTION_CLOUDFLARE.into(),
        runs: true,
        mandatory: false,
        since: "0.1.0".into(),
    }
}
