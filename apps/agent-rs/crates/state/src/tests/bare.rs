use contract::ProjectState;

use super::*;

fn kit(repo: &str) -> registry::Project {
    registry::Project { name: "ui-kit".into(), dir: "team/ui-kit".into(), repo: repo.into(), ..registry::Project::default() }
}

#[test]
fn a_project_without_a_process_gets_its_own_folder_and_reads_as_stopped() {
    let (fake, reader) = fixture();

    let added = reader.add(kit(""), &[]).unwrap();

    assert!(added.warnings.is_empty(), "{added:?}");
    assert!(added.project.state == ProjectState::Stopped && added.project.processes == Some(Vec::new()), "{added:?}");
    assert!(added.project.url.is_empty());
    assert!(fake.lock().dirs.contains("/home/dev/projects/team/ui-kit"), "{:?}", fake.lock().dirs);
    assert_eq!(fake.lock().owners.get("/home/dev/projects/team/ui-kit").map(String::as_str), Some("dev:dev"));

    contract::validate_value("Project", &added.project).unwrap();
}

#[test]
fn a_repository_brings_its_folder_itself() {
    let (fake, reader) = fixture();

    reader.add(kit("https://github.com/me/ui-kit"), &[]).unwrap();

    assert!(!fake.lock().dirs.contains("/home/dev/projects/team/ui-kit"));
}

#[test]
fn a_file_in_the_way_of_the_folder_refuses_the_declaration() {
    let (fake, reader) = fixture();
    fake.lock().files.insert("/home/dev/projects/team/ui-kit".into(), b"notes".to_vec());

    assert_eq!(code(reader.add(kit(""), &[])), ErrorCode::BadRequest);
}

#[test]
fn starting_and_stopping_it_succeed_and_open_no_window() {
    let (fake, reader) = fixture();
    reader.add(kit(""), &[]).unwrap();

    for result in [reader.up("ui-kit", ""), reader.restart("ui-kit", ""), reader.down("ui-kit", "")] {
        assert_eq!(result.unwrap().state, ProjectState::Stopped);
    }

    assert!(fake.lock().windows.is_empty());
}

#[test]
fn it_never_makes_the_rest_read_as_partly_running() {
    let (_, reader) = fixture();
    reader.add(kit(""), &[]).unwrap();

    let all = reader.up(crate::ALL, "").unwrap();

    assert_eq!(all.state, ProjectState::Online);
    assert_eq!(all.projects.iter().find(|entry| entry.name == "ui-kit").unwrap().state, ProjectState::Stopped);
}

#[test]
fn the_last_process_leaves_and_its_window_closes() {
    let (fake, reader) = fixture();
    let (project, processes) = declared("api", 5173, "bun run dev --port 5173");
    fake.lock().serves("api/api", 5173);
    reader.add(project, &processes).unwrap();
    reader.up("api", "").unwrap();

    let updated = reader.update("api", UpdatePatch { processes: Some(Vec::new()), ..UpdatePatch::default() }).unwrap();

    assert!(updated.project.processes == Some(Vec::new()) && updated.warnings.is_empty(), "{updated:?}");
    assert!(!fake.lock().windows.contains_key("api/api"));

    let back = reader.update("api", UpdatePatch { processes: Some(processes), ..UpdatePatch::default() }).unwrap();
    assert_eq!(process_of(&back.project, "api").port, 5173);
}

#[test]
fn its_folder_moves_and_it_is_removed_like_any_other() {
    let (fake, reader) = fixture();
    reader.add(kit(""), &[]).unwrap();

    let moved = reader.update("ui-kit", UpdatePatch { dir: Some("shared/ui-kit".into()), ..UpdatePatch::default() }).unwrap();
    assert!(moved.warnings.is_empty() && moved.project.dir == "shared/ui-kit", "{moved:?}");
    assert!(fake.lock().dirs.contains("/home/dev/projects/shared/ui-kit"));

    let removed = reader.remove("ui-kit").unwrap();
    assert!(removed.warnings.is_empty());
    assert!(reader.list().iter().all(|project| project.name != "ui-kit"));
}

#[test]
fn installing_it_installs_nothing() {
    let (_, reader) = fixture();
    reader.add(kit(""), &[]).unwrap();

    let installed = reader.install(&gocompat::context::Context::background(), "ui-kit", "", &mut |_| {}).unwrap();

    assert!(installed.is_empty());
}
