use contract::{
    BACKUP_MANIFEST_KEY, BACKUP_PART_DATABASE, BACKUP_PART_PROJECT, BACKUP_PROJECTS_NONE, BACKUP_TRIGGER_MANUAL, BackupContentDatabase,
    BackupContentProject, BackupManifest, validate_value,
};
use sys::fake::UnitState;

use super::*;

const SKETCH: &str = r#"{"name":"sketch","dir":"sketch","boot":false,"runtimes":{},"processes":[{"id":"app","dir":".","pkgmgr":"bun","host":"127.0.0.1","port":3001,"routes":[],"cmd":"bun run dev"}]}"#;

impl Bench {
    pub(crate) fn setting(&self, key: &str, value: Value) {
        let mut document: Value = serde_json::from_slice(&self.file(INSTALL_PATH).unwrap()).unwrap();
        document["config"][core_modules::backup::ID][key] = value;

        self.install(document);
    }

    fn with_sketch(&self) {
        let mut registry: Value = serde_json::from_slice(&self.file(&self.paths.local).unwrap()).unwrap();
        registry["projects"].as_array_mut().unwrap().push(serde_json::from_str(SKETCH).unwrap());

        self.fake.lock().files.insert(self.paths.local.clone(), serde_json::to_vec(&registry).unwrap());
        write(&self.projects.join("sketch/draft.md"), "a sketch");
    }
}

