use contract::{
    BACKUP_MANIFEST_KEY, BACKUP_PART_DATABASE, BACKUP_PROJECTS_ENV, BACKUP_PROJECTS_FULL, BACKUP_TRIGGER_MANUAL, BACKUP_TRIGGER_SCHEDULE,
    BackupManifest, ErrorCode, validate_value,
};
use sha2::{Digest, Sha256};

use super::*;
use crate::archive::hex;
use crate::testing::names;

#[test]
fn a_backup_carries_every_part_sealed_for_the_recipient() {
    let bucket = fresh_bucket();
    let b = Bench::new(&bucket).configured();

    let result = b.run(BACKUP_TRIGGER_MANUAL);

    assert_eq!(
        keys(&result.parts),
        [
            "setup.pupitre",
            "home.pupitre",
            "db-postgres-roles.pupitre",
            "db-postgres-shop.pupitre",
            "db-redis.pupitre",
            "project-intranet.pupitre",
            "path-notes.pupitre"
        ],
        "warnings {:?}",
        result.warnings
    );

    assert!(result.declared && result.warnings.is_empty() && result.key.starts_with(&format!("pupitre/{SERVER_ID}/")), "{result:?}");

    for part in &result.parts {
        let sealed = bucket.object(&format!("{}/{}", result.key, part.key)).unwrap();
        assert_eq!(
            (hex(&Sha256::digest(&sealed)), sealed.len() as i64),
            (part.sha256.clone(), part.bytes),
            "{}: the manifest does not bind the object",
            part.key
        );
    }

    assert_eq!(
        opened(&bucket, &format!("{}/db-postgres-shop.pupitre", result.key)),
        PG_DUMP.as_bytes(),
        "the dump must travel as pg_dump wrote it"
    );
    assert_eq!(opened(&bucket, &format!("{}/db-redis.pupitre", result.key)), REDIS_SNAPSHOT.as_bytes());
    assert_eq!(opened(&bucket, &format!("{}/db-postgres-roles.pupitre", result.key)), PG_ROLES.as_bytes());

    let setup = names(&opened(&bucket, &format!("{}/setup.pupitre", result.key)));
    for name in [
        "etc/pupitre/install.json",
        "etc/pupitre/projects.local.json",
        "etc/pupitre/migrations.json",
        "etc/pupitre/env",
        "var/lib/pupitre/projects.running.json",
    ] {
        assert!(setup.iter().any(|held| held == name), "setup lacks {name}: {setup:?}");
    }

    let home = names(&opened(&bucket, &format!("{}/home.pupitre", result.key)));
    assert!(home.contains(&".ssh/id_ed25519".into()) && !home.contains(&".ssh/authorized_keys".into()), "{home:?}");
    assert!(home.contains(&".claude.json".into()) && home.contains(&".claude/settings.json".into()), "{home:?}");
    assert!(!home.iter().any(|name| name.starts_with(".claude/remote")), "{home:?}");
    assert!(home.contains(&".t3/userdata/state.sqlite".into()), "{home:?}");
    assert!(
        ![".t3/runtime", ".t3/caches", ".t3/worktrees"].iter().any(|folder| home.iter().any(|name| name.starts_with(folder))),
        "{home:?}"
    );

    let project = names(&opened(&bucket, &format!("{}/project-intranet.pupitre", result.key)));
    assert!(project.contains(&".git/HEAD".into()) && project.contains(&".env.local".into()), "{project:?}");
    assert!(!project.iter().any(|name| name.contains("node_modules")), "{project:?}");

    let part = part_named(&result.parts, "project-intranet.pupitre").unwrap();
    let git = part.git.as_ref().unwrap();
    assert_eq!(
        (git.branch.as_str(), git.dirty, git.ahead, git.repo.as_str(), part.mode.as_str()),
        ("feature", 2, 2, PROJECT_REPO, BACKUP_PROJECTS_FULL)
    );
}

