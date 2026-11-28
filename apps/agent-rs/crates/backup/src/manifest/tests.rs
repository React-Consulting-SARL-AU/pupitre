use contract::{BACKUP_PART_SETUP, BackupKdf, BackupPart, BackupServer, ErrorCode};
use time::macros::datetime;

use super::*;

fn manifest() -> BackupManifest {
    BackupManifest {
        format: 1,
        id: "20260919T031500Z-7f3a2c".into(),
        created_at: "2026-09-19T03:15:00Z".into(),
        trigger: contract::BACKUP_TRIGGER_MANUAL.into(),
        server: BackupServer {
            id: "srv_1".into(),
            hostname: "vps".into(),
            arch: "arm64".into(),
            agent_version: "0.7.0".into(),
            config_revision: 6,
        },
        recipient: "A10gydBSR5g4m/L8q8Msuz7sSJNSPyytp4QgelrXxEw=".into(),
        kdf: BackupKdf { alg: "pbkdf2-sha256".into(), iterations: 600_000, salt: "lneDgZnxLTb17pcdSfaKvA==".into() },
        modules: vec!["core.system".into()],
        parts: vec![BackupPart {
            kind: BACKUP_PART_SETUP.into(),
            key: "setup.pupitre".into(),
            bytes: 120,
            sha256: "0".repeat(64),
            ..BackupPart::default()
        }],
        ..BackupManifest::default()
    }
}

#[test]
fn a_manifest_written_reads_back_whole() {
    let encoded = encode(&manifest());

    assert!(encoded.starts_with(b"{\n  \"format\": 1,\n  \"id\": \"20260919T031500Z-7f3a2c\",\n"));
    assert!(encoded.ends_with(b"\n}\n"));
    assert_eq!(read_manifest(&encoded).unwrap(), manifest());
}

#[test]
fn a_newer_format_is_unsupported_rather_than_corrupt() {
    let error = read_manifest(br#"{"format": 2, "whatever": true}"#).unwrap_err();

    assert_eq!(error.code, ErrorCode::BackupUnsupported);
    assert!(!error.fix.is_empty());
}

#[test]
fn a_manifest_that_is_not_one_is_corrupt() {
    for raw in [&b"not json"[..], br#"{"format": 1}"#, br#"{"format": "1"}"#] {
        let error = read_manifest(raw).unwrap_err();

        assert_eq!(error.code, ErrorCode::BackupCorrupt, "{}", String::from_utf8_lossy(raw));
    }
}

#[test]
fn an_id_is_its_second_and_a_random_suffix() {
    let id = new_id(datetime!(2026-09-19 05:15:00 +2)).unwrap();

    assert!(id.starts_with("20260919T031500Z-"), "{id}");
    assert!(ID_PATTERN.is_match(&id), "{id}");
    assert_ne!(new_id(datetime!(2026-09-19 03:15:00 UTC)).unwrap(), new_id(datetime!(2026-09-19 03:15:00 UTC)).unwrap());
    assert_eq!(stamp(datetime!(2026-09-19 05:15:00.9 +2)), "2026-09-19T03:15:00Z");
}
