use std::collections::BTreeMap;

use contract::ProjectState;

use super::routes::{mail, published, running, turbo};
use super::*;

#[test]
fn remove_refuses_a_versioned_project_before_stopping_it() {
    let (fake, reader) = fixture();

    reader.up("web", "").unwrap();

    assert_eq!(code(reader.remove("web")), ErrorCode::BadRequest, "a versioned project is refused");
    assert!(fake.lock().windows.contains_key("web/web"), "the refusal must come before the stop");
}

#[test]
fn add_says_what_failed_after_the_row_was_written() {
    let (fake, reader) = published();
    {
        let mut state = fake.lock();
        state.files.insert("/home/dev/.local/bin/mise".into(), b"mise".to_vec());
        state.tools.insert("node".into(), "24".into());
        state.versions.insert("node".into(), vec!["22.19.0".into()]);
        state.dirs.insert("/home/dev/projects/shop".into());
        state.refuse("mise trust", "mise: trust refused");
    }

    let mut project = turbo();
    project.runtimes = Some(BTreeMap::from([("node".to_string(), "22".to_string())]));

    let added = reader
        .add(project, &running("bun run dev --port 3100", Vec::new()))
        .expect("a pin that fails after the row is a warning, not a refusal");

    assert!(added.warnings.len() == 1 && added.warnings[0].contains("mise"), "the warning names what failed: {:?}", added.warnings);
    assert_eq!(reader.list().len(), 3, "the row is written");

    let encoded = gocompat::json::marshal_string(&added);
    assert!(encoded.contains(r#""warnings":[""#), "the warnings travel with the answer: {encoded}");
}

#[test]
fn add_refuses_a_process_folder_that_is_a_file_before_writing() {
    let (fake, reader) = published();
    fake.lock().files.insert("/home/dev/projects/shop".into(), b"not a folder".to_vec());

    assert_eq!(code(reader.add(turbo(), &running("bun run dev --port 3100", Vec::new()))), ErrorCode::BadRequest);
    assert_eq!(reader.list().len(), 2, "nothing must have been declared");
}

#[test]
fn update_leaves_the_process_stopped_when_the_new_command_refuses_to_start() {
    let (fake, reader) = published();
    fake.lock().serves("shop/shop", 3100);

    reader.add(turbo(), &running("bun run turbo run dev", Vec::new())).unwrap();
    reader.up("shop", "").unwrap();

    let mut moved = running("bun run dev --port 3100", Vec::new());
    moved[0].dir = "apps/web".into();

    let updated = reader
        .update("shop", UpdatePatch { processes: Some(moved), ..UpdatePatch::default() })
        .expect("a start that refuses after the row is a warning, not a refusal");

    assert!(!fake.lock().windows.contains_key("shop/shop"), "the old process must have been stopped");
    assert_eq!(updated.project.state, ProjectState::Stopped);
    assert!(updated.warnings.len() == 1 && updated.warnings[0].contains("shop/shop"), "the answer says so: {:?}", updated.warnings);
    assert_eq!(process_of(&updated.project, "shop").dir, "apps/web", "the row took the new folder");
}

#[test]
fn update_closes_a_dead_pane_of_a_process_that_leaves() {
    let (fake, reader) = published();
    {
        let mut state = fake.lock();
        state.serves("shop/shop", 3100);
        state.serves("shop/mail", 3105);
        state.dirs.insert("/home/dev/projects/shop/apps/mail".into());
    }

    let mut both = running("bun run turbo run dev", Vec::new());
    both.push(mail());
    reader.add(turbo(), &both).unwrap();
    reader.up("shop", "").unwrap();

    fake.lock().dies("shop/mail", 1);

    reader.update("shop", UpdatePatch { processes: Some(running("bun run turbo run dev", Vec::new())), ..UpdatePatch::default() }).unwrap();

    let state = fake.lock();
    assert!(!state.windows.contains_key("shop/mail"), "the corpse must be closed: {:?}", state.mutations);

    let record = String::from_utf8_lossy(&state.files[registry::DEFAULT_RUNNING]).to_string();
    assert!(!record.contains("shop/mail"), "the record must forget it:\n{record}");
}

#[test]
fn an_unreadable_registry_is_said_and_never_rewritten() {
    let (fake, reader) = fixture();
    fake.lock().files.insert(registry::DEFAULT_LOCAL.into(), b"{ broken\n".to_vec());

    let (project, processes) = declared("api", 5173, "bun run dev");
    assert_eq!(code(reader.add(project, &processes)), ErrorCode::BadRequest, "project.add");
    assert_eq!(code(reader.up("web", "")), ErrorCode::BadRequest, "project.up");
    assert_eq!(code(reader.remove("web")), ErrorCode::BadRequest, "project.remove");
    assert_eq!(code(reader.logs("web", "web", 10)), ErrorCode::BadRequest, "project.logs");
    assert_eq!(code(reader.declared_projects()), ErrorCode::BadRequest, "project.list");

    assert_eq!(fake.lock().files[registry::DEFAULT_LOCAL], b"{ broken\n", "the file was rewritten");
    assert_eq!(reader.snapshot().projects.unwrap().len(), 2, "the snapshot still shows the repository's rows");
}
