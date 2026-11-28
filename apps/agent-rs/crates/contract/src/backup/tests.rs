use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde_json::json;

use super::*;
use crate::validate_value;

const SAMPLE_SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const SAMPLE_RECIPIENT: &str = "A10gydBSR5g4m/L8q8Msuz7sSJNSPyytp4QgelrXxEw=";
const SAMPLE_SALT: &str = "lneDgZnxLTb17pcdSfaKvA==";

fn part(kind: &str, key: &str) -> BackupPart {
    BackupPart { kind: kind.into(), key: key.into(), bytes: 1, sha256: SAMPLE_SHA.into(), ..BackupPart::default() }
}

fn sample_parts() -> Vec<BackupPart> {
    vec![
        BackupPart { bytes: 120, fingerprint: SAMPLE_SHA.into(), ..part(BACKUP_PART_SETUP, "setup.pupitre") },
        BackupPart { bytes: 10, paths: vec![".ssh".into(), ".claude".into()], ..part(BACKUP_PART_HOME, "home.pupitre") },
        BackupPart {
            engine: "postgres".into(),
            name: BACKUP_WHOLE_SERVER.into(),
            format: BACKUP_DUMP_PG_ROLES.into(),
            ..part(BACKUP_PART_DATABASE, "db-postgres-roles.pupitre")
        },
        BackupPart {
            name: "intranet".into(),
            mode: BACKUP_PROJECTS_FULL.into(),
            git: Some(BackupGitState { repo: "git@github.com:o/r.git".into(), branch: "main".into(), dirty: 2, ahead: 1 }),
            ..part(BACKUP_PART_PROJECT, "project-intranet.pupitre")
        },
        BackupPart { path: "notes".into(), ..part(BACKUP_PART_PATH, "path-notes.pupitre") },
    ]
}

fn sample_manifest() -> BackupManifest {
    BackupManifest {
        format: 1,
        id: "20260919T031500Z-7f3a2c".into(),
        created_at: "2026-09-19T03:15:00Z".into(),
        trigger: BACKUP_TRIGGER_SCHEDULE.into(),
        server: BackupServer {
            id: "srv_1".into(),
            hostname: "vps".into(),
            arch: "arm64".into(),
            agent_version: "0.7.0".into(),
            config_revision: 6,
        },
        recipient: SAMPLE_RECIPIENT.into(),
        kdf: BackupKdf { alg: "pbkdf2-sha256".into(), iterations: 600_000, salt: SAMPLE_SALT.into() },
        modules: vec!["core.system".into()],
        parts: sample_parts(),
        excluded: Some(BackupExcluded {
            projects: vec!["sketch".into()],
            databases: vec![database_item("postgres", "shop"), "redis:*".into()],
        }),
        ..BackupManifest::default()
    }
}

#[test]
fn the_backup_constants_come_from_the_schema() {
    assert_eq!(BACKUP.format, 1);
    assert_eq!(BACKUP.container.header_bytes, 52);
    assert_eq!(BACKUP.kdf.iterations, 600_000);

    for pattern in [
        &BACKUP.database_item,
        &BACKUP.project_item,
        &BACKUP.endpoint_pattern,
        &BACKUP.bucket_pattern,
        &BACKUP.region_pattern,
        &BACKUP.name_pattern,
    ] {
        assert!(!pattern.is_empty(), "a pattern is missing: {:?}", *BACKUP);
    }

    assert!(!BACKUP.excluded_dirs.is_empty() && !BACKUP.home_paths.is_empty());
    assert_eq!(BACKUP.home_excluded[0], ".ssh/authorized_keys");
}

