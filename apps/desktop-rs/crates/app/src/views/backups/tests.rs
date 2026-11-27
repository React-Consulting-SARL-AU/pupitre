use std::sync::Mutex;

use contract::backup::{BackupIdentity, derive_backup_identity};
use data::backup::{BackupConnectionInput, BackupConnectionView, BackupStorage, HeldBackup};
use platform::{PlatformBackup, ProbeRefusal};
use serde_json::{Value, json};

use super::connect::{
    ConnectDeps, FieldProblem, PassphraseProblem, Probe, Provider, StorageField, aws_endpoint,
    connect_backup, draw_passphrase, drifts_from, fingerprint, latest_identity, passphrase_problem,
    phrase_ready, provider_of, r2_endpoint, storage_problems, switched_to,
};
use super::console::{Console, DEMO_PASSPHRASE, DemoConsole};
use super::problem::{Problem, worded};
use super::restore::{data_parts, unlock};
use crate::i18n::Locale;
use crate::views::catalog::manifest::{CatalogView, Module};

const R2_ACCOUNT: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f0";

fn module() -> Module {
    let manifest: Value = serde_json::from_str(include_str!("../../../demo/backups/manifest.json"))
        .unwrap_or_else(|error| panic!("{error}"));
    let view = CatalogView::read(json!({ "modules": [manifest], "presets": [] }))
        .unwrap_or_else(|error| panic!("{error}"));

    view.modules[0].clone()
}

/// One round instead of 600,000: the rule is the same, the test is quick.
fn quick(passphrase: &str, salt: &[u8]) -> BackupIdentity {
    derive_backup_identity(passphrase, salt, 1)
}

fn storage() -> BackupStorage {
    BackupStorage {
        endpoint: r2_endpoint(R2_ACCOUNT),
        region: "auto".to_owned(),
        bucket: "atelier-backups".to_owned(),
        prefix: "pupitre".to_owned(),
        path_style: true,
        access_key_id: "4c1e9a0b7d2f6e3a8b5c".to_owned(),
    }
}

#[derive(Default)]
struct Bucket {
    refusal: Option<ProbeRefusal>,
    probed: Mutex<Vec<String>>,
}

impl Probe for Bucket {
    fn probe(&self, storage: &platform::BackupStorage, _: &str) -> Result<(), ProbeRefusal> {
        self.probed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(storage.bucket.clone());

        self.refusal.clone().map_or(Ok(()), Err)
    }
}

fn input(secret: Option<&str>, passphrase: Option<&str>) -> BackupConnectionInput {
    BackupConnectionInput {
        storage: storage(),
        secret_access_key: secret.map(str::to_owned),
        passphrase: passphrase.map(str::to_owned),
    }
}

fn deps<'a>(
    probe: &'a Bucket,
    held: Option<&'a HeldBackup>,
    console: Option<&'a dyn Console>,
) -> ConnectDeps<'a> {
    ConnectDeps {
        held,
        probe,
        console,
        derive: &quick,
        random: &|bytes: &mut [u8]| bytes.fill(7),
    }
}

#[test]
fn the_bucket_fields_follow_the_servers_own_patterns() {
    let module = module();
    let blank = BackupStorage {
        endpoint: String::new(),
        bucket: String::new(),
        access_key_id: String::new(),
        ..storage()
    };
    let problems = storage_problems(Provider::Other, &blank, &module);

    assert_eq!(
        problems.get(&StorageField::Endpoint),
        Some(&FieldProblem::Required)
    );
    assert_eq!(
        problems.get(&StorageField::Bucket),
        Some(&FieldProblem::Required)
    );
    assert_eq!(
        problems.get(&StorageField::AccessKeyId),
        Some(&FieldProblem::Required)
    );

    let http = BackupStorage {
        endpoint: "http://minio.local".to_owned(),
        bucket: "Up".to_owned(),
        prefix: "/lead".to_owned(),
        ..storage()
    };
    let problems = storage_problems(Provider::Other, &http, &module);

    assert_eq!(
        problems.get(&StorageField::Endpoint),
        Some(&FieldProblem::Http)
    );
    assert_eq!(
        problems.get(&StorageField::Bucket),
        Some(&FieldProblem::Bucket)
    );
    assert_eq!(
        problems.get(&StorageField::Prefix),
        Some(&FieldProblem::Prefix)
    );

    let short = BackupStorage {
        endpoint: r2_endpoint("abc"),
        ..storage()
    };

    assert_eq!(
        storage_problems(Provider::R2, &short, &module).get(&StorageField::Endpoint),
        Some(&FieldProblem::R2Account)
    );
    assert!(storage_problems(Provider::R2, &storage(), &module).is_empty());
}

