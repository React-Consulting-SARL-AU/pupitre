use contract::{BACKUP_MANIFEST_KEY, BackupManifest, ErrorCode, validate_value};
use sha2::{Digest, Sha256};
use sys::fake::UnitState;

use super::*;
use crate::archive::hex;
use crate::record::Marker;

fn engines_ready(bench: &Bench) {
    let mut machine = bench.fake.lock();
    machine.packages.insert("postgresql-17".into(), "17.2".into());
    machine.packages.insert("redis-server".into(), "7.0.15".into());
    machine.units.insert("redis-server".into(), UnitState::Active);
    machine.dirs.insert(text(&bench.projects.join(PROJECT)));
}

#[test]
fn a_fresh_server_comes_back_as_the_backup_left_it() {
    let (bucket, source, made) = backed_up();
    let location = source.location();

    let fresh = Bench::new(&bucket);
    fresh.fake.lock().files.insert(SERVER_ID_PATH.into(), b"srv_new\n".to_vec());

    let setup = fresh.service.restore_setup(None, &location, &fresh.secrets(), false).unwrap();

    assert_eq!(fresh.file(INSTALL_PATH), source.file(INSTALL_PATH), "the configuration must be the backup's, byte for byte");
    assert_eq!(fresh.file(&fresh.paths.running).unwrap(), RUNNING_WINDOWS.as_bytes());

    assert_eq!(setup.id, made.id);
    assert_eq!(setup.projects, [PROJECT]);
    assert!(setup.dropped.is_empty() && setup.extra.is_empty() && setup.modules.contains(&"db.postgres".to_string()), "{setup:?}");
    assert!(!keys(&setup.parts).contains(&"setup.pupitre".to_string()) && setup.parts.len() == made.parts.len() - 1);
    assert!(fresh.file(MARKER_PATH).is_some(), "a restore under way leaves its marker");

    engines_ready(&fresh);

    let data = fresh.service.restore_data(None, &location, &fresh.secrets(), &keys(&setup.parts), true).unwrap();

    assert!(data.failed.is_empty() && data.restored.len() == setup.parts.len() && data.started == [PROJECT], "{data:?}");
    validate_value("BackupRestoreSetupResult", &setup).unwrap();
    validate_value("BackupRestoreDataResult", &data).unwrap();

    for (rel, want) in [
        (".ssh/id_ed25519", "private key of dev"),
        (".claude.json", r#"{"session":"signed in"}"#),
        ("notes/todo.md", "- restore everything"),
        ("projects/intranet/.git/HEAD", "ref: refs/heads/feature\n"),
        ("projects/intranet/.env.local", "SECRET=1"),
        ("projects/intranet/src/a.ts", "export const a = 1"),
    ] {
        assert_eq!(std::fs::read_to_string(fresh.home.join(rel)).ok().as_deref(), Some(want), "{rel}");
    }

    for rel in [".ssh/authorized_keys", "projects/intranet/node_modules"] {
        assert!(!fresh.home.join(rel).exists(), "{rel} must not come back");
    }

    let machine = fresh.fake.lock();
    assert_eq!(machine.fed_to("pg_restore --create").as_deref(), Some(PG_DUMP.as_bytes()));
    assert_eq!(machine.fed_to("psql --no-psqlrc --quiet").as_deref(), Some(PG_ROLES.as_bytes()));
    assert_eq!(machine.files.get("/var/lib/redis/dump.rdb").map(Vec::as_slice), Some(REDIS_SNAPSHOT.as_bytes()));

    let commands = machine.commands().join("\n");
    let (roles, database) = (commands.find("psql --no-psqlrc --quiet"), commands.find("pg_restore"));
    assert!(
        roles.is_some() && database > roles && !commands.contains("dropdb"),
        "roles come first, and nothing of before is set aside:\n{commands}"
    );
    assert!(commands.contains("bun install"), "a restored project gets its dependencies back:\n{commands}");
    assert!(!machine.files.contains_key(MARKER_PATH), "the marker goes at the end of the restore");
}

#[test]
fn an_installed_server_is_only_reverted_when_asked() {
    let (bucket, source, _) = backed_up();
    let location = source.location();

    let installed = Bench::new(&bucket).configured();
    installed.fake.lock().files.insert(installed.paths.local.clone(), registry_of("legacy", "git@github.com:pupitre/legacy.git"));
    installed.install(json!({"modules": ["core.system", "ai.claude"]}));

    let error = installed.service.restore_setup(None, &location, &installed.secrets(), false).unwrap_err();
    assert_eq!(refusal_code(&error), Some(ErrorCode::BadRequest), "{error}");

    let setup = installed.service.restore_setup(None, &location, &installed.secrets(), true).unwrap();
    assert!(setup.dropped == ["legacy"] && setup.extra == ["ai.claude"], "{setup:?}");
}

#[test]
fn an_abort_puts_back_what_the_machine_held() {
    let (bucket, source, _) = backed_up();
    let location = source.location();

    let fresh = Bench::new(&bucket);
    fresh.service.restore_setup(None, &location, &fresh.secrets(), false).unwrap();
    fresh.service.abort().unwrap();

    for path in [INSTALL_PATH, &fresh.paths.local, MARKER_PATH] {
        assert!(fresh.file(path).is_none(), "{path} must be gone: the machine held nothing before");
    }

    let reverted = Bench::new(&bucket).configured();
    reverted.install(json!({"modules": ["core.system"], "config": {"core.system": {"timezone": "Europe/Paris"}}}));
    let before = reverted.file(INSTALL_PATH);

    reverted.service.restore_setup(None, &location, &reverted.secrets(), true).unwrap();
    reverted.service.abort().unwrap();

    assert_eq!(reverted.file(INSTALL_PATH), before, "the configuration of before must be back");
}

#[test]
fn the_restore_marker_lands_before_the_backups_files() {
    let (bucket, source, _) = backed_up();
    let fresh = Bench::new(&bucket);

    fresh.service.restore_setup(None, &source.location(), &fresh.secrets(), false).unwrap();

    let mutations = fresh.fake.lock().mutations.clone();
    let marked = mutations.iter().position(|mutation| mutation == &format!("write {MARKER_PATH}"));
    let laid = mutations.iter().position(|mutation| mutation == &format!("write {INSTALL_PATH}"));

    assert!(
        marked.is_some() && laid.is_some() && marked < laid,
        "a restore cut short after its files must still read as one:\n{}",
        mutations.join("\n")
    );
}

#[test]
fn an_abort_after_a_setup_cut_short_puts_the_machine_back() {
    let (bucket, source, _) = backed_up();

    let reverted = Bench::new(&bucket).configured();
    reverted.install(json!({"modules": ["core.system"], "config": {"core.system": {"timezone": "Europe/Paris"}}}));
    let before = reverted.file(INSTALL_PATH);

    reverted.service.restore_setup(None, &source.location(), &reverted.secrets(), true).unwrap();

    let mut marker = Marker::read(&reverted.file(MARKER_PATH).unwrap()).unwrap();
    marker.installed.clear();
    {
        let mut machine = reverted.fake.lock();
        machine.files.insert(MARKER_PATH.into(), serde_json::to_vec(&marker).unwrap());
        machine.files.insert(INSTALL_PATH.into(), br#"{"modules":["core.system"],"half":"laid"}"#.to_vec());
    }

    reverted.service.abort().unwrap();

    assert_eq!(reverted.file(INSTALL_PATH), before, "a setup that never finished is undone whatever it left");
}

#[test]
fn a_database_dump_is_read_whole_before_its_engine_sees_it() {
    let (bucket, source, made) = backed_up();
    let location = source.location();
    let fresh = Bench::new(&bucket);

    fresh.service.restore_setup(None, &location, &fresh.secrets(), false).unwrap();

    {
        let mut machine = fresh.fake.lock();
        machine.packages.insert("postgresql-17".into(), "17.2".into());
        machine.answer(
            "df -P -B1 /var/lib/postgresql",
            "Filesystem 1-blocks Used Available Capacity Mounted on\n/dev/sda1 1073741824 1073741824 0 100% /\n",
        );
    }

    let key = made.parts.iter().find(|part| part.engine == "postgres" && part.name == "shop").unwrap().key.clone();
    let data = fresh.service.restore_data(None, &location, &fresh.secrets(), std::slice::from_ref(&key), false).unwrap();

    assert!(data.failed == [key] && !data.warnings.is_empty() && data.warnings[0].contains("/var/lib/postgresql"), "{data:?}");
    assert!(fresh.fake.lock().fed_to("pg_restore").is_none(), "a restore the disk cannot hold never reaches the engine");
}

#[test]
fn what_does_not_match_the_record_is_refused_before_anything_is_written() {
    let (bucket, source, made) = backed_up();
    let location = source.location();
    let fresh = Bench::new(&bucket);

    let tampered = BackupLocation { sha256: "0".repeat(64), ..location.clone() };
    let error = fresh.service.restore_setup(None, &tampered, &fresh.secrets(), false).unwrap_err();
    assert_eq!(refusal_code(&error), Some(ErrorCode::BackupCorrupt), "{error}");

    let gone =
        BackupLocation { key: format!("{}20200101T000000Z-000000", location.key.strip_suffix(&made.id).unwrap()), ..location.clone() };
    let error = fresh.service.inspect(&gone, &fresh.secrets()).unwrap_err();
    assert_eq!(refusal_code(&error), Some(ErrorCode::BackupMissing), "{error}");

    let wrong = BackupSecrets { private_key: OTHER_PRIVATE_KEY.into(), ..fresh.secrets() };
    let error = fresh.service.restore_setup(None, &location, &wrong, false).unwrap_err();
    assert_eq!(refusal_code(&error), Some(ErrorCode::BadRequest), "{error}");

    assert!(fresh.file(INSTALL_PATH).is_none(), "nothing may be written on a refusal");
}

#[test]
fn a_configuration_from_a_newer_agent_is_refused() {
    let (bucket, source, made) = backed_up();
    let mut location = source.location();

    let key = format!("{}/{BACKUP_MANIFEST_KEY}", made.key);
    let mut manifest: BackupManifest = serde_json::from_slice(&bucket.object(&key).unwrap()).unwrap();
    manifest.server.config_revision = 99;

    let rewritten = serde_json::to_vec(&manifest).unwrap();
    bucket.put_object(&key, &rewritten, NOW);
    location.sha256 = hex(&Sha256::digest(&rewritten));

    let fresh = Bench::new(&bucket);
    let error = fresh.service.restore_setup(None, &location, &fresh.secrets(), false).unwrap_err();

    assert_eq!(refusal_code(&error), Some(ErrorCode::BackupUnsupported), "{error}");
}

#[test]
fn an_altered_part_fails_alone_and_the_others_come_back() {
    let (bucket, source, made) = backed_up();
    let location = source.location();

    let key = format!("{}/path-notes.pupitre", made.key);
    let mut altered = bucket.object(&key).unwrap();
    *altered.last_mut().unwrap() ^= 1;
    bucket.put_object(&key, &altered, NOW);

    let fresh = Bench::new(&bucket);
    fresh.service.restore_setup(None, &location, &fresh.secrets(), false).unwrap();

    let wanted = ["path-notes.pupitre".to_string(), "home.pupitre".to_string()];
    let data = fresh.service.restore_data(None, &location, &fresh.secrets(), &wanted, false).unwrap();

    assert!(data.failed == ["path-notes.pupitre"] && data.restored == ["home.pupitre"] && data.started.is_empty(), "{data:?}");
    assert!(!fresh.home.join("notes").exists(), "an altered part must never be opened");
}

#[test]
fn a_part_the_backup_does_not_hold_is_refused() {
    let (bucket, source, _) = backed_up();
    let fresh = Bench::new(&bucket);

    let error = fresh.service.restore_data(None, &source.location(), &fresh.secrets(), &["setup.pupitre".to_string()], true).unwrap_err();

    assert_eq!(refusal_code(&error), Some(ErrorCode::BadRequest), "{error}");
}

#[test]
fn a_bucket_reached_in_clear_or_by_a_strange_name_is_refused() {
    let (bucket, source, _) = backed_up();
    let fresh = Bench::new(&bucket);
    let asked = bucket.calls("GetObject");

    let changes: [fn(&mut BackupLocation); 3] = [
        |location| location.endpoint = location.endpoint.replacen("https://", "http://", 1),
        |location| location.bucket = "Not_A_Bucket".into(),
        |location| location.region = "eu west".into(),
    ];

    for change in changes {
        let mut location = source.location();
        change(&mut location);

        let error = fresh.service.inspect(&location, &fresh.secrets()).unwrap_err();
        assert_eq!(refusal_code(&error), Some(ErrorCode::BadRequest), "{location:?}: {error}");
    }

    assert_eq!(bucket.calls("GetObject"), asked, "nothing may be asked of a bucket refused");
}

#[test]
fn a_delete_names_a_backup_and_nothing_else() {
    let (bucket, source, made) = backed_up();

    for id in ["", "../other-server", &format!("{}/..", made.id), "*"] {
        let error = source.service.delete(id).unwrap_err();
        assert_eq!(refusal_code(&error), Some(ErrorCode::BadRequest), "{id:?}: {error}");
    }

    assert!(holds(&bucket, &made.id), "a refused delete removes nothing");
}

#[test]
fn nothing_is_opened_without_the_manifest_digest() {
    let (bucket, source, _) = backed_up();
    let fresh = Bench::new(&bucket);
    let location = BackupLocation { sha256: String::new(), ..source.location() };

    let refusals = [
        fresh.service.inspect(&location, &fresh.secrets()).map(drop).unwrap_err(),
        fresh.service.restore_setup(None, &location, &fresh.secrets(), false).map(drop).unwrap_err(),
        fresh.service.restore_data(None, &location, &fresh.secrets(), &["home.pupitre".to_string()], false).map(drop).unwrap_err(),
    ];

    for error in &refusals {
        assert_eq!(refusal_code(error), Some(ErrorCode::BadRequest), "{error}");
    }

    assert!(fresh.file(INSTALL_PATH).is_none(), "nothing may be written on a refusal");
}

/// Root restores into dev's home: a link dev planted since the backup must not carry root's writes outside it.
#[test]
fn a_restore_never_works_outside_the_home_through_a_link_planted_since() {
    let (_bucket, b, made) = backed_up();
    assert!(part_named(&made.parts, "project-intranet.pupitre").is_some(), "the project must be carried");

    let elsewhere = b.temp_dir().join("projects");
    super::links::behind_a_link(&b.projects, &elsewhere);
    let victim = elsewhere.join(PROJECT).join("src/a.ts");
    write(&victim, "root's own file");

    let data = b.service.restore_data(None, &b.location(), &b.secrets(), &["project-intranet.pupitre".to_string()], false).unwrap();

    assert!(data.failed.contains(&"project-intranet.pupitre".to_string()), "a project behind a link out of the home must fail: {data:?}");
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "root's own file", "what lies outside the home must be left alone");
    assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 1, "nothing may be staged outside the home");
}