#[test]
fn the_backup_shapes_validate_against_the_schema() {
    let manifest = sample_manifest();
    let location = BackupLocation {
        endpoint: "https://acc.r2.cloudflarestorage.com".into(),
        region: "auto".into(),
        bucket: "backups".into(),
        key: "pupitre/srv_1/20260919T031500Z-7f3a2c".into(),
        path_style: true,
        sha256: SAMPLE_SHA.into(),
    };

    let declaration = BackupDeclaration {
        id: manifest.id.clone(),
        created_at: manifest.created_at.clone(),
        trigger: manifest.trigger.clone(),
        bytes: 133,
        counts: counts_of(&manifest.parts),
        config_revision: 6,
        agent_version: "0.7.0".into(),
        recipient: SAMPLE_RECIPIENT.into(),
        kdf_salt: SAMPLE_SALT.into(),
        location: location.clone(),
        ..BackupDeclaration::default()
    };

    let cases = [
        ("BackupManifest", json!(manifest)),
        ("BackupManifest", json!(BackupManifest { excluded: None, ..manifest.clone() })),
        ("BackupInspectResult", json!(manifest)),
        ("BackupDeclaration", json!(declaration)),
        ("BackupBeat", json!(BackupBeat { interval_hours: 24, last_run_at: "2026-09-19T03:15:00Z".into(), ..BackupBeat::default() })),
        (
            "BackupStatusResult",
            json!(BackupStatusResult {
                configured: true,
                interval_hours: 24,
                keep: 14,
                last: Some(BackupLastRun {
                    at: "2026-09-19T03:15:00Z".into(),
                    ok: true,
                    id: manifest.id.clone(),
                    bytes: 133,
                    ..BackupLastRun::default()
                }),
                ..BackupStatusResult::default()
            }),
        ),
        (
            "BackupRunResult",
            json!(BackupRunResult {
                id: manifest.id.clone(),
                key: location.key.clone(),
                bytes: 133,
                parts: manifest.parts.clone(),
                declared: true,
                ..BackupRunResult::default()
            }),
        ),
        ("BackupDeleteResult", json!(BackupDeleteResult { deleted: true })),
        (
            "BackupRestoreSetupResult",
            json!(BackupRestoreSetupResult {
                id: manifest.id.clone(),
                parts: manifest.parts[1..].to_vec(),
                ..BackupRestoreSetupResult::default()
            }),
        ),
        (
            "BackupRestoreDataResult",
            json!(BackupRestoreDataResult { restored: vec!["home.pupitre".into()], ..BackupRestoreDataResult::default() }),
        ),
        (
            "BackupSecrets",
            json!(BackupSecrets { access_key_id: "id".into(), secret_access_key: "secret".into(), private_key: SAMPLE_RECIPIENT.into() }),
        ),
        ("BackupRestoreSetupParams", json!({"location": location, "secrets_stdin": true})),
        ("BackupRestoreAbortResult", json!({"done": true})),
        ("BackupRestoreDataParams", json!({"location": location, "parts": ["home.pupitre"], "secrets_stdin": true})),
        ("BackupRunParams", json!({"projects": BACKUP_PROJECTS_ENV})),
        ("BackupDeleteParams", json!({"id": manifest.id})),
        ("BackupStatusParams", json!({})),
        ("BackupRestoreAbortParams", json!({})),
        ("BackupInspectParams", json!({"location": location, "secrets_stdin": true})),
        ("BackupContentsParams", json!({})),
        (
            "BackupContentsResult",
            json!(BackupContentsResult {
                projects: vec![BackupContentProject { name: "intranet".into(), repo: true, included: true }],
                databases: vec![BackupContentDatabase {
                    engine: "redis".into(),
                    name: BACKUP_WHOLE_SERVER.into(),
                    item: database_item("redis", BACKUP_WHOLE_SERVER),
                    included: false,
                }],
                unreadable: vec!["mysql".into()],
            }),
        ),
    ];

    for (definition, value) in cases {
        validate_value(definition, &value).unwrap_or_else(|error| panic!("{definition}: {error}"));
    }
}

#[test]
fn counts_name_nothing() {
    let counts = counts_of(&sample_parts());

    assert_eq!(counts, BackupCounts { setup: true, home: true, databases: 1, projects: 1, paths: 1 });
}

