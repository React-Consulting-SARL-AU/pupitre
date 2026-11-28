use contract::{FIELD_BOOLEAN, FIELD_SECRET, FIELD_TEXT, FORMAT_HOSTNAME, Field, Manifest, Resources};
use gocompat::json::Value;
use i18n::t;

pub const ID: &str = "exposure.tailscale";

/// The auth key is typed, not managed: it is minted per machine in the tailnet console and opens no API from the laptop.
pub(super) fn manifest() -> Manifest {
    Manifest {
        id: ID.into(),
        category: "exposure".into(),
        name: "Tailscale".into(),
        summary: t!("module.exposure.tailscale.summary"),
        requires: vec!["core.system".into()],
        conflicts: vec![],
        resources: Resources { ram_mb: 64, disk_mb: 128 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            Field {
                key: "auth_key".into(),
                kind: FIELD_SECRET.into(),
                label: t!("module.exposure.tailscale.auth_key.label"),
                help: t!("module.exposure.tailscale.auth_key.help"),
                hint_text: t!("module.exposure.tailscale.auth_key.hint"),
                hint_url: "https://login.tailscale.com/admin/settings/keys".into(),
                required: true,
                ..Field::default()
            },
            Field {
                key: "hostname".into(),
                kind: FIELD_TEXT.into(),
                label: t!("module.exposure.tailscale.hostname.label"),
                help: t!("module.exposure.tailscale.hostname.help"),
                format: FORMAT_HOSTNAME.into(),
                required: false,
                ..Field::default()
            },
            Field {
                key: "ssh".into(),
                kind: FIELD_BOOLEAN.into(),
                label: t!("module.exposure.tailscale.ssh.label"),
                help: t!("module.exposure.tailscale.ssh.help"),
                required: false,
                default: Some(Value::Bool(false)),
                ..Field::default()
            },
        ],
        runs: true,
        mandatory: false,
        since: "0.2.0".into(),
        ..Manifest::default()
    }
}