#[test]
fn a_provider_is_read_back_from_its_endpoint() {
    let pasted = format!("https://{R2_ACCOUNT}.r2.cloudflarestorage.com/");

    assert_eq!(r2_endpoint(&pasted), r2_endpoint(R2_ACCOUNT));
    assert_eq!(provider_of(&r2_endpoint(R2_ACCOUNT)), Provider::R2);
    assert_eq!(provider_of(&aws_endpoint("eu-west-3")), Provider::Aws);
    assert_eq!(provider_of("https://s3.fr-par.scw.cloud"), Provider::Other);
    assert_eq!(provider_of(""), Provider::R2);

    let aws = switched_to(Provider::Aws, &storage());

    assert!(!aws.path_style && aws.region.is_empty() && aws.endpoint.is_empty());
    assert_eq!(switched_to(Provider::Other, &aws).region, "auto");
}

#[test]
fn a_passphrase_is_long_enough_twice_and_a_drawn_one_written_down() {
    assert_eq!(
        passphrase_problem("short", "short"),
        Some(PassphraseProblem::Short)
    );
    assert_eq!(
        passphrase_problem("long enough phrase", "long enough phrasE"),
        Some(PassphraseProblem::Mismatch)
    );
    assert!(passphrase_problem("  long enough phrase ", "  long enough phrase ").is_none());

    let mut counter = 0u8;
    let drawn = draw_passphrase(&mut |bytes: &mut [u8]| {
        for byte in bytes {
            *byte = counter;
            counter = counter.wrapping_add(37);
        }
    });

    assert_eq!(drawn.split('-').count(), 6);
    assert!(drawn.split('-').all(|group| group.len() == 4));
    assert!(!drawn.contains(['0', '1', 'o', 'l', 'i']));
    assert!(!phrase_ready(&drawn, &drawn, true, false));
    assert!(phrase_ready(&drawn, &drawn, true, true));
}

#[test]
fn a_fingerprint_reads_in_four_groups() {
    let said = fingerprint("5w2ABKEabOP7zH6HmX2sRXhTD9g8+6U2D1+R9EyVJhM=");

    assert_eq!(said.len(), 19);
    assert_eq!(said.split(' ').count(), 4);
}

#[test]
fn a_connection_is_proven_then_takes_a_passphrase_a_held_or_the_organizations_identity() {
    let module = module();
    let bucket = Bucket::default();
    let console = DemoConsole::new();
    let organization = latest_identity(&console.backups(None).unwrap_or_default())
        .unwrap_or_else(|| panic!("the demo organization has backups"));

    let (chosen, secret) = connect_backup(
        &input(Some("s3cret"), Some("a long passphrase")),
        &module,
        &deps(&bucket, None, None),
    )
    .unwrap_or_else(|problem| panic!("{problem:?}"));

    assert_eq!(secret, "s3cret");
    assert_ne!(chosen.recipient, organization.recipient);

    let (adopted, _) = connect_backup(
        &input(Some("s3cret"), None),
        &module,
        &deps(&bucket, None, Some(&console)),
    )
    .unwrap_or_else(|problem| panic!("{problem:?}"));

    assert_eq!(adopted.recipient, organization.recipient);
    assert_eq!(adopted.kdf_salt, organization.kdf_salt);

    let held = HeldBackup {
        view: BackupConnectionView {
            storage: storage(),
            recipient: "held".to_owned(),
            kdf_salt: "salt".to_owned(),
        },
        secret: "kept".to_owned(),
    };
    let (kept, secret) = connect_backup(
        &input(None, None),
        &module,
        &deps(&bucket, Some(&held), None),
    )
    .unwrap_or_else(|problem| panic!("{problem:?}"));

    assert_eq!((kept.recipient.as_str(), secret.as_str()), ("held", "kept"));
    assert_eq!(
        connect_backup(&input(Some("s"), None), &module, &deps(&bucket, None, None)).err(),
        Some(Problem::PassphraseNone)
    );
    assert_eq!(
        connect_backup(
            &input(Some("s"), Some("short")),
            &module,
            &deps(&bucket, None, None)
        )
        .err(),
        Some(Problem::PassphraseShort)
    );
    assert_eq!(
        connect_backup(&input(None, None), &module, &deps(&bucket, None, None)).err(),
        Some(Problem::SecretNone)
    );
}

