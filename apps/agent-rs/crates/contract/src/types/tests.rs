use serde_json::json;

use super::*;
use crate::{decode, validate, validate_value};

fn sample_manifest() -> Manifest {
    Manifest {
        id: "db.redis".into(),
        category: "database".into(),
        name: "Redis 7".into(),
        summary: "Cache et files d'attente.".into(),
        requires: vec!["core.system".into()],
        resources: Resources { ram_mb: 128, disk_mb: 64 },
        arch: vec!["amd64".into(), "arm64".into()],
        fields: vec![
            Field {
                key: "password".into(),
                kind: FIELD_SECRET.into(),
                label: "Mot de passe".into(),
                required: true,
                generate: true,
                ..Default::default()
            },
            Field { key: "port".into(), kind: FIELD_NUMBER.into(), label: "Port".into(), default: Some(json!(6379)), ..Default::default() },
            Field {
                key: "engine".into(),
                kind: FIELD_SELECT.into(),
                label: "Moteur".into(),
                required: true,
                options: Some(vec!["mysql".into(), "mariadb".into()]),
                default: Some(json!("mysql")),
                ..Default::default()
            },
            Field {
                key: "version".into(),
                kind: FIELD_VERSION.into(),
                label: "Version".into(),
                options: Some(vec!["7".into(), "8".into()]),
                default: Some(json!("7")),
                ..Default::default()
            },
            Field {
                key: "providers".into(),
                kind: FIELD_LIST.into(),
                label: "Fournisseurs".into(),
                required: true,
                items: ITEMS_SECRET.into(),
                min: 1,
                max: 6,
                ..Default::default()
            },
            Field {
                key: "node_versions".into(),
                kind: FIELD_VERSIONS.into(),
                label: "Node".into(),
                options: Some(vec!["24".into(), "22".into()]),
                default: Some(json!(["24"])),
                ..Default::default()
            },
        ],
        since: "0.2.0".into(),
        ..Default::default()
    }
}

#[test]
fn manifest_validates_against_the_schema() {
    validate_value("Manifest", &sample_manifest()).unwrap();

    let bare = Manifest {
        id: "core.system".into(),
        category: "core".into(),
        name: "Système".into(),
        summary: "Socle.".into(),
        arch: vec!["amd64".into()],
        since: "0.1.0".into(),
        mandatory: true,
        ..Default::default()
    };

    validate_value("Manifest", &bare).unwrap();
}

#[test]
fn field_serialises_only_the_keys_of_its_kind() {
    let encoded = gocompat::json::marshal(&sample_manifest().fields);
    let fields = decode(&encoded).unwrap();

    for field in fields.as_array().unwrap() {
        validate("Field", field).unwrap();
    }

    assert!(fields[3].get("required").is_none());
    assert!(fields[0].get("options").is_none());
    assert!(fields[4].get("default").is_none());
    assert!(fields[5].get("required").is_none());

    let decoded: Vec<Field> = gocompat::json::unmarshal(&encoded).unwrap();

    assert!(decoded[0].generate);
    assert_eq!(decoded[3].default, Some(json!("7")));
    assert_eq!(decoded[2].options, Some(vec!["mysql".to_string(), "mariadb".to_string()]));
    assert_eq!((decoded[4].items.as_str(), decoded[4].min, decoded[4].max), (ITEMS_SECRET, 1, 6));
}

#[test]
fn a_field_serialises_its_keys_in_go_map_order() {
    let field = Field {
        key: "port".into(),
        kind: FIELD_NUMBER.into(),
        label: "Port".into(),
        default: Some(json!(6379)),
        min: 1,
        ..Default::default()
    };

    assert_eq!(
        gocompat::json::marshal_string(&field),
        r#"{"default":6379,"key":"port","kind":"number","label":"Port","min":1,"required":false}"#
    );
}

#[test]
fn report_and_results_validate_against_the_schema() {
    let report = Report {
        started_at: "2026-09-04T12:00:00Z".into(),
        finished_at: "2026-09-04T12:00:01Z".into(),
        agent_version: "0.0.0-test".into(),
        modules: vec![
            ModuleReport {
                id: "core.system".into(),
                status: ModuleStatus::Ok,
                steps: vec![ReportStep { step: "install-packages".into(), status: StepStatus::Ok, ms: 12, ..Default::default() }],
            },
            ModuleReport {
                id: "db.redis".into(),
                status: ModuleStatus::Fail,
                steps: vec![ReportStep {
                    step: "install-package".into(),
                    status: StepStatus::Fail,
                    ms: 3,
                    replay: "sudo pupitred install --only=db.redis".into(),
                    message: "E: Unable to locate package".into(),
                }],
            },
        ],
        failed: vec!["db.redis".into()],
        report_path: "/var/lib/pupitre/report.json".into(),
        ..Default::default()
    };

    validate_value("ReportResult", &report).unwrap();

    let empty = Report {
        started_at: "a".into(),
        finished_at: "b".into(),
        agent_version: "c".into(),
        report_path: "/x".into(),
        ..Default::default()
    };
    validate_value("ReportResult", &empty).unwrap();

    validate_value("InstallResult", &InstallResult { failed: Some(vec![]), warned: Some(vec![]), report_path: "/x".into() }).unwrap();
    validate_value("UninstallResult", &UninstallResult { failed: Some(vec![]) }).unwrap();

    let status = ServiceStatus {
        id: "db.redis".into(),
        name: "Redis 7".into(),
        state: ServiceState::Running,
        version: "7.0.15".into(),
        port: 6379,
        unit: "redis-server".into(),
        credentials: BTreeMap::from([("Mot de passe".to_string(), "REDIS_PASSWORD".to_string())]),
        ..Default::default()
    };
    validate_value("ServiceStatusResult", &status).unwrap();

    let signed = ServiceStatus {
        id: "tool.github".into(),
        name: "GitHub".into(),
        state: ServiceState::Running,
        login: Some(Login { state: LoginState::SignedIn, account: "jordan".into(), ..Default::default() }),
        ..Default::default()
    };
    validate_value("ServiceStatusResult", &signed).unwrap();

    let expired = json!({"id":"tool.github","name":"GitHub","state":"running","configured":false,"runs":false,"login":{"state":"expired"}});
    assert!(validate("ServiceStatusResult", &expired).is_err());
}

#[test]
fn step_event_validates_once_wrapped_by_the_protocol() {
    let event = StepEvent {
        module: "db.redis".into(),
        step: "install-package".into(),
        status: StepStatus::Fail,
        ms: 3,
        replay: "sudo pupitred install --only=db.redis".into(),
        ..Default::default()
    };

    let mut line = gocompat::json::to_value(&event);
    line["id"] = json!(7);
    line["event"] = json!("step");

    validate("StepEvent", &line).unwrap();
}