#[test]
fn the_manifest_is_written_last_and_declared_with_its_digest() {
    let bucket = fresh_bucket();
    let b = Bench::new(&bucket).configured();

    let result = b.run(BACKUP_TRIGGER_SCHEDULE);

    let raw = bucket.object(&format!("{}/{BACKUP_MANIFEST_KEY}", result.key)).expect("no manifest");
    let manifest: BackupManifest = serde_json::from_slice(&raw).unwrap();
    validate_value("BackupManifest", &manifest).unwrap();

    assert_eq!(
        (
            manifest.recipient.as_str(),
            manifest.kdf.salt.as_str(),
            manifest.server.id.as_str(),
            manifest.server.config_revision,
            manifest.running.clone()
        ),
        (RECIPIENT, SALT, SERVER_ID, 5, vec![PROJECT.to_string()])
    );

    let declared = b.platform.declarations();
    assert_eq!(declared.len(), 1);
    assert_eq!(declared[0].location.sha256, hex(&Sha256::digest(&raw)));
    assert_eq!((declared[0].counts.databases, declared[0].trigger.as_str()), (3, BACKUP_TRIGGER_SCHEDULE));
    validate_value("BackupDeclaration", &declared[0]).unwrap();

    let encoded = serde_json::to_string(&declared[0]).unwrap();
    assert!(!encoded.contains(PROJECT) && !encoded.contains("shop"), "the platform must learn no name: {encoded}");
}

#[test]
fn no_secret_reaches_the_journal() {
    let b = Bench::new(&fresh_bucket()).configured();

    b.run(BACKUP_TRIGGER_MANUAL);

    let journal = std::fs::read_to_string(&b.log_path).unwrap();
    for secret in [SECRET, REDIS_PASSWORD] {
        assert!(!journal.contains(secret), "a secret reached the journal:\n{journal}");
    }
}

#[test]
fn a_next_backup_copies_inside_the_bucket_what_did_not_change() {
    let bucket = fresh_bucket();
    let b = Bench::new(&bucket).configured();

    let first = b.run(BACKUP_TRIGGER_MANUAL);
    b.advance(time::Duration::hours(1));
    let second = b.run(BACKUP_TRIGGER_MANUAL);

    assert!(bucket.calls("CopyObject") >= 2, "the unchanged tree parts must be copied, {} copies", bucket.calls("CopyObject"));

    for key in ["project-intranet.pupitre", "path-notes.pupitre", "home.pupitre"] {
        let (before, after) = (part_named(&first.parts, key).unwrap(), part_named(&second.parts, key).unwrap());
        assert!(before.sha256 == after.sha256 && !before.fingerprint.is_empty(), "{key}: a copy is the same object");
    }

    assert!(bucket.object(&format!("{}/project-intranet.pupitre", second.key)).is_some(), "the copy must stand under the new backup");
}

#[test]
fn a_failed_database_is_a_warning_and_the_backup_goes_on() {
    let bucket = fresh_bucket();
    let b = Bench::new(&bucket).configured();
    {
        let mut machine = b.fake.lock();
        machine.answers.remove("pg_dump --format=custom --dbname=shop");
        machine.refuse("pg_dump --format=custom --dbname=shop", "");
    }

    let result = b.run(BACKUP_TRIGGER_MANUAL);

    assert!(part_named(&result.parts, "db-postgres-shop.pupitre").is_none(), "a failed dump must not be in the manifest");
    assert!(result.warnings.len() == 1 && result.warnings[0].contains("db:postgres:shop"), "{:?}", result.warnings);
    assert!(part_named(&result.parts, "project-intranet.pupitre").is_some() && bucket.open_uploads() == 0);

    let status = b.service.status().unwrap();
    let last = status.last.unwrap();
    assert!(last.ok && last.warnings.len() == 1, "the status says the backup exists and what it lacks: {last:?}");

    assert_eq!(b.service.beat().map(|beat| beat.last_warnings), Some(1), "the heartbeat counts what the last backup lacks");
}