#[test]
fn a_refused_bucket_is_said_with_its_remedy_and_nothing_is_kept() {
    let module = module();
    let bucket = Bucket {
        refusal: Some(ProbeRefusal::Denied),
        ..Bucket::default()
    };
    let refused = connect_backup(
        &input(Some("s"), Some("a long passphrase")),
        &module,
        &deps(&bucket, None, None),
    )
    .err()
    .unwrap_or_else(|| panic!("the bucket refused"));
    let (message, fix) = worded(Locale::En.strings(), &refused);

    assert_eq!(refused, Problem::Probe(ProbeRefusal::Denied));
    assert!(message.contains("may not write"));
    assert!(fix.is_some_and(|fix| fix.contains("Object Read & Write")));

    let invalid = BackupConnectionInput {
        storage: BackupStorage {
            bucket: "No".to_owned(),
            ..storage()
        },
        ..input(Some("s"), None)
    };

    assert_eq!(
        connect_backup(&invalid, &module, &deps(&bucket, None, None)).err(),
        Some(Problem::Field("bucket"))
    );
    assert_eq!(
        bucket
            .probed
            .lock()
            .map(|probed| probed.len())
            .unwrap_or_default(),
        1
    );
}

fn listed() -> Vec<PlatformBackup> {
    DemoConsole::new().backups(None).unwrap_or_default()
}

#[test]
fn the_demo_backups_open_with_the_demo_passphrase_and_no_other() {
    let backups = listed();
    let id = backups[0].declaration.id.clone();
    let derive = |passphrase: &str, salt: &[u8]| {
        derive_backup_identity(passphrase, salt, contract::backup::default_iterations())
    };

    assert!(unlock(&backups, &id, DEMO_PASSPHRASE, &derive).is_ok());
    assert_eq!(
        unlock(&backups, &id, "not the passphrase", &derive).err(),
        Some(Problem::PassphraseWrong)
    );
    assert_eq!(
        unlock(&backups, "20200101T000000Z-000000", DEMO_PASSPHRASE, &quick).err(),
        Some(Problem::Unknown("20200101T000000Z-000000".to_owned()))
    );
}

#[test]
fn the_server_drifts_once_a_value_differs_from_this_computers_connection() {
    let view = BackupConnectionView {
        storage: storage(),
        recipient: "r".to_owned(),
        kdf_salt: "s".to_owned(),
    };

    assert!(!drifts_from(&view, |key| match key {
        "bucket" => Some(json!("atelier-backups")),
        _ => None,
    }));
    assert!(drifts_from(&view, |key| match key {
        "bucket" => Some(json!("another")),
        _ => None,
    }));
}

#[test]
fn only_the_data_parts_come_back_after_the_configuration() {
    let parts: Vec<contract::schema::BackupPart> = serde_json::from_value(json!([
        { "kind": "setup", "key": "setup.pupitre", "bytes": 1, "sha256": "0" },
        { "kind": "home", "key": "home.pupitre", "bytes": 1, "sha256": "0", "paths": [] },
        { "kind": "path", "key": "path-notes.pupitre", "bytes": 1, "sha256": "0", "path": "notes" },
    ]))
    .unwrap_or_else(|error| panic!("{error}"));

    assert_eq!(data_parts(&parts), ["home.pupitre", "path-notes.pupitre"]);
}
