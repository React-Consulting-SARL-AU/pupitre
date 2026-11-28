use contract::ProjectState;
use modtest::FakeSys;

use super::*;

fn wanted(fake: &FakeSys) -> String {
    String::from_utf8_lossy(fake.lock().files.get(registry::DEFAULT_RUNNING).map(Vec::as_slice).unwrap_or_default()).trim().to_string()
}

fn record(fake: &FakeSys, windows: &str) {
    fake.lock().files.insert(registry::DEFAULT_RUNNING.into(), windows.as_bytes().to_vec());
}

#[test]
fn up_records_the_window_and_down_forgets_it() {
    let (fake, reader) = fixture();

    reader.up("web", "").unwrap();
    assert!(wanted(&fake).contains(r#""web/web""#), "a started window is recorded, got {:?}", wanted(&fake));

    reader.down("web", "").unwrap();
    assert!(!wanted(&fake).contains("web/web"), "a stopped window is forgotten, got {:?}", wanted(&fake));
}

#[test]
fn down_forgets_a_window_that_is_not_open() {
    let (fake, reader) = fixture();
    record(&fake, r#"{"windows":["web/web"]}"#);

    reader.down("web", "").unwrap();
    assert!(!wanted(&fake).contains("web/web"), "the wish to run goes with the stop, window or not: {:?}", wanted(&fake));
}

#[test]
fn remove_forgets_the_projects_windows() {
    let (fake, reader) = fixture();
    fake.lock().dirs.insert("/home/dev/projects/api".into());

    let (project, processes) = declared("api", 5173, "bun run dev --port 5173");
    reader.add(project, &processes).unwrap();
    reader.up("api", "").unwrap();
    reader.remove("api").unwrap();

    assert!(!wanted(&fake).contains("api/"), "a removed project has nothing to resume: {:?}", wanted(&fake));
}

#[test]
fn resume_starts_the_recorded_windows_when_the_session_is_gone() {
    let (fake, reader) = fixture();
    record(&fake, r#"{"windows":["web/web","ghost/app","shots/shots"]}"#);

    let started = reader.resume();

    assert_eq!(started.join(" "), "web/web", "only a declared, non-service window is resumed");
    assert_eq!(project_of(&reader.snapshot().projects.unwrap(), "web").state, ProjectState::Online, "the project must be up again");
    assert!(!wanted(&fake).contains("ghost"), "a window nobody declares any more is dropped from the record: {:?}", wanted(&fake));
}

#[test]
fn resume_leaves_a_live_session_alone() {
    let (fake, reader) = fixture();

    reader.up("web", "").unwrap();
    reader.down("web", "").unwrap();
    record(&fake, r#"{"windows":["web/web"]}"#);

    let started = reader.resume();
    assert!(started.is_empty(), "the session outlived the daemon: nothing is a boot, got {started:?}");
    assert_eq!(project_of(&reader.snapshot().projects.unwrap(), "web").state, ProjectState::Stopped, "nothing must have been started");
}

#[test]
fn resume_starts_the_projects_that_start_with_the_server() {
    let (fake, reader) = fixture();
    {
        let mut state = fake.lock();
        state.dirs.insert("/home/dev/projects/api".into());
        state.serves("api/api", 5173);
    }

    let (project, processes) = declared("api", 5173, "bun run dev --port 5173");
    let added = reader.add(project, &processes).unwrap();
    assert!(!added.project.boot, "starting with the server is asked for, never assumed");

    let updated = reader.update("api", UpdatePatch { boot: Some(true), ..UpdatePatch::default() }).unwrap();
    assert!(updated.project.boot, "the patch must be kept: {updated:?}");

    let started = reader.resume();

    assert_eq!(started.join(" "), "api/api", "the project marked to boot comes up, the others stay down");
    assert!(wanted(&fake).contains(r#""api/api""#), "what the boot started is recorded like any start: {:?}", wanted(&fake));
}