fn manifest_of(bucket: &Fake, key: &str) -> BackupManifest {
    serde_json::from_slice(&bucket.object(&format!("{key}/{BACKUP_MANIFEST_KEY}")).unwrap()).unwrap()
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

#[test]
fn what_the_settings_leave_out_stays_out_and_is_recorded() {
    let bucket = fresh_bucket();
    let b = Bench::new(&bucket).configured();
    b.with_sketch();
    b.setting("exclude_projects", json!(["sketch", "gone"]));
    b.setting("exclude_databases", json!(["postgres:shop", "redis:*", "mysql:absent"]));

    let result = b.run(BACKUP_TRIGGER_MANUAL);
    let keys = keys(&result.parts);

    for left in ["project-sketch.pupitre", "db-postgres-shop.pupitre", "db-postgres-roles.pupitre", "db-redis.pupitre"] {
        assert!(!keys.contains(&left.to_string()), "{left} must stay out: {keys:?}");
    }

    assert!(keys.contains(&"project-intranet.pupitre".to_string()), "what is not excluded goes: {keys:?}");

    let manifest = manifest_of(&bucket, &result.key);
    let excluded = manifest.excluded.clone().unwrap();
    assert_eq!(excluded.projects, ["sketch"], "only what the server holds is recorded");
    assert_eq!(excluded.databases, ["postgres:shop", "redis:*"]);
    validate_value("BackupManifest", &manifest).unwrap();
}

#[test]
fn the_roles_go_with_their_engine_as_long_as_one_database_does() {
    let b = Bench::new(&fresh_bucket()).configured();
    {
        let mut machine = b.fake.lock();
        machine.answer("FROM pg_database WHERE datallowconn", "shop\nflyleaf\n");
        machine.answer("pg_dump --format=custom --dbname=flyleaf", "PGDMP flyleaf");
    }
    b.setting("exclude_databases", json!(["postgres:shop"]));

    let keys = keys(&b.run(BACKUP_TRIGGER_MANUAL).parts);

    assert!(keys.contains(&"db-postgres-roles.pupitre".into()) && keys.contains(&"db-postgres-flyleaf.pupitre".into()), "{keys:?}");
    assert!(!keys.contains(&"db-postgres-shop.pupitre".into()), "{keys:?}");
}

#[test]
fn the_contents_are_the_checklist_the_app_draws() {
    let b = Bench::new(&fresh_bucket()).configured();
    b.with_sketch();
    b.setting("exclude_projects", json!(["sketch"]));
    b.setting("exclude_databases", json!(["redis:*"]));

    let contents = b.service.contents().unwrap();

    assert_eq!(
        contents.projects,
        [
            BackupContentProject { name: PROJECT.into(), repo: true, included: true },
            BackupContentProject { name: "sketch".into(), repo: false, included: false }
        ]
    );
    assert_eq!(
        contents.databases,
        [
            BackupContentDatabase { engine: "postgres".into(), name: "shop".into(), item: "postgres:shop".into(), included: true },
            BackupContentDatabase { engine: "redis".into(), name: "*".into(), item: "redis:*".into(), included: false }
        ]
    );
    assert!(contents.unreadable.is_empty());
    validate_value("BackupContentsResult", &contents).unwrap();
}

#[test]
fn an_engine_that_does_not_answer_is_named_and_the_rest_is_listed() {
    let b = Bench::new(&fresh_bucket()).configured();
    {
        let mut machine = b.fake.lock();
        machine.answers.remove("FROM pg_database");
        machine.refuse("FROM pg_database", "");
    }

    let contents = b.service.contents().unwrap();

    assert_eq!(contents.unreadable, ["postgres"]);
    assert!(contents.databases.len() == 1 && contents.databases[0].item == "redis:*", "{contents:?}");
}

#[test]
fn without_the_module_everything_is_included() {
    let b = Bench::new(&fresh_bucket()).configured();
    b.install(json!({"modules": ["core.system", "db.postgres"]}));

    let contents = b.service.contents().unwrap();

    assert!(contents.projects.len() == 1 && contents.projects[0].included, "{contents:?}");
    assert!(contents.databases.len() == 1 && contents.databases[0].included, "{contents:?}");
}

fn excluding_backup() -> (Arc<Fake>, Bench) {
    let bucket = fresh_bucket();
    let source = Bench::new(&bucket).configured();
    source.with_sketch();
    source.setting("exclude_projects", json!([PROJECT, "sketch"]));
    source.setting("exclude_databases", json!(["postgres:shop"]));
    source.run(BACKUP_TRIGGER_MANUAL);

    (bucket, source)
}

#[test]
fn a_fresh_server_clones_an_excluded_project_and_drops_one_without_repository() {
    let (bucket, source) = excluding_backup();
    let location = source.location();
    let fresh = Bench::new(&bucket);

    let setup = fresh.service.restore_setup(None, &location, &fresh.secrets(), false).unwrap();

    {
        let mut machine = fresh.fake.lock();
        machine.packages.insert("postgresql-17".into(), "17.2".into());
        machine.packages.insert("redis-server".into(), "7.0.15".into());
        machine.units.insert("redis-server".into(), UnitState::Active);
        machine.dirs.insert(text(&fresh.projects.join(PROJECT)));
    }

    let data = fresh.service.restore_data(None, &location, &fresh.secrets(), &keys(&setup.parts), true).unwrap();

    let commands = fresh.fake.lock().commands().join("\n");
    assert!(commands.contains("clone") && commands.contains(PROJECT_REPO) && commands.contains("bun install"), "{commands}");
    assert!(!commands.contains("pg_restore"), "the excluded database is never made:\n{commands}");

    assert!(data.started == [PROJECT] && data.failed.is_empty(), "{data:?}");

    let said = data.warnings.join("\n");
    for name in [PROJECT, "sketch", "postgres:shop"] {
        assert!(said.contains(name), "warnings must name {name}: {:?}", data.warnings);
    }

    assert!(
        !String::from_utf8(fresh.file(&fresh.paths.local).unwrap()).unwrap().contains("sketch"),
        "a project nothing can bring back leaves the registry"
    );
}

#[test]
fn a_revert_leaves_what_was_excluded_as_it_is() {
    let (bucket, source) = excluding_backup();
    let location = source.location();

    let reverted = Bench::new(&bucket).configured();
    reverted.with_sketch();

    let setup = reverted.service.restore_setup(None, &location, &reverted.secrets(), true).unwrap();
    assert!(setup.dropped.is_empty() && setup.projects.contains(&"sketch".to_string()), "{setup:?}");

    reverted.fake.lock().units.insert("redis-server".into(), UnitState::Active);

    let data = reverted.service.restore_data(None, &location, &reverted.secrets(), &keys(&setup.parts), false).unwrap();

    let commands = reverted.fake.lock().commands().join("\n");
    let registry = String::from_utf8(reverted.file(&reverted.paths.local).unwrap()).unwrap();
    assert!(
        !commands.contains("clone") && registry.contains("sketch") && data.warnings.is_empty(),
        "nothing excluded is touched on a revert: {data:?}"
    );
}

#[test]
fn a_category_switched_off_leaves_out_and_records_everything_in_it() {
    let bucket = fresh_bucket();
    let b = Bench::new(&bucket).configured();
    b.with_sketch();
    b.setting("projects", json!(false));
    b.setting("databases", json!(false));

    let manifest = manifest_of(&bucket, &b.run(BACKUP_TRIGGER_MANUAL).key);
    let excluded = manifest.excluded.clone().unwrap();
    assert_eq!((excluded.projects, excluded.databases), (strings(&[PROJECT, "sketch"]), strings(&["postgres:shop", "redis:*"])));
    assert!(
        !manifest.parts.iter().any(|part| part.kind == BACKUP_PART_PROJECT || part.kind == BACKUP_PART_DATABASE),
        "{:?}",
        keys(&manifest.parts)
    );

    b.setting("projects", json!(true));
    b.advance(time::Duration::hours(1));

    let overrides = Overrides { projects: BACKUP_PROJECTS_NONE.into(), ..Overrides::default() };
    let result = b.service.run(None, BACKUP_TRIGGER_MANUAL, &overrides).unwrap();

    assert_eq!(
        manifest_of(&bucket, &result.key).excluded.unwrap().projects,
        [PROJECT, "sketch"],
        "an override of none leaves every project out too"
    );
}

#[test]
fn a_fresh_restore_of_a_backup_without_categories_leaves_no_project_without_a_folder() {
    let bucket = fresh_bucket();
    let source = Bench::new(&bucket).configured();
    source.with_sketch();
    source.setting("projects", json!(false));
    source.setting("databases", json!(false));
    source.run(BACKUP_TRIGGER_MANUAL);
    let location = source.location();

    let fresh = Bench::new(&bucket);
    let setup = fresh.service.restore_setup(None, &location, &fresh.secrets(), false).unwrap();
    fresh.fake.lock().dirs.insert(text(&fresh.projects.join(PROJECT)));

    let data = fresh.service.restore_data(None, &location, &fresh.secrets(), &keys(&setup.parts), true).unwrap();

    let commands = fresh.fake.lock().commands().join("\n");
    assert!(commands.contains("clone") && !commands.contains("pg_restore") && !commands.contains("dump.rdb"), "{commands}");

    let registry = String::from_utf8(fresh.file(&fresh.paths.local).unwrap()).unwrap();
    assert!(!registry.contains("sketch") && data.started == [PROJECT], "no project stays without a folder: {data:?}");

    let said = data.warnings.join("\n");
    for name in [PROJECT, "sketch", "postgres:shop", "redis:*"] {
        assert!(said.contains(name), "warnings must name {name}: {:?}", data.warnings);
    }
}