#[test]
fn a_manifest_reads_and_writes_as_go_marshals_it() {
    let manifest = sample_manifest();
    let written = gocompat::json::marshal_string(&manifest);

    assert!(
        written.starts_with(
            r#"{"format":1,"id":"20260919T031500Z-7f3a2c","created_at":"2026-09-19T03:15:00Z","trigger":"schedule","server":"#
        )
    );
    assert!(written.contains(r#""parts":[{"kind":"setup","key":"setup.pupitre","bytes":120,"sha256":""#));
    assert!(written.contains(r#""running":[],"#));
    assert_eq!(gocompat::json::unmarshal::<BackupManifest>(written.as_bytes()).unwrap(), manifest);

    let nulls: BackupManifest =
        gocompat::json::unmarshal(br#"{"format":1,"modules":null,"running":null,"parts":null,"warnings":null}"#).unwrap();
    assert!(nulls.modules.is_empty() && nulls.parts.is_empty() && nulls.excluded.is_none());
}

#[test]
fn results_write_their_lists_and_omissions_as_go_does() {
    assert_eq!(gocompat::json::marshal_string(&BackupBeat { interval_hours: 24, ..BackupBeat::default() }), r#"{"interval_hours":24}"#);
    assert_eq!(
        gocompat::json::marshal_string(&BackupRestoreSetupResult::default()),
        r#"{"id":"","modules":[],"defer":[],"extra":[],"projects":[],"dropped":[],"parts":[],"warnings":[]}"#
    );
    assert_eq!(
        gocompat::json::marshal_string(&BackupStatusResult {
            last: Some(BackupLastRun { at: "2026-09-19T03:15:00Z".into(), ..BackupLastRun::default() }),
            ..BackupStatusResult::default()
        }),
        r#"{"configured":false,"interval_hours":0,"keep":0,"running":false,"last":{"at":"2026-09-19T03:15:00Z","ok":false}}"#
    );

    let read: BackupRestoreSetupResult = gocompat::json::unmarshal(br#"{"id":"x","defer":["db.redis"]}"#).unwrap();
    assert_eq!(read.deferred, ["db.redis"]);
}

#[derive(Deserialize)]
struct Fixtures {
    kdf: Vec<KdfFixture>,
    containers: Vec<ContainerFixture>,
}

#[derive(Deserialize)]
struct KdfFixture {
    salt: String,
    iterations: u32,
    private_key: String,
    recipient: String,
}

#[derive(Deserialize)]
struct ContainerFixture {
    name: String,
    chunk_bytes: usize,
    sealed: String,
}

#[test]
fn the_backup_fixtures_hold_to_the_constants() {
    let raw = std::fs::read(golden::go_agent().join("internal/contract/backup.fixtures.json")).unwrap();
    let fixtures: Fixtures = gocompat::json::unmarshal(&raw).unwrap();
    let decoded = |text: &str| STANDARD.decode(text).unwrap();

    for kdf in &fixtures.kdf {
        assert_eq!(kdf.iterations, BACKUP.kdf.iterations);
        assert_eq!(decoded(&kdf.salt).len(), BACKUP.kdf.salt_bytes);
        assert_eq!(decoded(&kdf.private_key).len(), BACKUP.kdf.key_bytes);

        let manifest = BackupManifest {
            recipient: kdf.recipient.clone(),
            kdf: BackupKdf { alg: BACKUP.kdf.alg.clone(), iterations: i64::from(kdf.iterations), salt: kdf.salt.clone() },
            ..sample_manifest()
        };
        validate_value("BackupManifest", &manifest).unwrap();
    }

    for container in &fixtures.containers {
        let sealed = decoded(&container.sealed);

        assert!(
            (BACKUP.container.min_chunk_bytes..=BACKUP.container.max_chunk_bytes).contains(&container.chunk_bytes),
            "{}",
            container.name
        );
        assert!(sealed.starts_with(BACKUP.container.magic.as_bytes()), "{}", container.name);
        assert!(sealed.len() >= BACKUP.container.header_bytes + BACKUP.container.tag_bytes, "{}", container.name);
    }
}