#[test]
fn a_bucket_that_refuses_the_setup_stops_the_backup() {
    let bucket = fresh_bucket();
    let b = Bench::new(&bucket).configured();
    bucket.refuse("PutObject", 403, "AccessDenied");

    let error = b.service.run(None, BACKUP_TRIGGER_MANUAL, &Overrides::default()).unwrap_err();
    let refusal = error.downcast_ref::<protocol::Error>().expect("a refusal");
    assert!(refusal.code == ErrorCode::StorageRefused && !refusal.fix.is_empty(), "{refusal:?}");

    assert!(!bucket.keys().iter().any(|key| key.ends_with(BACKUP_MANIFEST_KEY)), "a backup without its configuration writes no manifest");

    let last = b.service.status().unwrap().last.unwrap();
    assert!(!last.ok && !last.error.is_empty(), "{last:?}");
}

#[test]
fn an_unconfigured_server_refuses_to_back_up() {
    let b = Bench::new(&fresh_bucket());

    let error = b.service.run(None, BACKUP_TRIGGER_MANUAL, &Overrides::default()).unwrap_err();

    assert_eq!(refusal_code(&error), Some(ErrorCode::ModuleNotFound), "{error}");
}

#[test]
fn overrides_leave_out_what_the_reader_asks() {
    let b = Bench::new(&fresh_bucket()).configured();

    let overrides = Overrides { databases: Some(false), projects: BACKUP_PROJECTS_ENV.into(), ..Overrides::default() };
    let result = b.service.run(None, BACKUP_TRIGGER_MANUAL, &overrides).unwrap();

    assert!(!result.parts.iter().any(|part| part.kind == BACKUP_PART_DATABASE), "no database was asked for");
    assert_eq!(part_named(&result.parts, "project-intranet.pupitre").unwrap().mode, BACKUP_PROJECTS_ENV);
}

#[test]
fn an_env_project_carries_only_what_git_ignores() {
    let bucket = fresh_bucket();
    let b = Bench::new(&bucket).configured();
    b.fake.lock().answer("check-ignore", ".env.local\n");

    let overrides = Overrides { projects: BACKUP_PROJECTS_ENV.into(), ..Overrides::default() };
    let result = b.service.run(None, BACKUP_TRIGGER_MANUAL, &overrides).unwrap();

    assert_eq!(names(&opened(&bucket, &format!("{}/project-intranet.pupitre", result.key))), [".env.local"]);
}

#[test]
fn a_platform_that_does_not_answer_leaves_a_declaration_for_the_daemon() {
    for tick in [time::Duration::ZERO, time::Duration::milliseconds(1)] {
        let b = Bench::new(&fresh_bucket()).configured().ticking(tick);
        b.platform.set_down(true);

        let result = b.run(BACKUP_TRIGGER_MANUAL);
        assert!(!result.declared, "{tick}: an unanswered declaration is not declared");

        b.platform.set_down(false);
        b.service.tend();

        let declared = b.platform.declarations();
        assert!(declared.len() == 1 && declared[0].id == result.id, "{tick}: the pending declaration is the backup's: {declared:?}");

        b.service.tend();
        assert_eq!(b.platform.declarations().len(), 1, "{tick}: a declaration goes out once");
    }
}

#[test]
fn the_record_is_written_as_go_writes_it() {
    let b = Bench::new(&fresh_bucket()).configured();

    b.run(BACKUP_TRIGGER_MANUAL);

    let written = String::from_utf8(b.file(STATE_PATH).unwrap()).unwrap();
    assert!(
        written
            .starts_with("{\n  \"last_run_at\": \"2026-09-24T03:00:00Z\",\n  \"last_ok_at\": \"2026-09-24T03:00:00Z\",\n  \"last\": {\n"),
        "{written}"
    );
    assert!(written.ends_with("\n  \"pending_declarations\": []\n}\n"), "{written}");
}
